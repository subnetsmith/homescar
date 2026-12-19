#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desk;
mod engine;
mod library;
mod opus;
mod playlists;
mod plays;
mod queue;
mod resample;
mod settings;
mod sleep;

use desk::{Desk, Places};
use engine::{Engine, Source};
use library::{oops, Folder, Library, Res, Track};
use playlists::Playlist;
use plays::{Listen, Plays};
use queue::{Entry, Queue, Repeat};
use serde::{Deserialize, Serialize};
use settings::Settings;
use sleep::Sleep;
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, Webview};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The part of the app the sound engine asks questions of.
struct Hub {
    queue: Mutex<Queue>,
    library: Library,
    /// Something to tell the user, once.
    trouble: Mutex<Option<String>>,
    sleep: Mutex<Sleep>,
}

impl Hub {
    fn settings(&self) -> Settings {
        let saved = self.library.saved("settings");
        saved.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
}

impl Source for Hub {
    fn path(&self, uid: u64) -> Option<PathBuf> {
        let track = lock(&self.queue).track(uid)?;
        self.library.path(track)
    }
    fn next(&self, uid: u64) -> Option<u64> {
        // follow() picks up from the next one when it sees the engine stop
        if lock(&self.sleep).chosen == Sleep::SONG {
            return None;
        }
        lock(&self.queue).after(uid)
    }
    fn gain(&self, uid: u64) -> f32 {
        let (level, track) = (self.settings().level, lock(&self.queue).track(uid));
        match track {
            Some(t) if level != settings::Level::Off => self.library.level(t, level == settings::Level::Album),
            _ => 1.0,
        }
    }
    fn failed(&self, uid: u64) {
        let track = lock(&self.queue).track(uid);
        let title = track.and_then(|t| self.library.track(t)).map_or("a song".into(), |t| t.title);
        *lock(&self.trouble) = Some(format!("can't play {title}"));
    }
}

struct App {
    hub: Arc<Hub>,
    engine: Engine,
    desk: Desk,
    keys: Mutex<Option<MediaControls>>,
    volume: Mutex<f32>,
    /// How loud it was before it was muted.
    unmuted: Mutex<f32>,
    /// Where to pick up the song that was playing when Homescar last closed.
    resume: Mutex<f64>,
    scanning: AtomicBool,
    dirty: AtomicBool,
    covers: PathBuf,
}

/// Everything remembered between runs, besides the library.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    volume: f32,
    at: f64,
    queue: Queue,
    places: Places,
}

impl Default for Saved {
    fn default() -> Self {
        Self { volume: 0.7, at: 0.0, queue: Queue::default(), places: Places::default() }
    }
}

#[derive(Serialize, Clone)]
struct Now {
    uid: u64,
    track: Option<Track>,
    playing: bool,
    volume: f32,
    shuffle: bool,
    repeat: Repeat,
    panels: Vec<String>,
    scanning: bool,
    trouble: Option<String>,
    /// The sleep timer's choice, and seconds until it fades out.
    sleep: i32,
    sleep_left: f64,
    /// One album is playing, and it's past halfway.
    side_b: bool,
}

impl App {
    fn now(&self) -> Now {
        let (uid, id, shuffle, repeat, tape) = {
            let q = lock(&self.hub.queue);
            let tape: Vec<_> = if q.past_half() { q.entries.iter().map(|e| e.track).collect() } else { vec![] };
            (q.current, q.track(q.current), q.shuffle, q.repeat, tape)
        };
        let sleep = *lock(&self.hub.sleep);
        Now {
            uid,
            track: id.and_then(|t| self.hub.library.track(t)),
            playing: self.playing(),
            volume: *lock(&self.volume),
            shuffle,
            repeat,
            panels: self.desk.open_panels(),
            scanning: self.scanning.load(Relaxed),
            trouble: None,
            sleep: sleep.chosen,
            sleep_left: sleep.left(Instant::now()).unwrap_or(0.0),
            side_b: self.hub.library.one_album(tape),
        }
    }

    fn set_sleep(&self, to: Sleep) {
        *lock(&self.hub.sleep) = to;
        // back to how loud it was, if it was fading
        self.engine.set_volume(*lock(&self.volume));
    }

    fn playing(&self) -> bool {
        !self.engine.paused() && self.engine.now().0 != 0
    }

    /// Seconds into the current song, playing or not.
    fn at(&self) -> f64 {
        match self.engine.now() {
            (0, _) => *lock(&self.resume),
            (_, at) => at,
        }
    }

    fn tell(&self, app: &AppHandle) {
        self.dirty.store(true, Relaxed);
        let mut now = self.now();
        now.trouble = lock(&self.hub.trouble).take();
        self.tell_keys(&now);
        let _ = app.emit("now", now);
    }

    fn tell_queue(&self, app: &AppHandle) {
        let _ = app.emit("queue", ());
        self.tell(app);
    }

    fn play(&self, uid: u64, at: f64) {
        *lock(&self.resume) = 0.0;
        lock(&self.hub.queue).current = uid;
        if uid == 0 {
            self.engine.stop();
            self.engine.pause(true);
        } else {
            self.engine.play(uid, at);
            self.engine.pause(false);
        }
    }

    fn toggle(&self) {
        let current = lock(&self.hub.queue).current;
        if self.engine.now().0 != 0 {
            self.engine.pause(!self.engine.paused());
        } else if current != 0 {
            let at = *lock(&self.resume);
            self.play(current, at);
        }
    }

    fn step(&self, by: i64) {
        let to = {
            let q = lock(&self.hub.queue);
            q.skip(q.current, by)
        };
        // back, a few seconds in, means "from the top"
        if by < 0 && (self.at() > 3.0 || to.is_none()) {
            self.seek(0.0);
        } else if let Some(uid) = to {
            let was_playing = self.playing();
            self.engine.stop();
            *lock(&self.resume) = 0.0;
            lock(&self.hub.queue).current = uid;
            if was_playing {
                self.play(uid, 0.0);
            }
        } else {
            self.finish();
        }
    }

    fn seek(&self, to: f64) {
        // past the end means the end: the last moment of it, so it finishes and runs on
        let end = self.now().track.map_or(f64::MAX, |t| t.secs - 0.3);
        let to = if to.is_finite() { to.min(end).max(0.0) } else { 0.0 };
        match self.engine.now().0 {
            0 => *lock(&self.resume) = to,
            uid => self.engine.play(uid, to),
        }
    }

    /// The queue ran out: stopped, and ready to go again from the top.
    fn finish(&self) {
        self.engine.stop();
        self.engine.pause(true);
        *lock(&self.resume) = 0.0;
        let mut q = lock(&self.hub.queue);
        q.current = q.entries.first().map_or(0, |e| e.uid);
    }

    fn save(&self) {
        let saved = Saved {
            volume: *lock(&self.volume),
            at: self.at(),
            queue: lock(&self.hub.queue).clone(),
            places: self.desk.places(),
        };
        if let Ok(json) = serde_json::to_string(&saved) {
            if let Err(e) = self.hub.library.save("app", &json) {
                eprintln!("couldn't save: {e}");
            }
        }
    }

    /// The system's own media controls: the keyboard's media keys, the volume pop-up, the lock screen.
    fn tell_keys(&self, now: &Now) {
        let progress = Some(MediaPosition(Duration::from_secs_f64(self.at())));
        if let Some(keys) = lock(&self.keys).as_mut() {
            let _ = keys.set_playback(match (&now.track, now.playing) {
                (None, _) => MediaPlayback::Stopped,
                (_, true) => MediaPlayback::Playing { progress },
                (_, false) => MediaPlayback::Paused { progress },
            });
        }
    }

    fn show_on_keys(&self) {
        let Some(t) = self.now().track else { return };
        // the system wants a picture it can open itself
        let _ = std::fs::remove_dir_all(&self.covers);
        let cover = self.hub.library.cover(t.id).and_then(|(kind, data)| {
            std::fs::create_dir_all(&self.covers).ok()?;
            let file = self.covers.join(format!("{}.{}", t.id, kind.trim_start_matches("image/")));
            std::fs::write(&file, data).ok()?;
            Some(format!("file://{}", file.to_str()?))
        });
        if let Some(keys) = lock(&self.keys).as_mut() {
            let _ = keys.set_metadata(MediaMetadata {
                title: Some(&t.title),
                artist: Some(&t.artist),
                album: Some(&t.album),
                cover_url: cover.as_deref(),
                duration: Some(Duration::from_secs_f64(t.secs)),
            });
        }
    }

    fn scan(self: &Arc<Self>, app: &AppHandle) {
        if self.scanning.swap(true, Relaxed) {
            return;
        }
        let (me, app) = (self.clone(), app.clone());
        std::thread::spawn(move || {
            me.tell(&app);
            if let Err(e) = me.hub.library.scan(&|n| drop(app.emit("scan", n))) {
                *lock(&me.hub.trouble) = Some(format!("couldn't finish looking: {e}"));
            }
            me.scanning.store(false, Relaxed);
            let _ = app.emit("library", ());
            me.tell(&app);
        });
    }
}

/// A play to count, if there is one.
fn count(me: &App, app: &AppHandle, played: Option<i64>) {
    let Some(track) = played else { return };
    match me.hub.library.played(track) {
        Ok(()) => drop(app.emit("played", ())),
        Err(e) => eprintln!("couldn't count it: {e}"),
    }
}

/// Follows the engine: moves the marker along the queue as songs change, counts plays, and saves now and then.
fn follow(me: Arc<App>, app: AppHandle) {
    let (mut last, mut shown, mut minutes) = (0, 0, None);
    let mut listen = Listen::default();
    let mut saved = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(60));
        let ((uid, at), jumps) = (me.engine.now(), me.engine.jumps());
        if uid != last {
            // when someone chose it, it's the current one already
            let by_itself = if uid != 0 {
                std::mem::replace(&mut lock(&me.hub.queue).current, uid) != uid
            } else {
                !me.engine.paused()
            };
            count(&me, &app, listen.over(by_itself));
            let track = lock(&me.hub.queue).track(uid).and_then(|t| me.hub.library.track(t));
            listen = track.map_or_else(Listen::default, |t| Listen::new(t.id, t.secs, at, jumps));
            if by_itself && lock(&me.hub.sleep).chosen == Sleep::SONG {
                // the end of the song: paused at the start of the next one
                me.set_sleep(Sleep::default());
                me.engine.pause(true);
                if uid != 0 {
                    // it had already moved on before the timer was set
                    me.engine.play(uid, 0.0);
                } else {
                    let next = lock(&me.hub.queue).after(last);
                    match next {
                        Some(n) => {
                            *lock(&me.resume) = 0.0;
                            lock(&me.hub.queue).current = n;
                        }
                        None => me.finish(),
                    }
                }
            } else if by_itself && uid == 0 {
                me.finish();
            }
            if by_itself {
                let _ = app.emit("ran_on", ());
            }
            last = uid;
            me.tell(&app);
        } else {
            count(&me, &app, listen.hear(at, jumps));
        }
        let current = lock(&me.hub.queue).current;
        if current != shown {
            shown = current;
            me.show_on_keys();
        }
        let sleep = *lock(&me.hub.sleep);
        match sleep.gain(Instant::now()) {
            Some(g) if g < 1.0 => me.engine.set_volume(*lock(&me.volume) * g),
            None => {
                me.engine.pause(true);
                me.set_sleep(Sleep::default());
            }
            Some(_) => {}
        }
        // the page shows whole minutes: tell it when one goes by
        let left = sleep.left(Instant::now()).map(|s| (s / 60.0).ceil() as u64);
        if std::mem::replace(&mut minutes, left) != left {
            me.tell(&app);
        }
        let trouble = lock(&me.hub.trouble).is_some();
        if trouble {
            me.tell(&app);
        }
        if saved.elapsed() > Duration::from_secs(5) && (me.playing() || me.dirty.load(Relaxed)) {
            me.dirty.store(false, Relaxed);
            me.save();
            saved = Instant::now();
        }
    }
}

// ---- what the windows can ask for: numbers and names only, never a file path ----

type Me<'a> = State<'a, Arc<App>>;

#[tauri::command]
fn now(me: Me) -> Now {
    me.now()
}

/// Asked for on every drawn frame: seconds in, and how high each ridge stands.
#[tauri::command]
fn frame(me: Me) -> (f64, [f32; engine::BANDS]) {
    (me.at(), me.engine.bands())
}

/// The bytes a page asked for ("bytes=from-to", or from the start), a megabyte at most: where they begin, them, and the file's length.
fn piece_of(file: &Path, range: &str) -> std::io::Result<(u64, Vec<u8>, u64)> {
    use std::io::{Read, Seek, SeekFrom};
    let (from, to) = range.strip_prefix("bytes=").and_then(|r| r.split_once('-')).unwrap_or(("", ""));
    let from: u64 = from.parse().unwrap_or(0);
    let most = to.parse::<u64>().map_or(1 << 20, |to| to.saturating_add(1).saturating_sub(from).min(1 << 20));
    let mut f = std::fs::File::open(file)?;
    let all = f.metadata()?.len();
    f.seek(SeekFrom::Start(from))?;
    let mut data = vec![];
    f.take(most).read_to_end(&mut data)?;
    Ok((from, data, all))
}

#[tauri::command]
fn toggle(app: AppHandle, me: Me) {
    me.toggle();
    me.tell(&app);
}

/// One of the sounds in ui/sounds, which are all 44.1 kHz, 16 bit, one channel.
fn recording(wav: &[u8]) -> Vec<[f32; 2]> {
    wav.get(44..).unwrap_or_default().as_chunks().0.iter().map(|b| [i16::from_le_bytes(*b) as f32 / 32768.0; 2]).collect()
}

/// The sound of a key, or of something the player does.
#[tauri::command(async)]
fn click(app: AppHandle, me: Me, name: &str) {
    let loud = settings(me.clone()).clicks();
    // only finds what was built into the app
    if let Some(wav) = app.asset_resolver().get(format!("sounds/{name}.wav")).filter(|_| loud > 0.0) {
        me.engine.click(&recording(&wav.bytes), 44100, loud);
    }
}

#[tauri::command]
fn step(app: AppHandle, me: Me, by: i64) {
    me.step(by.signum());
    me.tell(&app);
}

#[tauri::command]
fn seek(app: AppHandle, me: Me, to: f64) {
    me.seek(to);
    me.tell(&app);
}

/// The sleep timer: 15, 30 or 60 minutes, -1 for the end of this song, 0 for off.
#[tauri::command]
fn sleep(app: AppHandle, me: Me, minutes: i32) -> Res<()> {
    me.set_sleep(Sleep::new(minutes, Instant::now()).ok_or("not a sleep time")?);
    me.tell(&app);
    Ok(())
}

#[tauri::command]
fn set_volume(app: AppHandle, me: Me, v: f32) {
    let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    *lock(&me.volume) = v;
    me.engine.set_volume(v);
    me.tell(&app);
}

#[tauri::command]
fn mute(app: AppHandle, me: Me) {
    let v = *lock(&me.volume);
    let to = if v > 0.0 { *lock(&me.unmuted) = v; 0.0 } else { *lock(&me.unmuted) };
    set_volume(app, me, to);
}

#[tauri::command]
fn set_shuffle(app: AppHandle, me: Me, on: bool) {
    lock(&me.hub.queue).set_shuffle(on);
    me.tell_queue(&app);
}

#[tauri::command]
fn set_repeat(app: AppHandle, me: Me, to: Repeat) {
    lock(&me.hub.queue).repeat = to;
    me.tell(&app);
}

#[tauri::command]
fn play_tracks(app: AppHandle, me: Me, ids: Vec<i64>, start: usize) {
    let uid = {
        let mut q = lock(&me.hub.queue);
        q.replace(&ids, start);
        q.current
    };
    me.play(uid, 0.0);
    me.tell_queue(&app);
}

/// The television's channels are the albums: plays the next or the previous one, and says which number it is (0: there are none).
#[tauri::command(async)]
fn channel(app: AppHandle, me: Me, by: i64) -> Res<usize> {
    let on = {
        let q = lock(&me.hub.queue);
        q.track(q.current)
    };
    let Some((number, ids)) = library::channel(&me.hub.library.tracks()?, on, by) else { return Ok(0) };
    play_tracks(app, me, ids, 0);
    Ok(number)
}

#[tauri::command]
fn enqueue(app: AppHandle, me: Me, ids: Vec<i64>, next: bool) {
    {
        let mut q = lock(&me.hub.queue);
        if next {
            q.play_next(&ids);
        } else {
            q.append(&ids);
        }
        if q.current == 0 {
            q.current = q.entries.first().map_or(0, |e| e.uid);
        }
    }
    me.tell_queue(&app);
}

#[tauri::command]
fn queue(me: Me) -> Vec<Entry> {
    lock(&me.hub.queue).entries.clone()
}

#[tauri::command]
fn queue_jump(app: AppHandle, me: Me, uid: u64) {
    let there = lock(&me.hub.queue).track(uid).is_some();
    if there {
        me.play(uid, 0.0);
    }
    me.tell(&app);
}

#[tauri::command]
fn queue_remove(app: AppHandle, me: Me, uid: u64) {
    let was_playing = me.playing();
    let instead = lock(&me.hub.queue).remove(uid);
    if let Some(uid) = instead {
        me.engine.stop();
        *lock(&me.resume) = 0.0;
        if was_playing {
            me.play(uid, 0.0);
        }
    }
    me.tell_queue(&app);
}

#[tauri::command]
fn queue_move(app: AppHandle, me: Me, uid: u64, to: usize) {
    lock(&me.hub.queue).shift(uid, to);
    me.tell_queue(&app);
}

#[tauri::command]
fn queue_clear(app: AppHandle, me: Me) {
    let playing = me.playing();
    lock(&me.hub.queue).clear(playing);
    if !playing {
        me.play(0, 0.0);
    }
    me.tell_queue(&app);
}

#[tauri::command]
fn queue_unclear(app: AppHandle, me: Me) {
    lock(&me.hub.queue).unclear();
    me.tell_queue(&app);
}

#[tauri::command(async)]
fn tracks(me: Me) -> Res<Vec<Track>> {
    me.hub.library.tracks()
}

#[tauri::command(async)]
fn folders(me: Me) -> Res<Vec<Folder>> {
    me.hub.library.folders()
}

#[tauri::command(async)]
fn playlists(me: Me) -> Res<Vec<Playlist>> {
    me.hub.library.playlists()
}

/// The lists that fill themselves: the songs played most, with how often, and the newest ones.
#[tauri::command(async)]
fn filled(me: Me) -> Res<(Plays, Vec<i64>)> {
    Ok((me.hub.library.most_played()?, me.hub.library.recently_added()?))
}

#[tauri::command(async)]
fn playlist_new(app: AppHandle, me: Me, name: String, ids: Vec<i64>) -> Res<i64> {
    told(&app, me.hub.library.playlist_new(&name, &ids))
}

#[tauri::command(async)]
fn playlist_add(app: AppHandle, me: Me, id: i64, ids: Vec<i64>) -> Res<()> {
    told(&app, me.hub.library.playlist_add(id, &ids))
}

#[tauri::command(async)]
fn playlist_order(app: AppHandle, me: Me, id: i64, order: Vec<usize>) -> Res<()> {
    told(&app, me.hub.library.playlist_order(id, &order))
}

#[tauri::command(async)]
fn playlist_rename(app: AppHandle, me: Me, id: i64, name: String) -> Res<()> {
    told(&app, me.hub.library.playlist_rename(id, &name))
}

#[tauri::command(async)]
fn playlist_delete(app: AppHandle, me: Me, id: i64) -> Res<()> {
    told(&app, me.hub.library.playlist_delete(id))
}

/// Picks an .m3u, or a Spotify list as a .csv, and takes it in. None: you changed your mind.
#[tauri::command(async)]
fn playlist_open(app: AppHandle, window: Webview, me: Me) -> Res<Option<(i64, String)>> {
    let picked = app.dialog().file().set_parent(&window.window()).set_title("Open a playlist").add_filter("Playlists", &["m3u", "m3u8", "csv"]).blocking_pick_file();
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return Ok(None) };
    told(&app, me.hub.library.playlist_open(&path)).map(Some)
}

/// Every window that shows playlists looks again.
fn told<T>(app: &AppHandle, done: Res<T>) -> Res<T> {
    let _ = app.emit("playlists", ());
    done
}

#[tauri::command]
fn settings(me: Me) -> Settings {
    me.hub.settings()
}

#[tauri::command(async)]
fn change(app: AppHandle, me: Me, to: Settings) -> Res<()> {
    if !to.sound() {
        return Err("not settings".into());
    }
    let was = settings(me.clone());
    if to.on_top != was.on_top {
        me.desk.keep_on_top(&app, to.on_top);
    }
    if to.overlay_through != was.overlay_through {
        me.desk.let_clicks_through(&app, to.overlay_through);
    }
    me.desk.wear(&app, to.look());
    me.desk.resize(&app, to.size());
    me.hub.library.save("settings", &serde_json::to_string(&to).map_err(|e| e.to_string())?)?;
    let _ = app.emit("settings", to);
    Ok(())
}

/// Opens the system's folder picker, or takes your Music folder if `music` is set.
#[tauri::command(async)]
fn add_folder(app: AppHandle, window: Webview, me: Me, music: bool) -> Res<()> {
    let picked = if music {
        Some(app.path().audio_dir().map_err(|_| "there's no Music folder on this computer")?)
    } else {
        let picked = app.dialog().file().set_parent(&window.window()).set_title("Add a folder of music").blocking_pick_folder();
        picked.and_then(|p| p.into_path().ok())
    };
    if let Some(path) = picked {
        me.hub.library.add_folder(&path)?;
        me.scan(&app);
    }
    Ok(())
}

/// Folders dropped on any piece join the library, and playlists join the others.
fn dropped(app: &AppHandle, me: &Arc<App>, paths: &[PathBuf]) {
    let folders: Vec<_> = paths.iter().filter(|p| p.is_dir()).collect();
    let lists: Vec<_> = paths.iter().filter(|p| p.extension().is_some_and(|e| ["m3u", "m3u8", "csv"].iter().any(|x| e.eq_ignore_ascii_case(x)))).collect();
    if folders.is_empty() && lists.is_empty() {
        *lock(&me.hub.trouble) = Some("drop a folder or a playlist, not a song".into());
    }
    for p in lists {
        *lock(&me.hub.trouble) = Some(told(app, me.hub.library.playlist_open(p)).map_or_else(|e| e, |(_, said)| said));
    }
    for f in &folders {
        if let Err(e) = me.hub.library.add_folder(f) {
            *lock(&me.hub.trouble) = Some(e);
        }
    }
    me.tell(app);
    if !folders.is_empty() {
        me.scan(app);
    }
}

#[tauri::command(async)]
fn remove_folder(app: AppHandle, me: Me, id: i64) -> Res<()> {
    me.hub.library.remove_folder(id)?;
    let _ = app.emit("library", ());
    // another folder may hold some of the same songs
    me.scan(&app);
    Ok(())
}

#[tauri::command]
fn rescan(app: AppHandle, me: Me) {
    me.scan(&app);
}

#[tauri::command]
fn cut(window: Webview, me: Me, rows: Vec<[i32; 4]>) -> Res<()> {
    if rows.is_empty() || rows.len() > 20_000 || rows.iter().flatten().any(|v| !(0..=20_000).contains(v)) {
        return Err("not a shape".into());
    }
    me.desk.cut(&window, &rows, settings(me.clone()).overlay_through)
}

#[tauri::command]
fn ready(window: Webview, me: Me) {
    me.desk.ready(&window);
}

/// A page hit an error. If the shell never managed to draw itself there's nothing on screen, so say it out loud.
#[tauri::command]
fn broken(app: AppHandle, window: Webview, why: String, fatal: bool) {
    let why: String = why.chars().take(500).collect();
    eprintln!("{}: {why}", window.label());
    if fatal && window.label() == desk::SHELL {
        let after = app.clone();
        let say = app.dialog().message(why).title("Homescar couldn't start").kind(MessageDialogKind::Error);
        say.show(move |_| after.exit(1));
    }
}

#[tauri::command]
fn panel(app: AppHandle, me: Me, name: String) {
    me.desk.toggle(&app, &name);
    me.tell(&app);
}

/// Opens the library at the song that's playing.
#[tauri::command]
fn reveal(app: AppHandle, me: Me) {
    if !me.desk.open_panels().iter().any(|p| p == "library") {
        panel(app.clone(), me, "library".into());
    }
    let _ = app.emit("reveal", ());
}

#[tauri::command]
fn drag(window: Webview, me: Me, step: String) {
    match step.as_str() {
        "start" => me.desk.drag_start(&window),
        "move" => me.desk.drag_move(&window),
        _ => {
            me.desk.drag_end();
            me.dirty.store(true, Relaxed);
        }
    }
}

/// The television takes the whole screen.
#[tauri::command]
fn fill(app: AppHandle, me: Me, on: bool) {
    me.desk.fill(&app, on);
}

/// Is there a newer Homescar on GitHub? With `install`, fetch it, check its signature, put it in place and start again.
/// Gives back the version you have and the newer one, if there is one.
#[tauri::command]
async fn update(app: AppHandle, me: Me<'_>, install: bool) -> Res<(String, Option<String>)> {
    use tauri_plugin_updater::UpdaterExt;
    let have = app.package_info().version.to_string();
    let found = app.updater().map_err(oops)?.check().await.map_err(|e| format!("couldn't reach GitHub: {e}"))?;
    let Some(new) = found else { return Ok((have, None)) };
    if install {
        me.save();
        new.download_and_install(|_, _| {}, || {}).await.map_err(|e| format!("the new version didn't go in: {e}"))?;
        app.restart();
    }
    Ok((have, Some(new.version)))
}

#[tauri::command]
fn minimise(app: AppHandle) {
    if let Some(w) = app.get_webview(desk::SHELL) {
        let _ = w.window().minimize();
    }
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

// ---- the system's side ----

fn media_key(app: &AppHandle, me: &App, e: MediaControlEvent) {
    match e {
        MediaControlEvent::Play if !me.playing() => me.toggle(),
        MediaControlEvent::Pause | MediaControlEvent::Stop if me.playing() => me.toggle(),
        MediaControlEvent::Toggle => me.toggle(),
        MediaControlEvent::Next => me.step(1),
        MediaControlEvent::Previous => me.step(-1),
        MediaControlEvent::SetPosition(MediaPosition(p)) => me.seek(p.as_secs_f64()),
        MediaControlEvent::SeekBy(SeekDirection::Forward, by) => me.seek(me.at() + by.as_secs_f64()),
        MediaControlEvent::SeekBy(SeekDirection::Backward, by) => me.seek(me.at() - by.as_secs_f64()),
        MediaControlEvent::Quit => app.exit(0),
        MediaControlEvent::Raise => surface(app),
        _ => return,
    }
    me.tell(app);
}

fn surface(app: &AppHandle) {
    if let Some(w) = app.get_webview(desk::SHELL).map(|w| w.window()) {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn media_keys(app: &AppHandle, me: &Arc<App>) -> Option<MediaControls> {
    #[cfg(windows)]
    let hwnd = Some(app.get_webview_window(desk::SHELL)?.hwnd().ok()?.0);
    #[cfg(not(windows))]
    let hwnd = None;
    let mut keys = MediaControls::new(PlatformConfig { display_name: "Homescar", dbus_name: "homescar", hwnd })
        .map_err(|e| eprintln!("no media keys: {e:?}"))
        .ok()?;
    let (app, me) = (app.clone(), me.clone());
    keys.attach(move |e| media_key(&app, &me, e)).map_err(|e| eprintln!("no media keys: {e:?}")).ok()?;
    Some(keys)
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    // HOMESCAR_DATA keeps everything somewhere else: a USB stick, or a test
    let dir = match std::env::var_os("HOMESCAR_DATA") {
        Some(d) => PathBuf::from(d),
        None => app.path().app_data_dir()?,
    };
    std::fs::create_dir_all(&dir)?;
    let library = Library::open(&dir.join("homescar.db"))?;
    let saved: Saved = library.saved("app").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let hub = Arc::new(Hub { queue: Mutex::new(saved.queue), library, trouble: Mutex::new(None), sleep: Mutex::new(Sleep::default()) });
    let engine = Engine::start(hub.clone());
    engine.set_volume(saved.volume);
    let me = Arc::new(App {
        hub,
        engine,
        desk: Desk::default(),
        keys: Mutex::new(None),
        volume: Mutex::new(saved.volume),
        unmuted: Mutex::new(0.5),
        resume: Mutex::new(saved.at),
        scanning: AtomicBool::new(false),
        dirty: AtomicBool::new(false),
        covers: dir.join("now playing"),
    });
    app.manage(me.clone());
    let handle = app.handle().clone();
    let settings = settings(app.state());
    me.desk.build(&handle, saved.places, settings.look(), settings.size())?;
    *lock(&me.keys) = media_keys(&handle, &me);
    if settings.overlay_through {
        me.desk.let_clicks_through(&handle, true);
    }
    if settings.on_top {
        me.desk.keep_on_top(&handle, true);
    }
    if settings.play_on_start {
        me.toggle();
    }
    me.scan(&handle);
    std::thread::spawn(move || follow(me, handle));
    Ok(())
}

fn main() {
    // Wayland doesn't let a program place its own windows, and docking is nothing but that.
    // XWayland, which the usual Wayland desktops have, does.
    // On COSMIC everything shares one window that doesn't move, so it can stay on Wayland, which knows where it takes clicks.
    #[cfg(target_os = "linux")]
    if desk::staged() {
        // Pages are still drawn by the graphics card, but handed over in ordinary memory: the only way two that overlap
        // have been seen to come out right. Off altogether (WEBKIT_DISABLE_DMABUF_RENDERER), an old look stays under a new one.
        if std::env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_none() {
            std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
        }
    } else if std::env::var_os("GDK_BACKEND").is_none() {
        std::env::set_var("GDK_BACKEND", "x11");
    }

    let mut app = tauri::Builder::default();
    // opening it twice brings up the first one, but a copy with its own data folder is a player of its own
    if std::env::var_os("HOMESCAR_DATA").is_none() {
        app = app.plugin(tauri_plugin_single_instance::init(|app, _, _| surface(app)));
    }
    let app = app
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("cover", |ctx, request, reply| {
            let me = ctx.app_handle().state::<Arc<App>>().inner().clone();
            let id = request.uri().path().trim_start_matches('/').parse::<i64>();
            tauri::async_runtime::spawn_blocking(move || {
                let found = id.ok().and_then(|id| me.hub.library.cover(id));
                let r = tauri::http::Response::builder();
                let r = match &found {
                    Some((kind, _)) => r.header("Content-Type", *kind).header("Cache-Control", "max-age=3600"),
                    None => r.status(404),
                };
                if let Ok(r) = r.body(found.map_or(vec![], |f| f.1)) {
                    reply.respond(r);
                }
            });
        })
        .register_asynchronous_uri_scheme_protocol("film", |ctx, request, reply| {
            let me = ctx.app_handle().state::<Arc<App>>().inner().clone();
            let id = request.uri().path().trim_start_matches('/').parse::<i64>();
            let range = request.headers().get("Range").and_then(|r| r.to_str().ok()).unwrap_or("").to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let file = id.ok().and_then(|id| me.hub.library.film(id));
                let r = tauri::http::Response::builder();
                let r = match file.and_then(|f| piece_of(&f, &range).ok()) {
                    Some((from, data, all)) if !data.is_empty() => r
                        .status(206)
                        .header("Content-Type", "video/mp4")
                        .header("Accept-Ranges", "bytes")
                        .header("Content-Range", format!("bytes {from}-{}/{all}", from + data.len() as u64 - 1))
                        .body(data),
                    Some((_, _, all)) => r.status(416).header("Content-Range", format!("bytes */{all}")).body(vec![]),
                    None => r.status(404).body(vec![]),
                };
                if let Ok(r) = r {
                    reply.respond(r);
                }
            });
        })
        .setup(setup)
        .on_window_event(|w, e| {
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = e {
                dropped(w.app_handle(), &w.state::<Arc<App>>(), paths);
            }
            if let tauri::WindowEvent::Moved(at) = e {
                let me = w.state::<Arc<App>>();
                if let Some(w) = w.app_handle().get_webview(w.label()) {
                    if me.desk.moved(&w, (at.x, at.y)) {
                        me.dirty.store(true, Relaxed);
                    }
                }
            }
            if let tauri::WindowEvent::Resized(_) = e {
                if w.label() == desk::STAGE {
                    w.state::<Arc<App>>().desk.stage_resized(w.app_handle());
                }
            }
            // closing a panel from outside (Alt+F4) puts it away; closing the shell (or the stage) closes everything
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                if w.label() == desk::SHELL || w.label() == desk::STAGE {
                    w.app_handle().exit(0);
                    return;
                }
                api.prevent_close();
                let me = w.state::<Arc<App>>();
                if me.desk.open_panels().iter().any(|p| p == w.label()) {
                    me.desk.toggle(w.app_handle(), w.label());
                    me.tell(w.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            now, frame, toggle, click, step, seek, sleep, set_volume, mute, set_shuffle, set_repeat, play_tracks, channel, enqueue, queue, queue_jump,
            queue_remove, queue_move, queue_clear, queue_unclear, tracks, folders, playlists, filled, playlist_new, playlist_add, playlist_order,
            playlist_rename, playlist_delete, playlist_open, settings, change, add_folder, remove_folder, rescan, cut, ready, broken, panel, reveal, drag, fill, update, minimise, quit
        ])
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app, e| {
            if let tauri::RunEvent::Exit = e {
                app.state::<Arc<App>>().save();
            }
        }),
        Err(e) => {
            eprintln!("Homescar couldn't start: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `recording` takes their shape on trust, so they had better have it.
    #[test]
    fn every_sound_is_the_right_shape() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/sounds");
        let files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| std::fs::read(f.unwrap().path()).unwrap()).collect();
        assert_eq!(files.len(), 9 * 5);
        for wav in files {
            assert_eq!(&wav[20..36], b"\x01\0\x01\0\x44\xac\0\0\x88\x58\x01\0\x02\0\x10\0");
            assert_eq!(&wav[36..40], b"data");
            let frames = recording(&wav);
            assert_eq!(frames.len() * 2 + 44, wav.len());
            assert!(frames.iter().any(|f| f[0].abs() > 0.2), "silent");
        }
    }

    #[test]
    fn serves_a_video_piece_by_piece() {
        let file = std::env::temp_dir().join(format!("homescar-{}.mp4", std::process::id()));
        std::fs::write(&file, vec![7; (1 << 20) + 10]).unwrap();
        let got = |range| piece_of(&file, range).map(|(from, data, all)| (from, data.len(), all)).unwrap();
        let all = (1 << 20) + 10;
        assert_eq!(got("bytes=0-"), (0, 1 << 20, all), "a megabyte at most");
        assert_eq!(got("bytes=1048576-"), (1 << 20, 10, all));
        assert_eq!(got("bytes=5-9"), (5, 5, all));
        assert_eq!(got("bytes=9-5").1, 0);
        assert_eq!(got("bytes=99999999999-").1, 0, "past the end there is nothing");
        assert_eq!(got("nonsense"), (0, 1 << 20, all));
        std::fs::remove_file(&file).unwrap();
    }
}
