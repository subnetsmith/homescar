//! The pieces on your desktop: the shell, and the panels that dock to it.
//!
//! Each piece is its own window, cut to the shape of its picture so clicks beside it reach what is behind.
//! A docked panel has one home spot against the shell and moves with it. Opening a panel near the edge of the
//! screen nudges the shell over to make room, and closing it lets the shell go home again.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const SHELL: &str = "shell";
const SHELL_SIZE: (f64, f64) = (340.0, 310.0);
/// Name, title, size, and where its corner sits from the shell's when docked.
const PANELS: [(&str, &str, (f64, f64), (f64, f64)); 2] = [
    ("library", "Homescar library", (800.0, 520.0), (244.0, -104.0)),
    ("queue", "Homescar queue", (300.0, 400.0), (-34.0, 262.0)),
];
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

impl Places {
    /// Someone dragged this piece here. A panel close to its home spot clicks into it.
    fn put(&mut self, label: &str, to: Spot, scale: f64) {
        if label == SHELL {
            self.shell = Some(to);
        } else if let Some(home) = self.shell.and_then(|s| home_spot(label, s, scale)) {
            let near = ((to.0 - home.0) as f64).hypot((to.1 - home.1) as f64) < PULL * scale;
            if let Some(p) = self.panels.get_mut(label) {
                p.at = (!near).then_some(to);
            }
        }
    }

    /// Where every piece belongs right now.
    fn spots(&self, scale: f64) -> Vec<(&str, Spot)> {
        let Some(at) = self.shell else { return vec![] };
        let panels = self.panels.iter().filter_map(|(l, p)| Some((l.as_str(), p.at.or(home_spot(l, at, scale))?)));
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
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn home_spot(label: &str, shell: Spot, scale: f64) -> Option<Spot> {
    let p = PANELS.iter().find(|p| p.0 == label)?;
    Some((shell.0 + (p.3 .0 * scale).round() as i32, shell.1 + (p.3 .1 * scale).round() as i32))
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

    pub fn build(&self, app: &AppHandle, places: Places) -> tauri::Result<()> {
        *lock(&self.places) = places;
        let shell = window(app, SHELL, "Homescar", SHELL_SIZE).build()?;
        let scale = shell.scale_factor()?;
        let saved = lock(&self.places).shell.filter(|s| on_screen(app, *s, SHELL_SIZE, scale));
        let spot = match (saved, shell.primary_monitor()?) {
            (Some(s), _) => s,
            (None, Some(m)) => {
                let (p, s) = (m.position(), m.size());
                (p.x + s.width as i32 / 5, p.y + s.height as i32 / 4)
            }
            (None, None) => (200, 200),
        };
        lock(&self.places).shell = Some(spot);
        shell.set_position(PhysicalPosition::new(spot.0, spot.1))?;
        for (label, title, size, _) in PANELS {
            window(app, label, title, size).parent(&shell)?.skip_taskbar(true).build()?;
            let mut places = lock(&self.places);
            let panel = places.panels.entry(label.into()).or_default();
            // a panel left on a screen that's gone comes back to the shell
            panel.at = panel.at.filter(|s| on_screen(app, *s, size, scale));
        }
        Ok(())
    }

    /// A page calls this once it has drawn itself, so nothing is ever seen half-made.
    pub fn ready(&self, w: &WebviewWindow) {
        let open = w.label() == SHELL || lock(&self.places).panels.get(w.label()).is_some_and(|p| p.open);
        if open {
            if w.label() != SHELL {
                self.make_room(w.app_handle());
            }
            self.arrange(w.app_handle());
            let _ = w.show();
        }
    }

    pub fn open_panels(&self) -> Vec<String> {
        lock(&self.places).panels.iter().filter(|(_, p)| p.open).map(|(k, _)| k.clone()).collect()
    }

    pub fn toggle(&self, app: &AppHandle, label: &str) {
        let Some(w) = app.get_webview_window(label) else { return };
        let open = match lock(&self.places).panels.get_mut(label) {
            Some(p) => {
                p.open = !p.open;
                p.open
            }
            None => return,
        };
        if open {
            self.make_room(app);
            self.arrange(app);
            let _ = w.show();
            return;
        }
        let _ = w.hide();
        let still_docked = lock(&self.places).panels.values().any(|p| p.open && p.at.is_none());
        if still_docked {
            return;
        }
        let home = lock(&self.home).take();
        if home.is_some() {
            lock(&self.places).shell = home;
            self.arrange(app);
        }
    }

    /// Shift the shell so it and its docked panels all fit on its screen.
    fn make_room(&self, app: &AppHandle) {
        let Some(shell) = app.get_webview_window(SHELL) else { return };
        let (Ok(scale), Ok(Some(m))) = (shell.scale_factor(), shell.current_monitor()) else { return };
        let mut places = lock(&self.places);
        let Some(at) = places.shell else { return };
        let mut all = vec![(at, SHELL_SIZE)];
        for (label, _, size, _) in PANELS {
            if places.panels.get(label).is_some_and(|p| p.open && p.at.is_none()) {
                all.extend(home_spot(label, at, scale).map(|s| (s, size)));
            }
        }
        let area = m.work_area();
        let px = |v: f64| (v * scale) as i32;
        let (left, top) = (area.position.x, area.position.y);
        let dx = nudge(all.iter().map(|(s, z)| (s.0, s.0 + px(z.0))), left, left + area.size.width as i32);
        let dy = nudge(all.iter().map(|(s, z)| (s.1, s.1 + px(z.1))), top, top + area.size.height as i32);
        if (dx, dy) != (0, 0) {
            lock(&self.home).get_or_insert(at);
            places.shell = Some((at.0 + dx, at.1 + dy));
        }
    }

    /// Put every window where `places` says.
    fn arrange(&self, app: &AppHandle) {
        let places = lock(&self.places).clone();
        let scale = app.get_webview_window(SHELL).and_then(|w| w.scale_factor().ok()).unwrap_or(1.0);
        for (label, (x, y)) in places.spots(scale) {
            if let Some(w) = app.get_webview_window(label) {
                let _ = w.set_position(PhysicalPosition::new(x, y));
            }
        }
    }

    pub fn drag_start(&self, w: &WebviewWindow) {
        if let (Ok(c), Ok(p)) = (w.cursor_position(), w.outer_position()) {
            *lock(&self.drag) = Some(Drag { label: w.label().into(), grab: (c.x - p.x as f64, c.y - p.y as f64) });
        }
    }

    pub fn drag_move(&self, w: &WebviewWindow) {
        let (to, label) = match (&*lock(&self.drag), w.cursor_position()) {
            (Some(d), Ok(c)) => (((c.x - d.grab.0).round() as i32, (c.y - d.grab.1).round() as i32), d.label.clone()),
            _ => return,
        };
        {
            let mut places = lock(&self.places);
            if label == SHELL && places.shell != Some(to) {
                // you chose a new spot, so there's no going back to the old one
                *lock(&self.home) = None;
            }
            places.put(&label, to, w.scale_factor().unwrap_or(1.0));
        }
        self.arrange(w.app_handle());
    }

    pub fn drag_end(&self) {
        *lock(&self.drag) = None;
    }
}

/// The smallest shift that brings every span inside lo..hi (the left or top edge wins if they can't all fit).
fn nudge(spans: impl Iterator<Item = (i32, i32)>, lo: i32, hi: i32) -> i32 {
    let (a, b) = spans.fold((i32::MAX, i32::MIN), |(a, b), (x, y)| (a.min(x), b.max(y)));
    (hi - b).min(0).max(lo - a)
}

fn window<'a>(app: &'a AppHandle, label: &str, title: &str, size: (f64, f64)) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(format!("{label}.html").into()))
        .title(title)
        .inner_size(size.0, size.1)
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
pub fn cut(w: &WebviewWindow, rows: &[[i32; 4]]) -> Result<(), String> {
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
    let hwnd = w.hwnd().map_err(|e| e.to_string())?;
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
pub fn cut(w: &WebviewWindow, rows: &[[i32; 4]]) -> Result<(), String> {
    use gtk::prelude::WidgetExt;
    let s = w.scale_factor().unwrap_or(1.0);
    let px = |v: i32| (v as f64 / s).round() as i32;
    let rects: Vec<_> = rows.iter().map(|r| gtk::cairo::RectangleInt::new(px(r[0]), px(r[1]), px(r[2]), px(r[3]).max(1))).collect();
    let window = w.gtk_window().map_err(|e| e.to_string())?;
    window.input_shape_combine_region(Some(&gtk::cairo::Region::create_rectangles(&rects)));
    Ok(())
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
        let queue = |p: &Places| p.spots(1.5).into_iter().find(|s| s.0 == "queue").unwrap().1;
        let home = queue(&p);
        assert_eq!(home, (500 - 51, 400 + 393));
        p.put("queue", (home.0 + 20, home.1 - 20), 1.5);
        assert_eq!(queue(&p), home, "close enough clicks in");
        p.put(SHELL, (600, 300), 1.5);
        assert_eq!(queue(&p), (home.0 + 100, home.1 - 100), "and goes where the shell goes");
        p.put("queue", (10, 20), 1.5);
        p.put(SHELL, (0, 0), 1.5);
        assert_eq!(queue(&p), (10, 20), "pulled off, it stays put");
    }
}
