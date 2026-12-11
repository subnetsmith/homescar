#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desk;
mod engine;
mod library;
mod queue;
mod resample;

use desk::{Desk, Places};
use engine::{Engine, Source};
use library::{Folder, Library, Res, Track};
use queue::{Entry, Queue, Repeat};
use serde::{Deserialize, Serialize};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The part of the app the sound engine asks questions of.
struct Hub {
    queue: Mutex<Queue>,
    library: Library,
    /// Something to tell the user, once.
    trouble: Mutex<Option<String>>,
}

impl Source for Hub {
    fn path(&self, uid: u64) -> Option<PathBuf> {
        let track = lock(&self.queue).track(uid)?;
        self.library.path(track)
    }
    fn next(&self, uid: u64) -> Option<u64> {
        lock(&self.queue).after(uid)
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
}

impl App {
    fn now(&self) -> Now {
        let (uid, id, shuffle, repeat) = {
            let q = lock(&self.hub.queue);
            (q.current, q.track(q.current), q.shuffle, q.repeat)
        };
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
        }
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
        let to = if to.is_finite() { to.max(0.0) } else { 0.0 };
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

/// Follows the engine: moves the marker along the queue as songs change, and saves now and then.
fn follow(me: Arc<App>, app: AppHandle) {
    let (mut last, mut shown) = (0, 0);
    let mut saved = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(60));
        let uid = me.engine.now().0;
        if uid != last {
            if uid != 0 {
                lock(&me.hub.queue).current = uid;
            } else if !me.engine.paused() {
                me.finish();
            }
            last = uid;
            me.tell(&app);
        }
        let current = lock(&me.hub.queue).current;
        if current != shown {
            shown = current;
            me.show_on_keys();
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

#[tauri::command]
fn toggle(app: AppHandle, me: Me) {
    me.toggle();
    me.tell(&app);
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

#[tauri::command]
fn set_volume(app: AppHandle, me: Me, v: f32) {
    let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    *lock(&me.volume) = v;
    me.engine.set_volume(v);
    me.tell(&app);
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
    lock(&me.hub.queue).clear();
    me.play(0, 0.0);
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

/// Opens the system's folder picker, or takes your Music folder if `music` is set.
#[tauri::command(async)]
fn add_folder(app: AppHandle, window: WebviewWindow, me: Me, music: bool) -> Res<()> {
    let picked = if music {
        Some(app.path().audio_dir().map_err(|_| "there's no Music folder on this computer")?)
    } else {
        let picked = app.dialog().file().set_parent(&window).set_title("Add a folder of music").blocking_pick_folder();
        picked.and_then(|p| p.into_path().ok())
    };
    if let Some(path) = picked {
        me.hub.library.add_folder(&path)?;
        me.scan(&app);
    }
    Ok(())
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
fn cut(window: WebviewWindow, rows: Vec<[i32; 4]>) -> Res<()> {
    if rows.is_empty() || rows.len() > 20_000 || rows.iter().flatten().any(|v| !(0..=20_000).contains(v)) {
        return Err("not a shape".into());
    }
    desk::cut(&window, &rows)
}

#[tauri::command]
fn ready(window: WebviewWindow, me: Me) {
    me.desk.ready(&window);
}

#[tauri::command]
fn panel(app: AppHandle, me: Me, name: String) {
    me.desk.toggle(&app, &name);
    me.tell(&app);
}

#[tauri::command]
fn drag(window: WebviewWindow, me: Me, step: String) {
    match step.as_str() {
        "start" => me.desk.drag_start(&window),
        "move" => me.desk.drag_move(&window),
        _ => {
            me.desk.drag_end();
            me.dirty.store(true, Relaxed);
        }
    }
}

#[tauri::command]
fn minimise(app: AppHandle) {
    if let Some(w) = app.get_webview_window(desk::SHELL) {
        let _ = w.minimize();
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
    if let Some(w) = app.get_webview_window(desk::SHELL) {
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
    let hub = Arc::new(Hub { queue: Mutex::new(saved.queue), library, trouble: Mutex::new(None) });
    let engine = Engine::start(hub.clone());
    engine.set_volume(saved.volume);
    let me = Arc::new(App {
        hub,
        engine,
        desk: Desk::default(),
        keys: Mutex::new(None),
        volume: Mutex::new(saved.volume),
        resume: Mutex::new(saved.at),
        scanning: AtomicBool::new(false),
        dirty: AtomicBool::new(false),
        covers: dir.join("now playing"),
    });
    app.manage(me.clone());
    let handle = app.handle().clone();
    me.desk.build(&handle, saved.places)?;
    *lock(&me.keys) = media_keys(&handle, &me);
    me.scan(&handle);
    std::thread::spawn(move || follow(me, handle));
    Ok(())
}

fn main() {
    // Wayland doesn't let a program place its own windows, and docking is nothing but that.
    // XWayland, which the usual Wayland desktops have, does.
    #[cfg(target_os = "linux")]
    if std::env::var_os("GDK_BACKEND").is_none() {
        std::env::set_var("GDK_BACKEND", "x11");
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| surface(app)))
        .plugin(tauri_plugin_dialog::init())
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
        .setup(setup)
        .on_window_event(|w, e| {
            // closing a panel from outside (Alt+F4) puts it away; closing the shell closes everything
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                if w.label() == desk::SHELL {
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
            now, frame, toggle, step, seek, set_volume, set_shuffle, set_repeat, play_tracks, enqueue, queue, queue_jump, queue_remove,
            queue_move, queue_clear, tracks, folders, add_folder, remove_folder, rescan, cut, ready, panel, drag, minimise, quit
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
