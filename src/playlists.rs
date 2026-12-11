//! Lists of songs you keep. They hold the paths of files, so a song that leaves the library for a while keeps its place.

use crate::library::{oops, Library, Res};
use rusqlite::params;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

#[derive(Serialize)]
pub struct Playlist {
    id: i64,
    name: String,
    songs: Vec<Song>,
}

#[derive(Serialize)]
struct Song {
    /// None: not in the library right now.
    track: Option<i64>,
    file: String,
}

impl Library {
    pub fn playlists(&self) -> Res<Vec<Playlist>> {
        let here = self.here()?;
        let song = |path: String| Song {
            track: here.get(&path).copied(),
            file: Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        };
        let db = self.db();
        let mut q = db.prepare("SELECT id, name, songs FROM playlists ORDER BY name COLLATE NOCASE").map_err(oops)?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?))).map_err(oops)?;
        rows.map(|r| {
            let (id, name, songs) = r.map_err(oops)?;
            Ok(Playlist { id, name, songs: paths(&songs)?.into_iter().map(song).collect() })
        })
        .collect()
    }

    /// The path and number of every song that can be played now.
    fn here(&self) -> Res<HashMap<String, i64>> {
        let db = self.db();
        let mut q = db.prepare("SELECT path, id FROM tracks WHERE missing = 0").map_err(oops)?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(oops)?;
        rows.collect::<Result<_, _>>().map_err(oops)
    }

    fn paths_of(&self, tracks: &[i64]) -> Vec<String> {
        tracks.iter().filter_map(|&t| self.path(t)?.into_os_string().into_string().ok()).collect()
    }

    pub fn playlist_new(&self, name: &str, tracks: &[i64]) -> Res<i64> {
        self.keep_playlist(name, &self.paths_of(tracks))
    }

    fn keep_playlist(&self, name: &str, songs: &[String]) -> Res<i64> {
        let name = clean(name)?;
        let db = self.db();
        let taken = |n: &str| db.query_row("SELECT 1 FROM playlists WHERE name = ?1 COLLATE NOCASE", [n], |_| Ok(())).is_ok();
        let name = std::iter::once(name.clone()).chain((2..).map(|i| format!("{name} {i}"))).find(|n| !taken(n)).unwrap_or(name);
        db.execute("INSERT INTO playlists (name, songs) VALUES (?1, ?2)", params![name, serde_json::to_string(songs).map_err(oops)?]).map_err(oops)?;
        Ok(db.last_insert_rowid())
    }

    pub fn playlist_add(&self, id: i64, tracks: &[i64]) -> Res<()> {
        let new = self.paths_of(tracks);
        self.reorder(id, |mut songs| {
            songs.extend(new);
            songs
        })
    }

    /// `order` is which of the old places to keep, and in what order.
    pub fn playlist_order(&self, id: i64, order: &[usize]) -> Res<()> {
        self.reorder(id, |songs| order.iter().filter_map(|&i| songs.get(i).cloned()).collect())
    }

    fn reorder(&self, id: i64, change: impl FnOnce(Vec<String>) -> Vec<String>) -> Res<()> {
        let db = self.db();
        let old: String = db.query_row("SELECT songs FROM playlists WHERE id = ?1", [id], |r| r.get(0)).map_err(oops)?;
        let new = serde_json::to_string(&change(paths(&old)?)).map_err(oops)?;
        db.execute("UPDATE playlists SET songs = ?2 WHERE id = ?1", params![id, new]).map(|_| ()).map_err(oops)
    }

    pub fn playlist_rename(&self, id: i64, name: &str) -> Res<()> {
        self.db().execute("UPDATE playlists SET name = ?2 WHERE id = ?1", params![id, clean(name)?]).map(|_| ()).map_err(oops)
    }

    pub fn playlist_delete(&self, id: i64) -> Res<()> {
        self.db().execute("DELETE FROM playlists WHERE id = ?1", [id]).map(|_| ()).map_err(oops)
    }

    /// Take in another player's .m3u. Returns the new playlist, and what to say about it.
    pub fn playlist_open(&self, file: &Path) -> Res<(i64, String)> {
        if file.metadata().map_err(oops)?.len() > 10_000_000 {
            return Err("that file is too big to be a playlist".into());
        }
        let data = std::fs::read(file).map_err(oops)?;
        // the old kind has no rule for letters like é: if it isn't UTF-8, it's most likely Latin-1
        let text = String::from_utf8(data).unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect());
        // Windows doesn't care about capitals in a path, so a playlist may have them another way
        let fold = |p: &str| if cfg!(windows) { p.to_lowercase() } else { p.to_string() };
        let here: HashMap<String, String> = self.here()?.into_keys().map(|p| (fold(&p), p)).collect();
        let dir = file.parent().unwrap_or(Path::new(""));
        let songs: Vec<String> = m3u(&text, dir).into_iter().map(|p| here.get(&fold(&p)).cloned().unwrap_or(p)).collect();
        if songs.is_empty() {
            return Err("there are no songs in that playlist".into());
        }
        let away = songs.iter().filter(|p| !here.contains_key(&fold(p))).count();
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let id = self.keep_playlist(&name, &songs)?;
        let s = if songs.len() == 1 { "" } else { "s" };
        let away = if away > 0 { format!(", {away} not in your library") } else { String::new() };
        Ok((id, format!("{name}: {} song{s}{away}", songs.len())))
    }
}

fn paths(json: &str) -> Res<Vec<String>> {
    serde_json::from_str(json).map_err(oops)
}

fn clean(name: &str) -> Res<String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    if name.is_empty() { Err("a playlist needs a name".into()) } else { Ok(name) }
}

/// The files an .m3u lists, as whole paths. Web streams are left out.
fn m3u(text: &str, dir: &Path) -> Vec<String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let file = match l.strip_prefix("file://") {
                // file:///C:/Music has a slash that isn't part of a Windows path
                Some(p) => unescape(if cfg!(windows) { p.trim_start_matches('/') } else { p }),
                None if l.contains("://") => return None,
                None => l.to_string(),
            };
            let file = if cfg!(windows) || file.contains('/') { file } else { file.replace('\\', "/") };
            let mut whole = PathBuf::new();
            for part in dir.join(file).components() {
                match part {
                    Component::ParentDir => {
                        whole.pop();
                    }
                    Component::CurDir => {}
                    part => whole.push(part),
                }
            }
            whole.into_os_string().into_string().ok()
        })
        .collect()
}

/// %20 and the like.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16));
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_its_songs() {
        let dir = std::env::temp_dir().join(format!("homescar-lists-{}", std::process::id()));
        let music = dir.join("music");
        std::fs::create_dir_all(music.join("sub")).unwrap();
        for f in ["one.mp3", "two.mp3", "sub/thrée é.mp3"] {
            std::fs::write(music.join(f), b"not really music").unwrap();
        }
        let lib = Library::open(&dir.join("test.db")).unwrap();
        lib.add_folder(&music).unwrap();
        lib.scan(&|_| ()).unwrap();
        let id = |name: &str| lib.tracks().unwrap().iter().find(|t| t.title == name).unwrap().id;
        let names = |l: &Library, i: usize| l.playlists().unwrap()[i].songs.iter().map(|s| (s.file.clone(), s.track.is_some())).collect::<Vec<_>>();
        let song = |n: &str, here| (n.to_string(), here);

        let list = lib.playlist_new(" A ", &[id("one"), id("two"), id("one")]).unwrap();
        lib.playlist_add(list, &[id("thrée é")]).unwrap();
        lib.playlist_order(list, &[3, 0, 1, 99]).unwrap();
        assert_eq!(names(&lib, 0), [song("thrée é", true), song("one", true), song("two", true)]);
        assert!(lib.playlist_new("\n ", &[]).is_err() && lib.playlist_rename(list, "").is_err());
        lib.playlist_new("a", &[]).unwrap();
        assert_eq!(lib.playlists().unwrap().iter().map(|p| p.name.clone()).collect::<Vec<_>>(), ["A", "a 2"]);

        // forget the folder, and add it again
        lib.remove_folder(lib.folders().unwrap()[0].id).unwrap();
        assert_eq!(names(&lib, 0)[1], song("one", false));
        lib.add_folder(&music).unwrap();
        lib.scan(&|_| ()).unwrap();
        assert_eq!(names(&lib, 0)[1], song("one", true));

        // another player's list: a byte order mark, comments, a stream, ways up and down, an address, and a song that's gone
        let whole = music.join("two.mp3").to_str().unwrap().replace('\\', "/");
        let m3u = format!("\u{feff}#EXTM3U\r\n#EXTINF:1,x\r\n../music/one.mp3\r\nhttp://radio/x\r\nsub/./thrée é.mp3\r\nfile:///{}\r\n\r\ngone.mp3", whole.trim_start_matches('/').replace('t', "%74"));
        std::fs::write(music.join("z.m3u8"), m3u).unwrap();
        let (_, said) = lib.playlist_open(&music.join("z.m3u8")).unwrap();
        assert_eq!(said, "z: 4 songs, 1 not in your library");
        assert_eq!(names(&lib, 2), [song("one", true), song("thrée é", true), song("two", true), song("gone", false)]);
        std::fs::write(music.join("old.m3u"), b"sub/thr\xe9e \xe9.mp3").unwrap();
        assert_eq!(lib.playlist_open(&music.join("old.m3u")).unwrap().1, "old: 1 song");
        std::fs::write(music.join("none.m3u"), b"#EXTM3U\n").unwrap();
        assert!(lib.playlist_open(&music.join("none.m3u")).is_err());
        drop(lib);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
