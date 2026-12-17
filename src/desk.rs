//! The pieces on your desktop: the shell, and the panels that dock to it.
//!
//! Each piece is its own window, cut to the shape of its picture so clicks beside it reach what is behind.
//! A docked panel has one home spot against the shell and moves with it. Opening a panel near the edge of the
//! screen nudges the shell over to make room, and closing it lets the shell go home again.
//! The overlay is a piece too, but a free one: it floats over everything and docks to nothing.
//!
//! COSMIC draws a line round every window that isn't maximised and lists each one in its launcher. There the pieces
//! (all but the overlay) share one see-through window instead, the stage: maximised, and taking clicks only where a
//! piece is, so the rest reach whatever is behind. Positions are then from the stage's corner, not the screen's.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, Webview, WebviewBuilder, WebviewUrl, WebviewWindowBuilder};

pub const SHELL: &str = "shell";
pub const STAGE: &str = "stage";
/// Room for the tallest and the widest body; each is cut to its own size.
const SHELL_SIZE: (f64, f64) = (390.0, 430.0);
pub const OVERLAY: &str = "overlay";
const OVERLAY_SIZE: (f64, f64) = (340.0, 84.0);

struct Piece {
    label: &'static str,
    title: &'static str,
    size: (f64, f64),
}
const PANELS: [Piece; 3] = [
    Piece { label: "library", title: "Homescar library", size: (800.0, 520.0) },
    Piece { label: "queue", title: "Homescar queue", size: (300.0, 400.0) },
    Piece { label: "settings", title: "Homescar settings", size: (360.0, 420.0) },
];
/// How big a look is drawn, the same as in looks.css.
fn body(look: &str) -> (f64, f64) {
    match look {
        "" | "limpet" | "abalone" | "squid" => (340.0, 304.0),
        "tape" => (230.0, 407.0),
        "tv" => (330.0, 339.0),
        "scope" => (370.0, 242.0),
        "walkman" => (235.0, 312.0),
        "meter" => (205.0, 401.0),
        "laptop" => (370.0, 363.0),
        "craft" => (300.0, 330.0),
        "manga" => (350.0, 240.0),
        "stream" => (368.0, 92.0),
        _ => (280.0, 190.0),
    }
}
/// Panels grow with the player only so far: they're for reading, and the library is big to start with.
const PANEL_ZOOM: f64 = 1.25;
/// How close counts as docked, before screen scaling.
const PULL: f64 = 30.0;

type Spot = (i32, i32);

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Places {
    shell: Option<Spot>,
    panels: BTreeMap<String, Panel>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Panel {
    open: bool,
    /// None is docked.
    at: Option<Spot>,
}

/// What decides where a docked panel sits, besides the shell: the screen's scale, and the look.
#[derive(Clone, Copy)]
struct Fit {
    /// Real pixels to one of the player's own.
    scale: f64,
    /// And to one of a panel's.
    panel: f64,
    body: (f64, f64),
}

impl Places {
    /// Someone dragged this piece here. A panel close to its home spot clicks into it.
    fn put(&mut self, label: &str, to: Spot, fit: Fit) {
        if label == SHELL {
            self.shell = Some(to);
        } else if let Some(home) = self.shell.and_then(|s| home_spot(label, s, fit)) {
            let near = ((to.0 - home.0) as f64).hypot((to.1 - home.1) as f64) < PULL * fit.scale;
            if let Some(p) = self.panels.get_mut(label) {
                p.at = (!near).then_some(to);
            }
        } else if let Some(p) = self.panels.get_mut(label) {
            p.at = Some(to);
        }
    }

    /// Where every piece belongs right now.
    fn spots(&self, fit: Fit) -> Vec<(&str, Spot)> {
        let Some(at) = self.shell else { return vec![] };
        let panels = self.panels.iter().filter_map(|(l, p)| Some((l.as_str(), p.at.or(home_spot(l, at, fit))?)));
        std::iter::once((SHELL, at)).chain(panels).collect()
    }
}

struct Drag {
    label: String,
    /// From the window's corner to the pointer.
    grab: (f64, f64),
}

#[derive(Default)]
pub struct Desk {
    places: Mutex<Places>,
    drag: Mutex<Option<Drag>>,
    /// Where the shell was before it was nudged to make room. (Always locked after `places`.)
    home: Mutex<Option<Spot>>,
    /// The size of what the shell is wearing.
    body: Mutex<(f64, f64)>,
    /// How much bigger than usual everything is.
    size: Mutex<f64>,
    /// On the stage: the pieces showing, where each takes clicks (GTK's units, from its own corner), and the TV filling it.
    shown: Mutex<BTreeSet<String>>,
    shapes: Mutex<BTreeMap<String, Vec<[i32; 4]>>>,
    filling: Mutex<bool>,
}

/// One window for everything: on COSMIC, or when HOMESCAR_STAGE says 1 (a test) or 0.
pub fn staged() -> bool {
    cfg!(target_os = "linux")
        && match std::env::var("HOMESCAR_STAGE").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_uppercase().contains("COSMIC")),
        }
}

fn on_stage(label: &str) -> bool {
    label != OVERLAY && staged()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn home_spot(label: &str, shell: Spot, fit: Fit) -> Option<Spot> {
    let panel = PANELS.iter().find(|p| p.label == label)?;
    let (w, h, p) = (fit.body.0 * fit.scale, fit.body.1 * fit.scale, fit.panel);
    // each window has a see-through edge of 10 of its own pixels
    let (edge, gap) = (10.0 * (fit.scale - p), 8.0 * p);
    // the queue is wider than some: it reaches out under settings if they end above it, or else the library moves over
    let short = h < 400.0 * p;
    let (x, y) = match label {
        "library" => (if short { w.max(280.0 * p) } else { w } + gap, 0.0),
        "queue" => (if short { 0.0 } else { w.min(280.0 * p) - 280.0 * p }, h + gap),
        _ => ((12.0 - panel.size.0) * p, 0.0),
    };
    Some((shell.0 + (edge + x).round() as i32, shell.1 + (edge + y).round() as i32))
}

impl Desk {
    /// What to remember. A nudged shell is remembered at its real home.
    pub fn places(&self) -> Places {
        let mut p = lock(&self.places).clone();
        if let Some(h) = *lock(&self.home) {
            p.shell = Some(h);
        }
        p
    }

    pub fn build(&self, app: &AppHandle, places: Places, look: &str, size: f64) -> tauri::Result<()> {
        *lock(&self.size) = size;
        *lock(&self.places) = places;
        *lock(&self.body) = body(look);
        let screen = app.primary_monitor()?;
        if staged() {
            let mut stage = tauri::window::WindowBuilder::new(app, STAGE).title("Homescar").decorations(false).shadow(false).transparent(true).maximized(true);
            // with no window manager (a test) nothing maximises it, so it starts the size of the screen anyway
            if let Some(m) = &screen {
                let s = m.size().to_logical::<f64>(m.scale_factor());
                stage = stage.position(0.0, 0.0).inner_size(s.width, s.height);
            }
            let stage = stage.build()?;
            for (label, size, zoom) in self.zooms().filter(|z| z.0 != OVERLAY) {
                let piece = stage.add_child(page(label), LogicalPosition::new(0.0, 0.0), LogicalSize::new(size.0 * zoom, size.1 * zoom))?;
                #[cfg(target_os = "linux")]
                piece.with_webview(|w| draw_whole(&w.inner()))?;
                piece.hide()?;
            }
            // nothing takes clicks until something is drawn
            self.reshape(app);
        } else {
            let shell = window(app, SHELL, "Homescar", SHELL_SIZE, size).build()?;
            for p in PANELS {
                window(app, p.label, p.title, p.size, size.min(PANEL_ZOOM)).parent(&shell)?.skip_taskbar(true).build()?;
            }
        }
        let Some(shell) = app.get_webview(SHELL) else { return Ok(()) };
        let scale = shell.window().scale_factor()? * size;
        let kept = |s: &Spot, z| staged() || on_screen(app, *s, z, scale);
        let saved = lock(&self.places).shell.filter(|s| kept(s, SHELL_SIZE));
        let spot = match (saved, &screen) {
            (Some(s), _) => s,
            (None, Some(m)) => {
                let (p, s) = (if staged() { Default::default() } else { *m.position() }, m.size());
                (p.x + s.width as i32 / 5, p.y + s.height as i32 / 4)
            }
            (None, None) => (200, 200),
        };
        lock(&self.places).shell = Some(spot);
        put_at(&shell, spot);
        for p in PANELS {
            let mut places = lock(&self.places);
            let panel = places.panels.entry(p.label.into()).or_default();
            // a panel left on a screen that's gone comes back to the shell
            panel.at = panel.at.filter(|s| kept(s, p.size));
        }
        // nobody's child, so it stays when the shell is minimised; and it never takes the keyboard from a game
        window(app, OVERLAY, "Homescar overlay", OVERLAY_SIZE, size).skip_taskbar(true).always_on_top(true).focusable(false).build()?;
        let mut places = lock(&self.places);
        let overlay = places.panels.entry(OVERLAY.into()).or_default();
        overlay.at = overlay.at.filter(|s| on_screen(app, *s, OVERLAY_SIZE, scale)).or(screen.map(|m| {
            let (area, px) = (m.work_area(), |v: f64| (v * scale) as i32);
            let (w, h) = (area.size.width as i32, area.size.height as i32);
            (area.position.x + w - px(OVERLAY_SIZE.0 + 8.0), area.position.y + h - px(OVERLAY_SIZE.1 + 8.0))
        }));
        drop(places);
        self.zoom(app);
        Ok(())
    }

    fn zooms(&self) -> impl Iterator<Item = (&'static str, (f64, f64), f64)> {
        let size = *lock(&self.size);
        let panels = PANELS.iter().map(move |p| (p.label, p.size, size.min(PANEL_ZOOM)));
        [(SHELL, SHELL_SIZE, size), (OVERLAY, OVERLAY_SIZE, size)].into_iter().chain(panels)
    }

    fn zoom(&self, app: &AppHandle) {
        for (label, size, zoom) in self.zooms() {
            let Some(w) = app.get_webview(label) else { continue };
            let _ = w.set_zoom(zoom);
            let room = LogicalSize::new(size.0 * zoom, size.1 * zoom);
            if on_stage(label) {
                let _ = w.set_size(room);
                continue;
            }
            let w = w.window();
            let _ = w.set_size(room);
            // GTK only resizes a window people can't resize if what's in it asks for the room
            #[cfg(target_os = "linux")]
            let _ = app.run_on_main_thread(move || {
                use gtk::prelude::WidgetExt;
                if let Ok(g) = w.gtk_window() {
                    g.set_size_request((size.0 * zoom) as i32, (size.1 * zoom) as i32);
                }
            });
        }
    }

    pub fn resize(&self, app: &AppHandle, size: f64) {
        let was = std::mem::replace(&mut *lock(&self.size), size);
        if was == size {
            return;
        }
        self.zoom(app);
        // the overlay usually sits in a corner, so the side nearest the edge of the screen stays where it is
        if let Some((w, m)) = app.get_webview_window(OVERLAY).and_then(|w| w.current_monitor().ok().flatten().map(|m| (w, m))) {
            let scale = w.scale_factor().unwrap_or(1.0);
            let stay = |at: i32, long: f64, from: i32, all: u32| {
                let far = at as f64 + long * was * scale / 2.0 > from as f64 + all as f64 / 2.0;
                at + if far { (long * (was - size) * scale).round() as i32 } else { 0 }
            };
            if let Some(at) = lock(&self.places).panels.get_mut(OVERLAY).and_then(|p| p.at.as_mut()) {
                let (p, s) = (m.work_area().position, m.work_area().size);
                *at = (stay(at.0, OVERLAY_SIZE.0, p.x, s.width), stay(at.1, OVERLAY_SIZE.1, p.y, s.height));
            }
        }
        self.make_room(app);
        self.arrange(app);
    }

    /// The shell takes the whole screen, with nothing else in front of it.
    pub fn fill(&self, app: &AppHandle, on: bool) {
        let Some(shell) = app.get_webview(SHELL) else { return };
        *lock(&self.filling) = on;
        for w in self.open_panels().iter().filter_map(|l| app.get_webview(l)) {
            self.show(&w, !on);
        }
        let _ = shell.window().set_fullscreen(on);
        if on {
            self.stage_resized(app);
        } else {
            self.zoom(app);
            self.arrange(app);
            let _ = shell.window().set_focus();
        }
    }

    /// The stage is maximised, or full screen, or back: the TV fills it, or the pieces find room in it.
    pub fn stage_resized(&self, app: &AppHandle) {
        let (Some(stage), Some(shell)) = (app.get_window(STAGE), app.get_webview(SHELL)) else { return };
        if *lock(&self.filling) {
            let _ = shell.set_position(PhysicalPosition::new(0, 0));
            let _ = stage.inner_size().map(|s| shell.set_size(s));
            self.reshape(app);
        } else {
            self.make_room(app);
            self.arrange(app);
        }
    }

    fn show(&self, w: &Webview, on: bool) {
        if !on_stage(w.label()) {
            let w = w.window();
            let _ = if on { w.show() } else { w.hide() };
            return;
        }
        let _ = if on { w.show() } else { w.hide() };
        let mut shown = lock(&self.shown);
        if on {
            shown.insert(w.label().into());
        } else {
            shown.remove(w.label());
        }
    }

    /// A page calls this once it has drawn itself, so nothing is ever seen half-made.
    pub fn ready(&self, w: &Webview) {
        let open = w.label() == SHELL || lock(&self.places).panels.get(w.label()).is_some_and(|p| p.open);
        if open {
            if w.label() != SHELL && w.label() != OVERLAY {
                self.make_room(w.app_handle());
            }
            self.arrange(w.app_handle());
            self.show(w, true);
            self.reshape(w.app_handle());
        }
    }

    pub fn open_panels(&self) -> Vec<String> {
        lock(&self.places).panels.iter().filter(|(_, p)| p.open).map(|(k, _)| k.clone()).collect()
    }

    pub fn toggle(&self, app: &AppHandle, label: &str) {
        let Some(w) = app.get_webview(label) else { return };
        let open = match lock(&self.places).panels.get_mut(label) {
            Some(p) => {
                p.open = !p.open;
                p.open
            }
            None => return,
        };
        if !open {
            self.show(&w, false);
        }
        if label != OVERLAY {
            self.make_room(app);
        }
        self.arrange(app);
        if open {
            self.show(&w, true);
            self.reshape(app);
        }
    }

    /// The look changed, and with it where the panels dock.
    pub fn wear(&self, app: &AppHandle, look: &str) {
        let new = body(look);
        if std::mem::replace(&mut *lock(&self.body), new) != new {
            self.make_room(app);
            self.arrange(app);
        }
    }

    fn fit(&self, shell: &Webview) -> Fit {
        let (screen, size) = (shell.window().scale_factor().unwrap_or(1.0), *lock(&self.size));
        Fit { scale: screen * size, panel: screen * size.min(PANEL_ZOOM), body: *lock(&self.body) }
    }

    /// Shift the shell from its home just enough that it and its docked panels all fit on its screen.
    fn make_room(&self, app: &AppHandle) {
        let Some(shell) = app.get_webview(SHELL) else { return };
        let area = if staged() {
            let Ok(s) = shell.window().inner_size() else { return };
            (0, 0, s.width, s.height)
        } else {
            let Ok(Some(m)) = shell.window().current_monitor() else { return };
            let a = m.work_area();
            (a.position.x, a.position.y, a.size.width, a.size.height)
        };
        let fit = self.fit(&shell);
        let mut places = lock(&self.places);
        let mut home = lock(&self.home);
        let Some(at) = home.or(places.shell) else { return };
        let mut all = vec![(at, ((fit.body.0 + 20.0) * fit.scale, (fit.body.1 + 20.0) * fit.scale))];
        for p in PANELS {
            if places.panels.get(p.label).is_some_and(|p| p.open && p.at.is_none()) {
                all.extend(home_spot(p.label, at, fit).map(|s| (s, (p.size.0 * fit.panel, p.size.1 * fit.panel))));
            }
        }
        let px = |v: f64| v as i32;
        let (left, top) = (area.0, area.1);
        let dx = nudge(all.iter().map(|(s, z)| (s.0, s.0 + px(z.0))), left, left + area.2 as i32);
        let dy = nudge(all.iter().map(|(s, z)| (s.1, s.1 + px(z.1))), top, top + area.3 as i32);
        *home = ((dx, dy) != (0, 0)).then_some(at);
        places.shell = Some((at.0 + dx, at.1 + dy));
    }

    /// Linux keeps one shape for both "where is it" and "does it take clicks", so there `cut` sees to it.
    pub fn let_clicks_through(&self, app: &AppHandle, on: bool) {
        #[cfg(windows)]
        if let Some(w) = app.get_webview_window(OVERLAY) {
            let _ = w.set_ignore_cursor_events(on);
        }
        #[cfg(not(windows))]
        let _ = (app, on);
    }

    pub fn cut(&self, w: &Webview, rows: &[[i32; 4]], through: bool) -> Result<(), String> {
        if cfg!(target_os = "linux") && through && w.label() == OVERLAY {
            return cut(w, &[[0, 0, 1, 1]], 1.0);
        }
        // a zoomed page on Linux still counts in pixels of the usual size
        let zoom = self.zooms().find(|z| z.0 == w.label()).map_or(1.0, |z| z.2);
        if !on_stage(w.label()) {
            return cut(w, rows, zoom);
        }
        let rows = in_gtk(rows, w.window().scale_factor().unwrap_or(1.0), zoom);
        lock(&self.shapes).insert(w.label().into(), rows);
        self.reshape(w.app_handle());
        Ok(())
    }

    /// The stage takes clicks where the pieces showing take them, and nowhere else.
    fn reshape(&self, app: &AppHandle) {
        let (Some(stage), Some(shell)) = (app.get_window(STAGE), app.get_webview(SHELL)) else { return };
        let scale = stage.scale_factor().unwrap_or(1.0);
        let spots: BTreeMap<String, Spot> = if *lock(&self.filling) {
            [(SHELL.to_owned(), (0, 0))].into()
        } else {
            let places = lock(&self.places).clone();
            places.spots(self.fit(&shell)).into_iter().map(|(l, s)| (l.to_owned(), s)).collect()
        };
        let shown = lock(&self.shown).clone();
        let shapes = lock(&self.shapes);
        let mut rects = vec![];
        for (at, rows) in shown.iter().filter_map(|l| Some((spots.get(l)?, shapes.get(l)?))) {
            let (x, y) = ((at.0 as f64 / scale).round() as i32, (at.1 as f64 / scale).round() as i32);
            rects.extend(rows.iter().map(|r| [r[0] + x, r[1] + y, r[2], r[3]]));
        }
        take_clicks(&stage, rects);
    }

    pub fn keep_on_top(&self, app: &AppHandle, on: bool) {
        #[cfg(not(windows))]
        if let Some(w) = app.get_webview(SHELL) {
            let _ = w.window().set_always_on_top(on);
        }
        // Lifting the shell should lift its panels too, but now and then Windows takes just one of them and leaves
        // the rest, shell included. So each goes up by itself. Coming down together has never gone wrong.
        #[cfg(windows)]
        for label in [SHELL].into_iter().chain(PANELS.iter().map(|p| p.label).filter(|_| on)) {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            let Some(Ok(hwnd)) = app.get_webview_window(label).map(|w| w.hwnd()) else { continue };
            let (z, alone) = if on { (HWND_TOPMOST, SWP_NOOWNERZORDER) } else { (HWND_NOTOPMOST, 0) };
            // SAFETY: plain numbers and our own window.
            unsafe { SetWindowPos(hwnd.0 as _, z, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | alone) };
        }
    }

    /// Put every window where `places` says.
    fn arrange(&self, app: &AppHandle) {
        let places = lock(&self.places).clone();
        let Some(shell) = app.get_webview(SHELL) else { return };
        let filling = *lock(&self.filling) && staged();
        for (label, spot) in places.spots(self.fit(&shell)) {
            if let Some(w) = app.get_webview(label).filter(|_| !(filling && label == SHELL)) {
                put_at(&w, spot);
            }
        }
        self.reshape(app);
    }

    /// Where the pointer is: on the screen, or on the stage.
    fn pointer(&self, w: &Webview) -> Option<(f64, f64)> {
        if on_stage(w.label()) {
            return stage_pointer(w.app_handle());
        }
        w.window().cursor_position().ok().map(|c| (c.x, c.y))
    }

    pub fn drag_start(&self, w: &Webview) {
        // Wayland won't let a program place its own window, so there the desktop does the moving and `moved` follows it
        if desktop_moves() && !on_stage(w.label()) {
            let _ = w.window().start_dragging();
            return;
        }
        let at = if on_stage(w.label()) {
            let places = lock(&self.places).clone();
            let spots = places.spots(self.fit(w));
            spots.into_iter().find(|s| s.0 == w.label()).map(|s| s.1)
        } else {
            w.window().outer_position().ok().map(|p| (p.x, p.y))
        };
        if let (Some(c), Some(p)) = (self.pointer(w), at) {
            *lock(&self.drag) = Some(Drag { label: w.label().into(), grab: (c.0 - p.0 as f64, c.1 - p.1 as f64) });
        }
    }

    pub fn drag_move(&self, w: &Webview) {
        let (to, label) = match (&*lock(&self.drag), self.pointer(w)) {
            (Some(d), Some(c)) => (((c.0 - d.grab.0).round() as i32, (c.1 - d.grab.1).round() as i32), d.label.clone()),
            _ => return,
        };
        {
            let mut places = lock(&self.places);
            if label == SHELL && places.shell != Some(to) {
                // you chose a new spot, so there's no going back to the old one
                *lock(&self.home) = None;
            }
            places.put(&label, to, self.fit(w));
        }
        self.arrange(w.app_handle());
    }

    pub fn drag_end(&self) {
        *lock(&self.drag) = None;
    }

    /// Where the desktop moved a window to. Returns whether that was news.
    pub fn moved(&self, w: &Webview, to: Spot) -> bool {
        let app = w.app_handle();
        let Some(shell) = app.get_webview(SHELL).filter(|_| desktop_moves() && !staged()) else { return false };
        let fit = self.fit(&shell);
        let mut places = lock(&self.places);
        if w.label() == SHELL {
            if places.shell == Some(to) {
                return false; // where we put it ourselves
            }
            *lock(&self.home) = None;
        }
        places.put(w.label(), to, fit);
        let spots: Vec<_> = places.spots(fit).into_iter().map(|(l, s)| (l.to_owned(), s)).collect();
        drop(places); // moving a panel tells us so at once, on this same thread
        // the docked panels follow the shell; nothing moves the window the desktop is moving
        for (label, (x, y)) in spots.into_iter().filter(|s| w.label() == SHELL && s.0 != SHELL) {
            if let Some(p) = app.get_webview(&label) {
                put_at(&p, (x, y));
            }
        }
        true
    }
}

fn desktop_moves() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// The smallest shift that brings every span inside lo..hi (the left or top edge wins if they can't all fit).
fn nudge(spans: impl Iterator<Item = (i32, i32)>, lo: i32, hi: i32) -> i32 {
    let (a, b) = spans.fold((i32::MAX, i32::MIN), |(a, b), (x, y)| (a.min(x), b.max(y)));
    (hi - b).min(0).max(lo - a)
}

/// Moves a piece: its own window, or itself on the stage.
fn put_at(w: &Webview, (x, y): Spot) {
    let to = PhysicalPosition::new(x, y);
    let _ = if on_stage(w.label()) { w.set_position(to) } else { w.window().set_position(to) };
}

/// A piece of the stage.
fn page(label: &str) -> WebviewBuilder<tauri::Wry> {
    let mut page = WebviewBuilder::new(label, WebviewUrl::App(format!("{label}.html").into())).transparent(true);
    if let Some(dir) = std::env::var_os("HOMESCAR_DATA") {
        page = page.data_directory(std::path::Path::new(&dir).join("webview"));
    }
    page
}

fn window<'a>(app: &'a AppHandle, label: &str, title: &str, size: (f64, f64), zoom: f64) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let mut window = WebviewWindowBuilder::new(app, label, WebviewUrl::App(format!("{label}.html").into()));
    if let Some(dir) = std::env::var_os("HOMESCAR_DATA") {
        window = window.data_directory(std::path::Path::new(&dir).join("webview"));
    }
    window
        .title(title)
        .inner_size(size.0 * zoom, size.1 * zoom)
        .resizable(false)
        .maximizable(false)
        .decorations(false)
        .shadow(false)
        .transparent(true)
        .visible(false)
}

/// Is the middle of it on a screen?
fn on_screen(app: &AppHandle, at: Spot, size: (f64, f64), scale: f64) -> bool {
    let mid = (at.0 + (size.0 * scale / 2.0) as i32, at.1 + (size.1 * scale / 2.0) as i32);
    app.available_monitors().unwrap_or_default().iter().any(|m| {
        let (p, s) = (m.position(), m.size());
        (p.x..p.x + s.width as i32).contains(&mid.0) && (p.y..p.y + s.height as i32).contains(&mid.1)
    })
}

/// Cut the window to these rows of `[x, y, width, height]`, in real pixels.
#[cfg(windows)]
fn cut(w: &Webview, rows: &[[i32; 4]], _zoom: f64) -> Result<(), String> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{ExtCreateRegion, SetWindowRgn, RDH_RECTANGLES, RGNDATA, RGNDATAHEADER};
    let rects: Vec<RECT> =
        rows.iter().map(|r| RECT { left: r[0], top: r[1], right: r[0] + r[2], bottom: r[1] + r[3] }).collect();
    let head = std::mem::size_of::<RGNDATAHEADER>();
    let bytes = head + std::mem::size_of_val(&rects[..]);
    // u32s, because the header needs their alignment
    let mut data = vec![0u32; bytes.div_ceil(4)];
    let header = RGNDATAHEADER {
        dwSize: head as u32,
        iType: RDH_RECTANGLES,
        nCount: rects.len() as u32,
        nRgnSize: 0,
        rcBound: RECT { left: 0, top: 0, right: i16::MAX as i32, bottom: i16::MAX as i32 },
    };
    let hwnd = w.window().hwnd().map_err(|e| e.to_string())?;
    // SAFETY: `data` is at least `bytes` long and holds one header and then `rects`.
    // SetWindowRgn takes the region over, so it isn't freed here.
    unsafe {
        let at = data.as_mut_ptr().cast::<u8>();
        std::ptr::write(at.cast(), header);
        std::ptr::copy_nonoverlapping(rects.as_ptr().cast::<u8>(), at.add(head), bytes - head);
        let region = ExtCreateRegion(std::ptr::null(), bytes as u32, at.cast::<RGNDATA>());
        if region.is_null() || SetWindowRgn(hwnd.0 as _, region, 1) == 0 {
            return Err("Windows didn't take the shape".into());
        }
    }
    Ok(())
}

/// Linux only needs to know where clicks count: what is drawn there is already see-through.
#[cfg(target_os = "linux")]
fn cut(w: &Webview, rows: &[[i32; 4]], zoom: f64) -> Result<(), String> {
    let w = w.window();
    let rows = in_gtk(rows, w.scale_factor().unwrap_or(1.0), zoom);
    w.gtk_window().map(|g| shape(&g, &rows)).map_err(|e| e.to_string())
}

/// Real pixels of a page to GTK's: a zoomed page on Linux still counts in pixels of the usual size.
fn in_gtk(rows: &[[i32; 4]], scale: f64, zoom: f64) -> Vec<[i32; 4]> {
    let px = |v: i32| (v as f64 * zoom / scale).round() as i32;
    rows.iter().map(|r| [px(r[0]), px(r[1]), px(r[2]), px(r[3]).max(1)]).collect()
}

#[cfg(target_os = "linux")]
fn shape(g: &gtk::ApplicationWindow, rows: &[[i32; 4]]) {
    use gtk::prelude::WidgetExt;
    let rects: Vec<_> = rows.iter().map(|r| gtk::cairo::RectangleInt::new(r[0], r[1], r[2], r[3])).collect();
    g.input_shape_combine_region(Some(&gtk::cairo::Region::create_rectangles(&rects)));
}

/// Draws a page on a sheet of its own, then lays that over what's there. Left to itself WebKit paints the wrong strip
/// when only part of a page needs drawing again (it counts from the bottom), and without a graphics card it wipes out
/// the piece underneath.
#[cfg(target_os = "linux")]
fn draw_whole(page: &impl gtk::prelude::IsA<gtk::Widget>) {
    use gtk::{cairo, glib::Propagation, prelude::WidgetExt};
    let inside = std::cell::Cell::new(false);
    page.connect_draw(move |page, cr| {
        if inside.get() {
            return Propagation::Proceed;
        }
        let size = page.allocation();
        let Ok(sheet) = cr.target().create_similar(cairo::Content::ColorAlpha, size.width(), size.height()) else { return Propagation::Proceed };
        let Ok(on_sheet) = cairo::Context::new(&sheet) else { return Propagation::Proceed };
        inside.set(true);
        page.draw(&on_sheet);
        inside.set(false);
        let _ = cr.set_source_surface(&sheet, 0.0, 0.0).and_then(|()| cr.paint());
        Propagation::Stop
    });
}

#[cfg(target_os = "linux")]
fn take_clicks(stage: &tauri::Window, rows: Vec<[i32; 4]>) {
    let s = stage.clone();
    let _ = stage.run_on_main_thread(move || {
        if let Ok(g) = s.gtk_window() {
            shape(&g, &rows);
        }
    });
}

#[cfg(not(target_os = "linux"))]
fn take_clicks(_: &tauri::Window, _: Vec<[i32; 4]>) {}

/// The pointer from the stage's corner, in real pixels. GDK knows it on Wayland too, while it's over us.
#[cfg(target_os = "linux")]
fn stage_pointer(app: &AppHandle) -> Option<(f64, f64)> {
    use gtk::{gdk::prelude::SeatExt, prelude::WidgetExt};
    let stage = app.get_window(STAGE)?;
    let scale = stage.scale_factor().ok()?;
    let g = stage.gtk_window().ok()?.window()?;
    let (_, x, y, _) = g.device_position_double(&g.display().default_seat()?.pointer()?);
    Some((x * scale, y * scale))
}

#[cfg(not(target_os = "linux"))]
fn stage_pointer(_: &AppHandle) -> Option<(f64, f64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nudges_only_as_far_as_it_must() {
        assert_eq!(nudge([(100, 400), (350, 900)].into_iter(), 0, 1920), 0);
        assert_eq!(nudge([(1500, 1840), (1752, 2552)].into_iter(), 0, 1920), -632);
        assert_eq!(nudge([(-50, 290)].into_iter(), 0, 1920), 50);
        assert_eq!(nudge([(0, 3000)].into_iter(), 0, 1920), 0, "too big: keep the left edge");
    }

    #[test]
    fn panels_click_home_and_follow() {
        let mut p = Places { shell: Some((500, 400)), ..Default::default() };
        p.panels.insert("queue".into(), Panel::default());
        let fit = Fit { scale: 1.5, panel: 1.5, body: body("") };
        let queue = |p: &Places| p.spots(fit).into_iter().find(|s| s.0 == "queue").unwrap().1;
        let home = queue(&p);
        assert_eq!(home, (500, 400 + 468));
        let tv = Fit { scale: 1.0, panel: 1.0, body: body("tv") };
        assert_eq!(p.spots(tv).last().unwrap().1, (500, 400 + 347), "under whatever the shell is wearing");
        // a window starts 10 of its own pixels before what you see of it
        let big = Fit { scale: 2.0, panel: 1.25, body: body("tv") };
        let seen = p.spots(big).last().map(|s| (s.1 .0 as f64 + 12.5, s.1 .1 as f64 + 12.5)).unwrap();
        assert!((seen.0 - 520.0).abs() < 1.0 && (seen.1 - (420.0 + 678.0 + 10.0)).abs() < 1.0, "the gap stays when they grow by different amounts: {seen:?}");
        p.put("queue", (home.0 + 20, home.1 - 20), fit);
        assert_eq!(queue(&p), home, "close enough clicks in");
        p.put(SHELL, (600, 300), fit);
        assert_eq!(queue(&p), (home.0 + 100, home.1 - 100), "and goes where the shell goes");
        p.put("queue", (10, 20), fit);
        p.put(SHELL, (0, 0), fit);
        assert_eq!(queue(&p), (10, 20), "pulled off, it stays put");
        p.panels.insert(OVERLAY.into(), Panel::default());
        p.put(OVERLAY, (7, 8), fit);
        assert!(p.spots(fit).contains(&(OVERLAY, (7, 8))), "the overlay goes where it's put");
    }
}
