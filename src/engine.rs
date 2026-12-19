//! Plays sound. One thread decodes ahead into a short buffer, the sound device's own callback empties it.
//!
//! Every block carries the number of the song it belongs to, so "what is playing now" is what the
//! speakers are doing, not what the decoder is doing. A jump bumps `epoch`, and blocks from before it are dropped.

use crate::opus::{self, Opus};
use crate::resample::{Frame, Resampler};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::units::{Time, TimeBase};

const BLOCK: usize = 1024;
/// 24 blocks is about half a second at 48 kHz: long enough to open the next song in.
const BLOCKS_AHEAD: usize = 24;
const TAP: usize = 2048;
pub const BANDS: usize = 24;

/// Where the engine asks what a song number means, and what comes after it.
pub trait Source: Send + Sync + 'static {
    fn path(&self, uid: u64) -> Option<PathBuf>;
    fn next(&self, uid: u64) -> Option<u64>;
    /// This one could not be played.
    fn failed(&self, uid: u64);
    /// What to multiply this song's sound by to level it.
    fn gain(&self, _uid: u64) -> f32 {
        1.0
    }
}

struct Block {
    epoch: u32,
    uid: u64,
    at: f64,
    frames: Vec<Frame>,
}

#[derive(Clone, Copy)]
enum Cmd {
    Play { epoch: u32, uid: u64, at: f64 },
    Stop,
}

pub struct Shared {
    epoch: AtomicU32,
    rate: AtomicU32,
    volume: AtomicU32,
    paused: AtomicBool,
    uid: AtomicU64,
    at_ms: AtomicU64,
    tap: Mutex<VecDeque<f32>>,
    /// The player's own sounds that are still ringing.
    clicks: Mutex<Vec<Click>>,
}

/// A short sound played over the music: where it has got to, and how loud it is.
struct Click {
    frames: Vec<Frame>,
    at: usize,
    loud: f32,
}

pub struct Engine {
    pub shared: Arc<Shared>,
    cmd: Sender<Cmd>,
}

impl Engine {
    pub fn start(source: Arc<dyn Source>) -> Self {
        let shared = Arc::new(Shared {
            epoch: AtomicU32::new(0),
            rate: AtomicU32::new(0),
            volume: AtomicU32::new(1f32.to_bits()),
            paused: AtomicBool::new(true),
            uid: AtomicU64::new(0),
            at_ms: AtomicU64::new(0),
            tap: Mutex::new(VecDeque::from(vec![0.0; TAP])),
            clicks: Mutex::default(),
        });
        let (cmd, cmds) = mpsc::channel();
        let (blocks, audio) = mpsc::sync_channel(BLOCKS_AHEAD);
        let engine = Self { shared: shared.clone(), cmd: cmd.clone() };
        let s = shared.clone();
        std::thread::spawn(move || output(s, Arc::new(Mutex::new(Speaker { audio, now: None, gain: 0.0 })), cmd));
        std::thread::spawn(move || decode(shared, cmds, blocks, source));
        engine
    }

    pub fn play(&self, uid: u64, at: f64) {
        jump(&self.shared, &self.cmd, uid, at);
    }
    pub fn stop(&self) {
        self.shared.epoch.fetch_add(1, Relaxed);
        self.shared.uid.store(0, Relaxed);
        self.shared.at_ms.store(0, Relaxed);
        let _ = self.cmd.send(Cmd::Stop);
    }
    pub fn pause(&self, on: bool) {
        self.shared.paused.store(on, Relaxed);
    }
    pub fn paused(&self) -> bool {
        self.shared.paused.load(Relaxed)
    }
    /// 0 to 1 as the knob shows it. Ears hear loudness on a curve, so the knob is cubed.
    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.clamp(0.0, 1.0).powi(3).to_bits(), Relaxed);
    }
    /// Plays a recording over whatever is on, `loud` against the music. It keeps in step with the volume, and muting mutes it too.
    pub fn click(&self, frames: &[Frame], from: u32, loud: f32) {
        let (rate, loud) = (self.shared.rate.load(Relaxed), loud * f32::from_bits(self.shared.volume.load(Relaxed)));
        if rate == 0 || loud <= 0.0 {
            return;
        }
        let mut made = vec![];
        let mut r = Resampler::new(from, rate);
        r.process(frames, &mut made);
        r.flush(&mut made);
        if let Ok(mut c) = self.shared.clicks.lock() {
            // however fast the keys are hit
            if c.len() < 8 {
                c.push(Click { frames: made, at: 0, loud });
            }
        }
    }
    /// The song in the speakers right now (0: none) and how many seconds in.
    pub fn now(&self) -> (u64, f64) {
        (self.shared.uid.load(Relaxed), self.shared.at_ms.load(Relaxed) as f64 / 1000.0)
    }
    /// Goes up with every play, seek and stop, and stays put when a song runs on by itself.
    pub fn jumps(&self) -> u32 {
        self.shared.epoch.load(Relaxed)
    }
    pub fn bands(&self) -> [f32; BANDS] {
        let rate = self.shared.rate.load(Relaxed);
        if rate == 0 || self.paused() || self.shared.uid.load(Relaxed) == 0 {
            return [0.0; BANDS];
        }
        let tap: Vec<f32> = match self.shared.tap.lock() {
            Ok(t) => t.iter().copied().collect(),
            Err(_) => return [0.0; BANDS],
        };
        bands(&tap, rate)
    }
}

fn jump(shared: &Shared, cmd: &Sender<Cmd>, uid: u64, at: f64) {
    let epoch = shared.epoch.fetch_add(1, Relaxed) + 1;
    shared.uid.store(uid, Relaxed);
    shared.at_ms.store((at * 1000.0) as u64, Relaxed);
    let _ = cmd.send(Cmd::Play { epoch, uid, at });
}

// ---- the sound device ----

struct Speaker {
    audio: Receiver<Block>,
    now: Option<(Block, usize)>,
    gain: f32,
}

impl Speaker {
    /// Fill the device's buffer. Never waits: if the decoder is late, it plays silence.
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], channels: usize, s: &Shared) {
        let paused = s.paused.load(Relaxed);
        let target = if paused { 0.0 } else { f32::from_bits(s.volume.load(Relaxed)) };
        // pausing and volume glide over about 10 ms, so neither clicks
        let step = 100.0 / s.rate.load(Relaxed).max(1) as f32;
        let epoch = s.epoch.load(Relaxed);
        let mut tap = s.tap.try_lock().ok();
        let mut clicks = s.clicks.try_lock().ok().filter(|c| !c.is_empty());
        for frame in out.chunks_exact_mut(channels) {
            self.gain += (target - self.gain).clamp(-step, step);
            let mut f = [0.0; 2];
            if !(paused && self.gain == 0.0) {
                f = self.pull(epoch, s);
            }
            if let Some(t) = &mut tap {
                t.pop_front();
                t.push_back((f[0] + f[1]) * 0.5);
            }
            f = f.map(|v| v * self.gain);
            for c in clicks.iter_mut().flat_map(|c| c.iter_mut()) {
                if let Some(n) = c.frames.get(c.at) {
                    f = [f[0] + n[0] * c.loud, f[1] + n[1] * c.loud];
                    c.at += 1;
                }
            }
            for (i, o) in frame.iter_mut().enumerate() {
                let v = match (channels, i) {
                    (1, _) => (f[0] + f[1]) * 0.5,
                    (_, 0 | 1) => f[i],
                    _ => 0.0,
                };
                *o = T::from_sample(v);
            }
        }
        if let Some(c) = &mut clicks {
            c.retain(|c| c.at < c.frames.len());
        }
        if let Some((b, i)) = &self.now {
            if b.epoch == s.epoch.load(Relaxed) {
                s.uid.store(b.uid, Relaxed);
                s.at_ms.store(((b.at + *i as f64 / s.rate.load(Relaxed).max(1) as f64) * 1000.0) as u64, Relaxed);
            }
        }
    }

    fn pull(&mut self, epoch: u32, s: &Shared) -> Frame {
        loop {
            match &mut self.now {
                Some((b, i)) if b.epoch == epoch && *i < b.frames.len() => {
                    *i += 1;
                    return b.frames[*i - 1];
                }
                _ => match self.audio.try_recv() {
                    // an empty block is the end of everything
                    Ok(b) if b.frames.is_empty() && b.epoch == epoch => {
                        s.uid.store(0, Relaxed);
                        self.now = None;
                    }
                    Ok(b) => self.now = Some((b, 0)),
                    Err(_) => return [0.0; 2],
                },
            }
        }
    }
}

/// Keeps a stream open on the default device, and opens another when that one goes away.
fn output(shared: Arc<Shared>, speaker: Arc<Mutex<Speaker>>, cmd: Sender<Cmd>) {
    loop {
        let (dead, died) = mpsc::channel::<()>();
        match open(&shared, &speaker, dead) {
            Ok((_stream, rate)) => {
                let old = shared.rate.swap(rate, Relaxed);
                let uid = shared.uid.load(Relaxed);
                if old != 0 && old != rate && uid != 0 {
                    // what is buffered was made for the old device's rate
                    jump(&shared, &cmd, uid, shared.at_ms.load(Relaxed) as f64 / 1000.0);
                }
                let _ = died.recv();
            }
            Err(e) => eprintln!("sound device: {e}"),
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

fn open(shared: &Arc<Shared>, speaker: &Arc<Mutex<Speaker>>, dead: Sender<()>) -> Result<(cpal::Stream, u32), String> {
    let device = cpal::default_host().default_output_device().ok_or("there isn't one")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate();
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config.into(), shared, speaker, dead),
        SampleFormat::I16 => build::<i16>(&device, config.into(), shared, speaker, dead),
        SampleFormat::I32 => build::<i32>(&device, config.into(), shared, speaker, dead),
        SampleFormat::U8 => build::<u8>(&device, config.into(), shared, speaker, dead),
        f => Err(format!("it wants {f}, which Homescar can't make")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, rate))
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: &Arc<Shared>,
    speaker: &Arc<Mutex<Speaker>>,
    dead: Sender<()>,
) -> Result<cpal::Stream, String> {
    use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
    let (shared, speaker, channels) = (shared.clone(), speaker.clone(), config.channels as usize);
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _: &_| {
                if let Ok(mut sp) = speaker.lock() {
                    sp.fill(out, channels, &shared);
                }
            },
            move |e| {
                if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                    let _ = dead.send(());
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

// ---- decoding ----

fn decode(shared: Arc<Shared>, cmds: Receiver<Cmd>, blocks: SyncSender<Block>, source: Arc<dyn Source>) {
    let mut cmd = cmds.recv().ok();
    while let Some(c) = cmd.take() {
        if let Cmd::Play { epoch, uid, at } = c {
            // the device may still be opening when the app starts
            while shared.rate.load(Relaxed) == 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            let rate = shared.rate.load(Relaxed);
            let mut send = |uid, at, frames| {
                let mut b = Block { epoch, uid, at, frames };
                loop {
                    if let Ok(c) = cmds.try_recv() {
                        cmd = Some(c);
                        return false;
                    }
                    match blocks.try_send(b) {
                        Ok(()) => return true,
                        Err(TrySendError::Full(back)) => b = back,
                        Err(TrySendError::Disconnected(_)) => return false,
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }
            };
            run(uid, at, rate, &*source, &mut send);
        }
        if cmd.is_none() {
            cmd = cmds.recv().ok();
        }
        // only the newest order matters (dragging along the rim sends many)
        while let Ok(newer) = cmds.try_recv() {
            cmd = Some(newer);
        }
    }
}

/// Decode `uid` and everything after it as one unbroken stream, until `send` says stop.
fn run(mut uid: u64, mut at: f64, rate: u32, source: &dyn Source, send: &mut dyn FnMut(u64, f64, Vec<Frame>) -> bool) {
    let mut resampler: Option<(u32, Resampler)> = None;
    let mut failures = 0;
    let mut pending: Vec<Frame> = vec![];
    loop {
        let opened = source.path(uid).ok_or_else(|| "it's gone".to_string()).and_then(|p| Song::open(&p, at));
        match opened {
            Ok(mut song) => {
                // set once a song, so an album played through stays gapless and keeps its own loud and quiet
                let gain = source.gain(uid);
                let mut begin = at;
                let mut raw = vec![];
                let mut got_any = false;
                while let Some(from) = song.read(&mut raw) {
                    if raw.is_empty() {
                        continue;
                    }
                    got_any = true;
                    if gain != 1.0 {
                        raw.iter_mut().for_each(|f| *f = f.map(|v| v * gain));
                    }
                    if resampler.as_ref().map(|r| r.0) != Some(from) {
                        if let Some((_, r)) = &mut resampler {
                            r.flush(&mut pending);
                        }
                        resampler = Some((from, Resampler::new(from, rate)));
                    }
                    if let Some((_, r)) = &mut resampler {
                        r.process(&raw, &mut pending);
                    }
                    while pending.len() >= BLOCK {
                        let rest = pending.split_off(BLOCK);
                        let n = pending.len();
                        if !send(uid, begin, std::mem::replace(&mut pending, rest)) {
                            return;
                        }
                        begin += n as f64 / rate as f64;
                    }
                }
                // what is left over goes out with this song's name on it, with no gap after it
                if !pending.is_empty() && !send(uid, begin, std::mem::take(&mut pending)) {
                    return;
                }
                failures = if got_any { 0 } else { failures + 1 };
            }
            Err(e) => {
                eprintln!("can't play it: {e}");
                source.failed(uid);
                failures += 1;
            }
        }
        // ten bad files in a row is a missing drive, not bad luck
        match source.next(uid).filter(|_| failures < 10) {
            Some(n) => uid = n,
            None => break,
        }
        at = 0.0;
    }
    if let Some((_, mut r)) = resampler {
        r.flush(&mut pending);
        if !pending.is_empty() && !send(uid, 0.0, pending) {
            return;
        }
    }
    send(0, 0.0, vec![]);
}

enum Decoder {
    Opus(Opus),
    Other(Box<dyn AudioDecoder>),
}

/// One open file.
pub struct Song {
    format: Box<dyn FormatReader>,
    decoder: Decoder,
    track: u32,
    base: Option<TimeBase>,
    /// Drop everything before this moment.
    skip_to: Option<f64>,
    samples: Vec<f32>,
}

impl Song {
    pub fn open(path: &Path, at: f64) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut format = symphonia::default::get_probe()
            .probe(&hint, stream, Default::default(), Default::default())
            .map_err(|e| e.to_string())?;
        let track = format.default_track(TrackType::Audio).ok_or("there's no sound in it")?;
        let (id, base) = (track.id, track.time_base);
        let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("unknown kind of sound")?;
        let (decoder, run_up) = if params.codec == CODEC_ID_OPUS {
            (Decoder::Opus(Opus::new(params.extra_data.as_deref().unwrap_or_default())?), opus::RUN_UP)
        } else {
            let made = symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default());
            (Decoder::Other(made.map_err(|e| e.to_string())?), 0.0)
        };
        if at > run_up {
            if let Some(time) = Time::try_from_secs_f64(at - run_up) {
                format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(id) }).map_err(|e| e.to_string())?;
            }
        }
        let skip_to = (at > 0.0 || matches!(decoder, Decoder::Opus(_))).then_some(at);
        Ok(Self { format, decoder, track: id, base, skip_to, samples: vec![] })
    }

    /// The next stretch of sound and its sample rate, or None at the end. Damaged stretches are skipped.
    pub fn read(&mut self, out: &mut Vec<Frame>) -> Option<u32> {
        out.clear();
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                _ => return None,
            };
            if packet.track_id != self.track {
                continue;
            }
            let rate = match &mut self.decoder {
                Decoder::Opus(o) => {
                    o.decode(&packet, out, stereo);
                    if out.is_empty() {
                        continue;
                    }
                    opus::RATE
                }
                Decoder::Other(d) => {
                    let buf = match d.decode(&packet) {
                        Ok(b) => b,
                        Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
                        Err(_) => return None,
                    };
                    let channels = buf.spec().channels().count().max(1);
                    buf.copy_to_vec_interleaved(&mut self.samples);
                    out.extend(self.samples.chunks_exact(channels).map(stereo));
                    buf.spec().rate()
                }
            };
            if let Some(at) = self.skip_to {
                // a seek lands on the packet before the asked-for moment: drop the part before it
                let starts = self.base.and_then(|b| b.calc_time(packet.pts)).map_or(at, |t| t.as_secs_f64());
                let (lead, marked) = match &self.decoder {
                    Decoder::Opus(o) => (o.lead, packet.trim_start.get() as usize),
                    Decoder::Other(_) => (0.0, 0),
                };
                let early = (((at + lead - starts).max(0.0) * rate as f64).round() as usize).max(marked);
                if early >= out.len() {
                    out.clear();
                    continue;
                }
                out.drain(..early);
                self.skip_to = None;
            }
            return Some(rate);
        }
    }
}

fn stereo(f: &[f32]) -> Frame {
    match f {
        [m] => [*m, *m],
        // 5.1 and up: front, centre and surrounds folded into two, turned down so the sum can't clip
        [l, r, c, _, sl, sr, ..] => [(l + 0.707 * (c + sl)) / 2.414, (r + 0.707 * (c + sr)) / 2.414],
        _ => [f[0], f[1]],
    }
}

// ---- what the ridges show ----

/// Loudness in BANDS steps from 40 Hz to 14 kHz, each 0 to 1.
pub fn bands(tap: &[f32], rate: u32) -> [f32; BANDS] {
    let n = tap.len();
    let mut re: Vec<f32> = tap
        .iter()
        .enumerate()
        .map(|(i, v)| v * (0.5 - 0.5 * (i as f32 * std::f32::consts::TAU / n as f32).cos()))
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let edge = |i: usize| 40.0 * (14000.0f32 / 40.0).powf(i as f32 / BANDS as f32) * n as f32 / rate as f32;
    std::array::from_fn(|b| {
        let lo = (edge(b) as usize).max(1);
        let hi = (edge(b + 1) as usize).clamp(lo + 1, n / 2);
        let peak = (lo.min(hi - 1)..hi).map(|i| (re[i] * re[i] + im[i] * im[i]).sqrt()).fold(0.0, f32::max) * 4.0 / n as f32;
        // music falls off as it goes up, so the high ridges get a lift
        let db = 20.0 * peak.max(1e-6).log10() + b as f32 * 0.9;
        ((db + 58.0) / 54.0).clamp(0.0, 1.0)
    })
}

/// In place; the length must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    for i in 1..n {
        let j = i.reverse_bits() >> (n.leading_zeros() + 1);
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let a = -std::f32::consts::TAU / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (a * k as f32).sin_cos();
                let (i, j) = (start + k, start + k + len / 2);
                let (x, y) = (re[j] * c - im[j] * s, re[j] * s + im[j] * c);
                (re[j], im[j]) = (re[i] - x, im[i] - y);
                re[i] += x;
                im[i] += y;
            }
        }
        len *= 2;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct Files(Vec<PathBuf>);
    impl Source for Files {
        fn path(&self, uid: u64) -> Option<PathBuf> {
            self.0.get(uid as usize - 1).cloned()
        }
        fn next(&self, uid: u64) -> Option<u64> {
            (uid < self.0.len() as u64).then_some(uid + 1)
        }
        fn failed(&self, _: u64) {}
    }

    pub(crate) fn wav(name: &str, rate: u32, samples: impl Iterator<Item = f64>) -> PathBuf {
        let data: Vec<u8> = samples
            .flat_map(|v| {
                let b = ((v * 32767.0).round() as i16).to_le_bytes();
                [b[0], b[1], b[0], b[1]]
            })
            .collect();
        let mut w = b"RIFF".to_vec();
        w.extend((36 + data.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        w.extend(rate.to_le_bytes());
        w.extend((rate * 4).to_le_bytes());
        w.extend(b"\x04\0\x10\0data");
        w.extend((data.len() as u32).to_le_bytes());
        w.extend(data);
        let p = std::env::temp_dir().join(format!("homescar-{}-{name}.wav", std::process::id()));
        std::fs::write(&p, w).unwrap();
        p
    }

    fn tone(i: usize) -> f64 {
        (i as f64 * 441.7 * std::f64::consts::TAU / 44100.0).sin() * 0.5
    }

    fn play_all(files: &Files, at: f64, rate: u32) -> Vec<(u64, f64, Vec<Frame>)> {
        let mut got = vec![];
        run(1, at, rate, files, &mut |u, a, f| {
            got.push((u, a, f));
            true
        });
        got
    }

    /// One tone cut into two files comes out with no seam, at the file's own rate and resampled.
    #[test]
    fn two_files_one_sound() {
        let cut = 30011;
        let files = Files(vec![
            wav("a", 44100, (0..cut).map(tone)),
            wav("b", 44100, (cut..70000).map(tone)),
        ]);
        for rate in [44100, 48000] {
            let got = play_all(&files, 0.0, rate);
            let all: Vec<Frame> = got.iter().flat_map(|b| b.2.clone()).collect();
            let want = 70000.0 * rate as f64 / 44100.0;
            assert!((all.len() as f64 - want).abs() <= 100.0, "{} frames, wanted {want}", all.len());
            for (i, f) in all.iter().enumerate().take(want as usize - 200).skip(200) {
                let v = (i as f64 * 441.7 * std::f64::consts::TAU / rate as f64).sin() * 0.5;
                assert!((f[0] as f64 - v).abs() < 1e-3, "at {rate} Hz, frame {i}: {} not {v}", f[0]);
            }
            assert!(got.last().unwrap().2.is_empty(), "no end marker");
        }
        files.0.iter().for_each(|p| std::fs::remove_file(p).unwrap());
    }

    /// Seeking starts on the exact sample, and a missing file is stepped over.
    #[test]
    fn seeks_and_skips() {
        let files = Files(vec![wav("c", 44100, (0..88200).map(tone)), PathBuf::from("nope.flac"), wav("d", 44100, (0..4410).map(tone))]);
        let got = play_all(&files, 1.25, 44100);
        let first = &got[0];
        assert_eq!(first.1, 1.25);
        for (i, f) in first.2.iter().enumerate() {
            assert!((f[0] as f64 - tone(55125 + i)).abs() < 1e-3, "frame {i}");
        }
        let total: usize = got.iter().map(|b| b.2.len()).sum();
        assert_eq!(total, 88200 - 55125 + 4410);
        for i in [0, 2] {
            std::fs::remove_file(&files.0[i]).unwrap();
        }
    }

    /// A click is heard with nothing playing, as loud as it was asked to be, and then it's over.
    #[test]
    fn clicks_over_silence() {
        let s = Shared {
            epoch: AtomicU32::new(0),
            rate: AtomicU32::new(44100),
            volume: AtomicU32::new(0.5f32.to_bits()),
            paused: AtomicBool::new(true),
            uid: AtomicU64::new(0),
            at_ms: AtomicU64::new(0),
            tap: Mutex::new(VecDeque::from(vec![0.0; TAP])),
            clicks: Mutex::default(),
        };
        let engine = Engine { shared: Arc::new(s), cmd: mpsc::channel().0 };
        engine.click(&[[0.8; 2]; 100], 44100, 0.25);
        let (_keep, audio) = mpsc::sync_channel(1);
        let mut speaker = Speaker { audio, now: None, gain: 0.0 };
        let mut out = [9f32; 300];
        speaker.fill(&mut out, 2, &engine.shared);
        assert!(out[..200].iter().all(|v| (v - 0.1).abs() < 1e-6) && out[200..].iter().all(|v| *v == 0.0), "{out:?}");
        assert!(engine.shared.clicks.lock().unwrap().is_empty());
        engine.set_volume(0.0);
        engine.click(&[[0.8; 2]; 100], 44100, 0.25);
        assert!(engine.shared.clicks.lock().unwrap().is_empty(), "muted is muted");
    }

    #[test]
    fn a_tone_lights_its_own_ridge() {
        let tap: Vec<f32> = (0..TAP).map(|i| (i as f32 * 1000.0 * std::f32::consts::TAU / 48000.0).sin() * 0.5).collect();
        let b = bands(&tap, 48000);
        let top = (0..BANDS).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
        // 1 kHz on a log scale from 40 Hz to 14 kHz
        assert_eq!(top, ((1000.0f32 / 40.0).ln() / (14000.0f32 / 40.0).ln() * BANDS as f32) as usize);
        assert!(b[top] > 0.7 && b[2] < 0.2, "{b:?}");
    }

    fn all(song: &mut Song) -> Vec<Frame> {
        let (mut all, mut buf) = (vec![], vec![]);
        while song.read(&mut buf).is_some() {
            all.extend(&buf);
        }
        all
    }

    /// The same tone in Opus: right from the first sample, the right length, and right after a seek.
    #[test]
    fn opus_starts_and_seeks_on_time() {
        for at in [0.0, 0.05, 0.75] {
            let from = (at * 48000.0) as usize;
            let got = all(&mut Song::open(Path::new("tests/tone.opus"), at).unwrap());
            assert!(got.len().abs_diff(72000 - from) <= 1, "{} frames from {at}", got.len());
            let loud = got.iter().map(|f| f[0].abs()).fold(0.0, f32::max) as f64;
            for (i, f) in got.iter().enumerate().take(got.len() - 2000).skip(if at == 0.0 { 1000 } else { 0 }) {
                let v = ((from + i) as f64 * 441.7 * std::f64::consts::TAU / 48000.0).sin() * loud;
                assert!((f[0] as f64 - v).abs() < 0.06, "from {at}, frame {i}: {} not {v}", f[0]);
            }
        }
    }

    /// Damaged packets may sound wrong, but they mustn't bring anything down.
    #[test]
    fn damaged_opus_is_survived() {
        use symphonia::core::packet::PacketBuilder;
        let mut dice = 1u32;
        let mut roll = |n: usize| {
            dice = dice.wrapping_mul(1664525).wrapping_add(1013904223);
            (dice >> 8) as usize % n
        };
        for head in [&b"OpusHead\x01\x02\0\0\0\0\0\0\0\0\0"[..], b"OpusHead\x01\x06\0\0\0\0\0\0\0\0\x01\x04\x02\0\x04\x01\x02\x03\x05"] {
            let mut opus = Opus::new(head).unwrap();
            let mut heard = 0;
            for _ in 0..4000 {
                let data: Vec<u8> = (0..roll(400)).map(|_| roll(256) as u8).collect();
                let packet = PacketBuilder::new().track_id(0).pts(0i64.into()).dur(0u64.into()).data(data).build();
                let mut out = vec![];
                opus.decode(&packet, &mut out, stereo);
                heard += out.len();
            }
            assert!(heard > 0, "none of it reached the decoder");
        }
        for head in [&b""[..], b"OpusHead", b"OpusHead\x01\x00\0\0\0\0\0\0\0\0\0", b"OpusHead\x01\x06\0\0\0\0\0\0\0\0\x01\x04\x02\0\x01", b"OpusHead\x01\x02\0\0\0\0\0\0\0\0\x01\x00\x09\x05\x06"] {
            assert!(Opus::new(head).is_err(), "{head:?}");
        }
    }

    /// Set HOMESCAR_TEST_MUSIC to a folder to check that every song in it decodes to its stated length.
    #[test]
    fn real_files() {
        let Ok(dir) = std::env::var("HOMESCAR_TEST_MUSIC") else { return };
        let mut n = 0;
        for e in walkdir::WalkDir::new(dir).into_iter().flatten().filter(|e| crate::library::is_music(e.path())) {
            let mut song = Song::open(e.path(), 0.0).unwrap_or_else(|x| panic!("{}: {x}", e.path().display()));
            let t = song.format.default_track(TrackType::Audio).unwrap().clone();
            let (mut frames, mut buf) = (0, vec![]);
            while song.read(&mut buf).is_some() {
                frames += buf.len() as u64;
            }
            if let Some(want) = t.num_frames {
                assert_eq!(frames, want, "{}", e.path().display());
            }
            n += 1;
        }
        println!("{n} songs decoded to the exact sample");
        assert!(n > 0);
    }
}
