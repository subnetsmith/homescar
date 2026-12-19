//! The songs Homescar knows about: which folders, what their tags say, and their covers.
//! Your files are only ever read.

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::tag::{Accessor, ItemKey};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

pub type Res<T> = Result<T, String>;

pub struct Library(Mutex<Connection>);

#[derive(Clone, Serialize)]
pub struct Track {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub no: u32,
    pub disc: u32,
    pub year: u32,
    pub secs: f64,
    pub kind: String,
    /// Songs with the same number are one album. It's the first of their ids, so it survives a rescan.
    pub group: i64,
    #[serde(skip)]
    path: String,
}

#[derive(Serialize)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub songs: i64,
}

const COLUMNS: &str = "id, title, artist, album, album_artist, no, disc, year, secs, kind, path";

pub fn is_music(p: &Path) -> bool {
    is_one_of(p, &["flac", "mp3", "m4a", "aac", "ogg", "oga", "opus", "wav", "aif", "aiff"]) || is_video(p)
}

/// These play as sound; the television shows the picture.
fn is_video(p: &Path) -> bool {
    is_one_of(p, &["mp4", "m4v"])
}

fn is_one_of(p: &Path, kinds: &[&str]) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| kinds.contains(&e.to_lowercase().as_str()))
}

pub fn oops(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Library {
    pub fn open(file: &Path) -> Res<Self> {
        let db = Connection::open(file).map_err(oops)?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             -- still safe from a crash, and the scan doesn't wait on the disk after every song
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS folders (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);
             CREATE TABLE IF NOT EXISTS tracks (
                 id INTEGER PRIMARY KEY, folder INTEGER NOT NULL REFERENCES folders ON DELETE CASCADE,
                 path TEXT NOT NULL UNIQUE, mtime INTEGER NOT NULL, size INTEGER NOT NULL,
                 title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL, album_artist TEXT NOT NULL,
                 no INTEGER NOT NULL, disc INTEGER NOT NULL, year INTEGER NOT NULL, secs REAL NOT NULL,
                 kind TEXT NOT NULL, missing INTEGER NOT NULL DEFAULT 0, added INTEGER NOT NULL DEFAULT (unixepoch()),
                 track_gain REAL, track_peak REAL, album_gain REAL, album_peak REAL);
             CREATE TABLE IF NOT EXISTS playlists (id INTEGER PRIMARY KEY, name TEXT NOT NULL, songs TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS plays (path TEXT PRIMARY KEY, count INTEGER NOT NULL, last INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS saved (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )
        .map_err(oops)?;
        if db.prepare("SELECT track_gain FROM tracks LIMIT 0").is_err() {
            // a library from before levelling: every song's tags are read again at the next scan
            db.execute_batch(
                "BEGIN;
                 ALTER TABLE tracks ADD COLUMN track_gain REAL; ALTER TABLE tracks ADD COLUMN track_peak REAL;
                 ALTER TABLE tracks ADD COLUMN album_gain REAL; ALTER TABLE tracks ADD COLUMN album_peak REAL;
                 UPDATE tracks SET mtime = -1;
                 COMMIT;",
            )
            .map_err(oops)?;
        }
        Ok(Self(Mutex::new(db)))
    }

    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn saved(&self, key: &str) -> Option<String> {
        self.db().query_row("SELECT value FROM saved WHERE key = ?1", [key], |r| r.get(0)).ok()
    }

    pub fn save(&self, key: &str, value: &str) -> Res<()> {
        let sql = "INSERT INTO saved VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
        self.db().execute(sql, [key, value]).map(|_| ()).map_err(oops)
    }

    pub fn tracks(&self) -> Res<Vec<Track>> {
        let db = self.db();
        let mut q = db.prepare(&format!("SELECT {COLUMNS} FROM tracks WHERE missing = 0 ORDER BY path")).map_err(oops)?;
        let rows = q.query_map([], row).map_err(oops)?;
        let mut all = rows.collect::<Result<Vec<_>, _>>().map_err(oops)?;
        group(&mut all);
        Ok(all)
    }

    pub fn track(&self, id: i64) -> Option<Track> {
        self.db().query_row(&format!("SELECT {COLUMNS} FROM tracks WHERE id = ?1"), [id], row).ok()
    }

    /// Are these all songs of one album? Songs without an album aren't.
    pub fn one_album(&self, ids: impl IntoIterator<Item = i64>) -> bool {
        let mut albums = ids.into_iter().map(|id| self.track(id).map(|t| album_of(&t)));
        let Some(Some(first)) = albums.next() else { return false };
        !first.0.is_empty() && albums.all(|a| a.as_ref() == Some(&first))
    }

    /// How much to scale a song by to level it: by its album's gain if `album` and it has one, else by its own.
    pub fn level(&self, id: i64, album: bool) -> f32 {
        let sql = "SELECT track_gain, track_peak, album_gain, album_peak FROM tracks WHERE id = ?1";
        let got = self.db().query_row(sql, [id], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]));
        let Ok([tg, tp, ag, ap]) = got else { return 1.0 };
        let (song, whole) = ((tg, tp), (ag, ap));
        let (first, then) = if album { (whole, song) } else { (song, whole) };
        match (first.0, then.0) {
            (Some(db), _) => level(db, first.1),
            (None, Some(db)) => level(db, then.1),
            _ => 1.0,
        }
    }

    pub fn path(&self, id: i64) -> Option<PathBuf> {
        self.db().query_row("SELECT path FROM tracks WHERE id = ?1", [id], |r| r.get::<_, String>(0)).ok().map(PathBuf::from)
    }

    /// The file of a video in the library, and of nothing else.
    pub fn film(&self, id: i64) -> Option<PathBuf> {
        self.path(id).filter(|p| is_video(p))
    }

    pub fn folders(&self) -> Res<Vec<Folder>> {
        let db = self.db();
        let mut q = db
            .prepare("SELECT id, path, (SELECT count(*) FROM tracks WHERE folder = folders.id AND missing = 0) FROM folders ORDER BY path")
            .map_err(oops)?;
        let rows = q.query_map([], |r| Ok(Folder { id: r.get(0)?, path: r.get(1)?, songs: r.get(2)? })).map_err(oops)?;
        rows.collect::<Result<_, _>>().map_err(oops)
    }

    pub fn add_folder(&self, path: &Path) -> Res<()> {
        let path = path.to_str().ok_or("that folder's name has characters Homescar can't store")?;
        self.db().execute("INSERT OR IGNORE INTO folders (path) VALUES (?1)", [path]).map(|_| ()).map_err(oops)
    }

    /// Forget a folder and its songs. The files stay where they are.
    pub fn remove_folder(&self, id: i64) -> Res<()> {
        self.db().execute("DELETE FROM folders WHERE id = ?1", [id]).map(|_| ()).map_err(oops)
    }

    /// Look through every folder for new, changed and vanished songs. `progress` gets the running count.
    pub fn scan(&self, progress: &dyn Fn(usize)) -> Res<()> {
        let mut seen = 0;
        for f in self.folders()? {
            self.scan_folder(&f, &mut seen, progress)?;
        }
        Ok(())
    }

    fn scan_folder(&self, folder: &Folder, seen: &mut usize, progress: &dyn Fn(usize)) -> Res<()> {
        // path -> (id, mtime, size); whatever is still in here at the end wasn't on the disk
        let mut known: HashMap<String, (i64, i64, i64)> = {
            let db = self.db();
            let mut q = db.prepare("SELECT path, id, mtime, size FROM tracks WHERE folder = ?1").map_err(oops)?;
            let rows = q.query_map([folder.id], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))).map_err(oops)?;
            rows.collect::<Result<_, _>>().map_err(oops)?
        };
        let mut whole = true;
        for entry in walkdir::WalkDir::new(&folder.path) {
            let Ok(entry) = entry else {
                whole = false;
                continue;
            };
            if !entry.file_type().is_file() || !is_music(entry.path()) {
                continue;
            }
            let (Some(path), Ok(meta)) = (entry.path().to_str(), entry.metadata()) else { continue };
            let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
            let size = meta.len() as i64;
            *seen += 1;
            if seen.is_multiple_of(25) {
                progress(*seen);
            }
            match known.remove(path) {
                Some((id, m, s)) if (m, s) == (mtime, size) => {
                    self.db().execute("UPDATE tracks SET missing = 0 WHERE id = ?1 AND missing = 1", [id]).map_err(oops)?;
                }
                // a video may be silent, or have a kind of sound that can't be played
                _ if is_video(entry.path()) && crate::engine::Song::open(entry.path(), 0.0).is_err() => {}
                _ => {
                    let (t, g) = read_tags(entry.path());
                    self.db()
                        .execute(
                            "INSERT INTO tracks (folder, path, mtime, size, title, artist, album, album_artist, no, disc, year, secs, kind,
                                 track_gain, track_peak, album_gain, album_peak)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                             ON CONFLICT (path) DO UPDATE SET folder = ?1, mtime = ?3, size = ?4, title = ?5, artist = ?6, album = ?7,
                                 album_artist = ?8, no = ?9, disc = ?10, year = ?11, secs = ?12, kind = ?13, missing = 0,
                                 track_gain = ?14, track_peak = ?15, album_gain = ?16, album_peak = ?17",
                            params![
                                folder.id, path, mtime, size, t.title, t.artist, t.album, t.album_artist, t.no, t.disc, t.year, t.secs, t.kind,
                                g[0], g[1], g[2], g[3]
                            ],
                        )
                        .map_err(oops)?;
                }
            }
        }
        // An unplugged drive isn't a deletion: its songs are only hidden, and come back when it does.
        // If just part of the folder couldn't be read, leave everything as it was.
        if whole || !Path::new(&folder.path).exists() {
            for (id, _, _) in known.into_values() {
                self.db().execute("UPDATE tracks SET missing = 1 WHERE id = ?1", [id]).map_err(oops)?;
            }
        }
        progress(*seen);
        Ok(())
    }

    /// The picture inside the song, or failing that one lying next to it in the folder.
    pub fn cover(&self, id: i64) -> Option<(&'static str, Vec<u8>)> {
        let path = self.path(id)?;
        let inside = lofty::read_from_path(&path).ok().and_then(|f| {
            let pictures: Vec<_> = f.tags().iter().flat_map(|t| t.pictures()).collect();
            let front = pictures.iter().find(|p| p.pic_type() == PictureType::CoverFront).or(pictures.first())?;
            Some(front.data().to_vec())
        });
        let data = inside.or_else(|| {
            let mut near: Vec<PathBuf> = std::fs::read_dir(path.parent()?).ok()?.flatten().map(|e| e.path()).collect();
            near.sort();
            near.into_iter()
                .find(|p| {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
                    let (stem, ext) = name.rsplit_once('.').unwrap_or(("", ""));
                    ["cover", "folder", "front", "album"].contains(&stem) && ["jpg", "jpeg", "png", "webp"].contains(&ext)
                })
                .filter(|p| p.metadata().is_ok_and(|m| m.len() < 30_000_000))
                .and_then(|p| std::fs::read(p).ok())
        })?;
        Some((picture_kind(&data)?, data))
    }
}

/// Work out which songs make one album, who it's by, and put everything in shelf order.
///
/// An album is one name in one folder, so a guest on one song doesn't split it in two, and two
/// different "Greatest Hits" don't run together. Folders called CD1, Disc 2 and so on count as one.
fn group(all: &mut [Track]) {
    let mut albums: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, t) in all.iter().enumerate() {
        albums.entry(album_of(t)).or_default().push(i);
    }
    for songs in albums.into_values() {
        let first = songs.iter().map(|&i| all[i].id).min().unwrap_or(0);
        let named = songs.iter().map(|&i| &all[i].album_artist).find(|a| !a.is_empty()).cloned();
        let artist = match named {
            _ if all[songs[0]].album.is_empty() => String::new(),
            Some(a) => a,
            None => shared_artists(songs.iter().map(|&i| all[i].artist.as_str())),
        };
        for i in songs {
            all[i].group = first;
            all[i].album_artist = if artist.is_empty() { all[i].artist.clone() } else { artist.clone() };
        }
    }
    all.sort_by_cached_key(|t| {
        (t.album.is_empty(), t.album_artist.to_lowercase(), t.year, t.album.to_lowercase(), t.group, t.disc, t.no, t.path.clone())
    });
}

/// What makes an album one album: its name, and the folder it's in.
fn album_of(t: &Track) -> (String, String) {
    let dir = if t.album.is_empty() { String::new() } else { album_folder(Path::new(&t.path)) };
    (t.album.to_lowercase(), dir)
}

/// The album after (or before) the one `on` is in, going round at the ends: its number from 1, and its songs.
/// `all` is in shelf order, so this is the order the library shows.
pub fn channel(all: &[Track], on: Option<i64>, by: i64) -> Option<(usize, Vec<i64>)> {
    let mut seen = HashSet::new();
    let albums: Vec<i64> = all.iter().map(|t| t.group).filter(|g| seen.insert(*g)).collect();
    let here = all.iter().find(|t| Some(t.id) == on).and_then(|t| albums.iter().position(|g| *g == t.group));
    // from nowhere, forwards is the first and back is the last
    let from = here.map_or(if by > 0 { -1 } else { 0 }, |i| i as i64);
    let to = (from + by.signum()).checked_rem_euclid(albums.len() as i64)? as usize;
    Some((to + 1, all.iter().filter(|t| t.group == albums[to]).map(|t| t.id).collect()))
}

fn album_folder(song: &Path) -> String {
    let dir = song.parent().unwrap_or(song);
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    let disc = ["cd", "disc", "disk"].iter().any(|d| {
        name.strip_prefix(d).map(|n| n.trim_matches([' ', '-', '_', '.'])).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    });
    let dir = if disc { dir.parent().unwrap_or(dir) } else { dir };
    dir.to_string_lossy().into_owned()
}

/// "A; B" and "A; B; C" share "A; B". Nothing in common is "Various artists".
fn shared_artists<'a>(mut artists: impl Iterator<Item = &'a str>) -> String {
    let mut common: Vec<&str> = artists.next().unwrap_or("").split("; ").collect();
    for a in artists {
        let same = common.iter().zip(a.split("; ")).take_while(|(x, y)| x.eq_ignore_ascii_case(y)).count();
        common.truncate(same);
    }
    if common.is_empty() { "Various artists".into() } else { common.join("; ") }
}

/// By the bytes, not by what the file claims.
fn picture_kind(d: &[u8]) -> Option<&'static str> {
    match d {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [b'B', b'M', ..] => Some("image/bmp"),
        _ => None,
    }
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Track> {
    Ok(Track {
        id: r.get(0)?,
        title: r.get(1)?,
        artist: r.get(2)?,
        album: r.get(3)?,
        album_artist: r.get(4)?,
        no: r.get(5)?,
        disc: r.get(6)?,
        year: r.get(7)?,
        secs: r.get(8)?,
        kind: r.get(9)?,
        group: 0,
        path: r.get(10)?,
    })
}

/// Tags are whatever someone once typed: trimmed, length-capped, and never trusted to be there.
/// A song's tags, and its ReplayGain: song gain and peak, album gain and peak.
fn read_tags(path: &Path) -> (Track, [Option<f64>; 4]) {
    let clean = |s: Option<&str>| s.map(|s| s.trim().chars().filter(|c| !c.is_control()).take(400).collect::<String>()).filter(|s| !s.is_empty());
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("?").to_string();
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_uppercase();
    let mut t = Track {
        id: 0, title: name, artist: String::new(), album: String::new(), album_artist: String::new(),
        no: 0, disc: 0, year: 0, secs: 0.0, kind: ext.clone(), group: 0, path: String::new(),
    };
    let mut gain = [None; 4];
    let Ok(file) = lofty::read_from_path(path) else { return (t, gain) };
    let p = file.properties();
    t.secs = p.duration().as_secs_f64();
    let rate = p.sample_rate().map_or(String::new(), |r| format!(" {}", r as f64 / 1000.0));
    t.kind = match (p.bit_depth(), p.audio_bitrate()) {
        (Some(b), _) => format!("{ext}{rate}/{b}"),
        (None, Some(b)) => format!("{ext} {b}k"),
        _ => ext,
    };
    if let Some(tag) = file.primary_tag().or(file.first_tag()) {
        if let Some(v) = clean(tag.title().as_deref()) {
            t.title = v;
        }
        t.artist = clean(tag.artist().as_deref()).unwrap_or_default();
        t.album = clean(tag.album().as_deref()).unwrap_or_default();
        t.album_artist = clean(tag.get_string(ItemKey::AlbumArtist)).unwrap_or_default();
        t.no = tag.track().unwrap_or(0);
        t.disc = tag.disk().unwrap_or(0);
        t.year = tag.date().map_or(0, |d| d.year as u32);
        // "-6.5 dB", "0.98"; Opus's R128 is 256ths of a dB to -23 LUFS, 5 dB below ReplayGain's -18
        let num = |k: ItemKey| tag.get_string(k).and_then(|s| s.trim().trim_end_matches("dB").trim().parse::<f64>().ok()).filter(|v| v.is_finite());
        let r128 = |k: ItemKey| num(k).map(|v| v / 256.0 + 5.0);
        gain = [
            r128(ItemKey::R128TrackGain).or(num(ItemKey::ReplayGainTrackGain)),
            num(ItemKey::ReplayGainTrackPeak),
            r128(ItemKey::R128AlbumGain).or(num(ItemKey::ReplayGainAlbumGain)),
            num(ItemKey::ReplayGainAlbumPeak),
        ];
    }
    (t, gain)
}

/// A gain in dB as a multiplier, never so much it clips: no louder than its peak allows, or than +6 dB without one.
pub fn level(db: f64, peak: Option<f64>) -> f32 {
    let most = peak.filter(|p| *p > 0.0).map_or(10f64.powf(6.0 / 20.0), |p| 1.0 / p);
    10f64.powf(db.clamp(-60.0, 24.0) / 20.0).min(most) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guests_do_not_split_an_album() {
        let song = |id, path: &str, artist: &str, album: &str| Track {
            id, title: String::new(), artist: artist.into(), album: album.into(), album_artist: String::new(),
            no: 0, disc: 0, year: 0, secs: 0.0, kind: String::new(), group: 0, path: path.into(),
        };
        let mut all = vec![
            song(1, "m/food/CD1/1", "Doom", "Food"),
            song(2, "m/food/CD 2/2", "Doom; Guest", "Food"),
            song(3, "m/other/1", "Someone", "food"),
            song(4, "m/mix/1", "X", "Mix"),
            song(5, "m/mix/2", "Y", "Mix"),
            song(6, "m/loose", "Z", ""),
        ];
        group(&mut all);
        let seen: Vec<_> = all.iter().map(|t| (t.album_artist.as_str(), t.path.as_str())).collect();
        assert_eq!(
            seen,
            [("Doom", "m/food/CD 2/2"), ("Doom", "m/food/CD1/1"), ("Someone", "m/other/1"), ("Various artists", "m/mix/1"), ("Various artists", "m/mix/2"), ("Z", "m/loose")]
        );
        assert_eq!(all.iter().map(|t| t.group).collect::<Vec<_>>(), [1, 1, 3, 4, 4, 6]);

        // the television's channels are those albums
        assert_eq!(channel(&all, Some(1), 1), Some((2, vec![3])));
        assert_eq!(channel(&all, Some(5), -1), Some((2, vec![3])));
        assert_eq!(channel(&all, Some(3), 1), Some((3, vec![4, 5])), "from the album's first song");
        assert_eq!(channel(&all, Some(6), 1), Some((1, vec![2, 1])), "round at the end");
        assert_eq!(channel(&all, Some(2), -1), Some((4, vec![6])), "and at the start");
        assert_eq!(channel(&all, None, 1), Some((1, vec![2, 1])));
        assert_eq!(channel(&all, None, -1), Some((4, vec![6])));
        assert_eq!(channel(&[], Some(1), 1), None);
    }

    /// New songs appear, an unplugged folder hides its songs, and they come back with the same numbers.
    #[test]
    fn folders_that_come_and_go() {
        let dir = std::env::temp_dir().join(format!("homescar-lib-{}", std::process::id()));
        let (music, away) = (dir.join("music"), dir.join("away"));
        std::fs::create_dir_all(music.join("sub")).unwrap();
        for f in ["one.mp3", "sub/two.flac", "notes.txt"] {
            std::fs::write(music.join(f), b"not really music").unwrap();
        }
        let lib = Library::open(&dir.join("test.db")).unwrap();
        lib.add_folder(&music).unwrap();
        lib.add_folder(&music).unwrap();
        let ids = |l: &Library| l.tracks().unwrap().iter().map(|t| (t.id, t.title.clone())).collect::<Vec<_>>();
        lib.scan(&|_| ()).unwrap();
        let first = ids(&lib);
        assert_eq!(first.len(), 2, "{first:?}");

        std::fs::rename(&music, &away).unwrap();
        lib.scan(&|_| ()).unwrap();
        assert!(ids(&lib).is_empty());
        std::fs::rename(&away, &music).unwrap();
        lib.scan(&|_| ()).unwrap();
        assert_eq!(ids(&lib), first);

        std::fs::remove_file(music.join("one.mp3")).unwrap();
        lib.scan(&|_| ()).unwrap();
        assert_eq!(ids(&lib).len(), 1);

        lib.remove_folder(lib.folders().unwrap()[0].id).unwrap();
        assert!(ids(&lib).is_empty() && music.join("sub/two.flac").exists());
        drop(lib);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn levelling_never_clips() {
        let near = |got: f32, want: f64| (got as f64 - want).abs() < 1e-4;
        assert!(near(level(-6.0, None), 0.501187));
        assert!(near(level(-6.0, Some(1.2)), 0.501187), "quieter is never capped up");
        assert!(near(level(12.0, None), 1.995262), "+6 dB at most without a peak");
        assert!(near(level(12.0, Some(0.25)), 3.981072), "a low peak leaves room");
        assert!(near(level(12.0, Some(0.5)), 2.0), "no louder than 1/peak");
        assert!(near(level(0.0, Some(1.25)), 0.8), "already over full scale");
        assert!(near(level(1e9, Some(0.0)), 1.995262), "nonsense in a tag");
    }

    #[test]
    fn levelling_tags_are_read_and_old_libraries_read_them_again() {
        use lofty::config::WriteOptions;
        use lofty::tag::{Tag, TagExt, TagType};
        let dir = std::env::temp_dir().join(format!("homescar-gain-{}", std::process::id()));
        let music = dir.join("music");
        std::fs::create_dir_all(&music).unwrap();

        // Opus keeps R128: 256ths of a dB against -23 LUFS, so 5 dB more against ReplayGain's -18
        let opus = music.join("r128.opus");
        std::fs::copy("tests/tone.opus", &opus).unwrap();
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.insert_text(ItemKey::R128TrackGain, "-2560".into());
        tag.insert_text(ItemKey::R128AlbumGain, "256".into());
        tag.save_to_path(&opus, WriteOptions::default()).unwrap();
        assert_eq!(read_tags(&opus).1, [Some(-5.0), None, Some(6.0), None]);

        let wav = music.join("rg.wav");
        std::fs::rename(crate::engine::tests::wav("gain", 44100, (0..4410).map(|_| 0.0)), &wav).unwrap();
        let mut tag = Tag::new(TagType::Id3v2);
        tag.insert_text(ItemKey::ReplayGainTrackGain, "-7.25 dB".into());
        tag.insert_text(ItemKey::ReplayGainTrackPeak, "0.5".into());
        tag.insert_text(ItemKey::ReplayGainAlbumGain, "+3.5 dB".into());
        tag.insert_text(ItemKey::ReplayGainAlbumPeak, "loud".into());
        tag.save_to_path(&wav, WriteOptions::default()).unwrap();
        assert_eq!(read_tags(&wav).1, [Some(-7.25), Some(0.5), Some(3.5), None]);

        // a library from before levelling, with a song already in it
        let file = dir.join("old.db");
        let old = Connection::open(&file).unwrap();
        old.execute_batch(&format!(
            "CREATE TABLE folders (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);
             CREATE TABLE tracks (
                 id INTEGER PRIMARY KEY, folder INTEGER NOT NULL REFERENCES folders ON DELETE CASCADE,
                 path TEXT NOT NULL UNIQUE, mtime INTEGER NOT NULL, size INTEGER NOT NULL,
                 title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL, album_artist TEXT NOT NULL,
                 no INTEGER NOT NULL, disc INTEGER NOT NULL, year INTEGER NOT NULL, secs REAL NOT NULL,
                 kind TEXT NOT NULL, missing INTEGER NOT NULL DEFAULT 0, added INTEGER NOT NULL DEFAULT (unixepoch()));
             INSERT INTO folders VALUES (1, '{}');
             INSERT INTO tracks (id, folder, path, mtime, size, title, artist, album, album_artist, no, disc, year, secs, kind, added)
                 VALUES (7, 1, '{}', {}, {}, 'Mine', '', '', '', 0, 0, 0, 0.1, 'WAV', 1000);",
            music.display(),
            wav.display(),
            wav.metadata().unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs(),
            wav.metadata().unwrap().len()
        ))
        .unwrap();
        drop(old);
        let lib = Library::open(&file).unwrap();
        assert_eq!(lib.level(7, false), 1.0, "not read yet");
        lib.scan(&|_| ()).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(lib.level(7, false), 10f32.powf(-7.25 / 20.0)));
        assert!(near(lib.level(7, true), 10f32.powf(3.5 / 20.0)), "album gain, +6 dB cap as its peak is nonsense");
        let added: i64 = lib.db().query_row("SELECT added FROM tracks WHERE id = 7", [], |r| r.get(0)).unwrap();
        assert_eq!(added, 1000, "the same song, not a new one");
        let opus_id: i64 = lib.db().query_row("SELECT id FROM tracks WHERE path LIKE '%r128.opus'", [], |r| r.get(0)).unwrap();
        assert!(near(lib.level(opus_id, false), 10f32.powf(-5.0 / 20.0)));
        assert!(near(lib.level(opus_id, true), 10f32.powf(6.0 / 20.0)));
        drop(lib);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
