//! Lists of songs you keep. They hold the paths of files, so a song that leaves the library for a while keeps its place.
//! A song from a Spotify list that isn't in the library is kept as "\0artist\0title" (no path holds a \0),
//! and found by its name whenever it turns up.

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
        let (here, names) = (self.here()?, self.names()?);
        let song = |path: String| match path.strip_prefix('\0').and_then(|w| w.split_once('\0')) {
            Some((artist, title)) => Song { track: find(&names, artist, title).and_then(|p| here.get(p).copied()), file: format!("{artist} – {title}") },
            None => Song { track: here.get(&path).copied(), file: Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned() },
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

    /// Every song that can be played now, by its name.
    fn names(&self) -> Res<Names> {
        let db = self.db();
        let mut q = db.prepare("SELECT title, artist, path FROM tracks WHERE missing = 0 ORDER BY path").map_err(oops)?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?))).map_err(oops)?;
        let mut all = Names::new();
        for r in rows {
            let (title, artist, path) = r.map_err(oops)?;
            let artist = key(&artist, false);
            // a file without tags is often called "Artist - Title"
            let title = key(&title, !artist.is_empty());
            all.entry(title).or_default().push((artist, path));
        }
        Ok(all)
    }

    /// The songs of a .csv from Exportify and the like. Returns them, and how many aren't here.
    fn spotify(&self, text: &str) -> Res<(Vec<String>, usize)> {
        let mut rows = csv(text).into_iter();
        let head: Vec<String> = rows.next().unwrap_or_default().iter().map(|h| h.trim().to_lowercase()).collect();
        let title = head.iter().position(|h| ["track name", "track", "title", "song", "song name", "name"].contains(&h.as_str()));
        let artist = head.iter().position(|h| h.starts_with("artist") && !h.contains("uri") && !h.contains("id"));
        let (Some(title), Some(artist)) = (title, artist) else {
            return Err("that .csv has no columns for songs and artists".into());
        };
        let names = self.names()?;
        let plain = |s: Option<&String>| s.map_or(String::new(), |s| s.trim().chars().filter(|c| !c.is_control()).collect());
        let mut away = 0;
        let songs = rows
            .map(|r| (plain(r.get(artist)), plain(r.get(title))))
            .filter(|(_, t)| !t.is_empty())
            .map(|(a, t)| match find(&names, &a, &t) {
                Some(path) => path.clone(),
                None => {
                    away += 1;
                    format!("\0{a}\0{t}")
                }
            })
            .collect();
        Ok((songs, away))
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
        let (songs, away) = if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
            self.spotify(&text)?
        } else {
            // Windows doesn't care about capitals in a path, so a playlist may have them another way
            let fold = |p: &str| if cfg!(windows) { p.to_lowercase() } else { p.to_string() };
            let here: HashMap<String, String> = self.here()?.into_keys().map(|p| (fold(&p), p)).collect();
            let dir = file.parent().unwrap_or(Path::new(""));
            let songs: Vec<String> = m3u(&text, dir).into_iter().map(|p| here.get(&fold(&p)).cloned().unwrap_or(p)).collect();
            let away = songs.iter().filter(|p| !here.contains_key(&fold(p))).count();
            (songs, away)
        };
        if songs.is_empty() {
            return Err("there are no songs in that playlist".into());
        }
        // Exportify names its files like_this
        let name = file.file_stem().unwrap_or_default().to_string_lossy().replace('_', " ");
        let id = self.keep_playlist(&name, &songs)?;
        let s = if songs.len() == 1 { "" } else { "s" };
        let away = if away > 0 { format!(", {away} not in your library") } else { String::new() };
        Ok((id, format!("{name}: {} song{s}{away}", songs.len())))
    }
}

/// Title, then (artist, path) of each song with it.
type Names = HashMap<String, Vec<(String, String)>>;

/// The library's copy of a song a shop knows by name. `artists` may be several, with commas between.
fn find<'a>(names: &'a Names, artists: &str, title: &str) -> Option<&'a String> {
    let (all, first, title) = (key(artists, false), key(artists.split([',', ';']).next().unwrap_or(""), false), key(title, true));
    if title.is_empty() {
        return None;
    }
    let by = |a: &str| !a.is_empty() && (all.contains(a) || (!first.is_empty() && a.starts_with(&first)));
    let tagged = names.get(&title).into_iter().flatten().find(|(a, _)| by(a));
    let untagged = || names.get(&format!("{first}{title}")).into_iter().flatten().find(|(a, _)| a.is_empty());
    tagged.or_else(untagged).map(|(_, p)| p)
}

/// A name without what shops and tags write differently: capitals, spaces, marks, "(feat. X)", and with `cut`, "- Remastered 2011".
fn key(name: &str, cut: bool) -> String {
    let name = if cut { name.split(" - ").next().unwrap_or(name) } else { name };
    let mut deep = 0;
    name.chars()
        .filter(|&c| {
            match c {
                '(' | '[' => deep += 1,
                ')' | ']' => deep -= 1,
                c => return deep <= 0 && c.is_alphanumeric(),
            }
            false
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// The rows of a .csv: commas between, and quotes around a cell that holds commas, quotes or lines.
fn csv(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell, mut quoted) = (vec![], vec![], String::new(), false);
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            ('"', _) => quoted = !quoted,
            (',', false) => row.push(std::mem::take(&mut cell)),
            ('\r', false) => {}
            ('\n', false) => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            (c, _) => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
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

        // a Spotify list from Exportify: these files have no tags, so they go by their names
        for f in ["Daft Punk - One More Time.mp3", "x/Little Simz - Gorilla.mp3"] {
            std::fs::create_dir_all(music.join("x")).unwrap();
            std::fs::write(music.join(f), b"not really music").unwrap();
        }
        lib.scan(&|_| ()).unwrap();
        let csv = "\u{feff}\"Track URI\",\"Track Name\",\"Album Name\",\"Artist Name(s)\"\r\n\
            spotify:track:1,\"One More Time - Radio Edit\",Discovery,\"Daft Punk\"\r\n\
            spotify:track:2,\"Song, with \"\"quotes\"\"\",B,\"Tyler, The Creator\"\r\n\
            spotify:track:3,Gorilla (feat. Nobody),C,Little Simz\r\n";
        std::fs::write(music.join("my_list.csv"), csv).unwrap();
        assert_eq!(lib.playlist_open(&music.join("my_list.csv")).unwrap().1, "my list: 3 songs, 1 not in your library");
        let spot = || lib.playlists().unwrap().into_iter().find(|p| p.name == "my list").unwrap().songs.into_iter().map(|s| (s.file, s.track.is_some())).collect::<Vec<_>>();
        assert_eq!(spot(), [song("Daft Punk - One More Time", true), song("Tyler, The Creator – Song, with \"quotes\"", false), song("Little Simz - Gorilla", true)]);
        // the missing one turns up later, tagged
        std::fs::write(music.join("x/tyler.mp3"), b"not really music").unwrap();
        lib.scan(&|_| ()).unwrap();
        lib.db().execute("UPDATE tracks SET title = 'Song, With \"Quotes\"', artist = 'Tyler, The Creator' WHERE path LIKE '%tyler.mp3'", []).unwrap();
        assert!(spot()[1].1, "found by name once it's here");
        assert_eq!(key("Hey Jude - Remastered 2015", true), key("hey jude", true));
        std::fs::write(music.join("no.csv"), "a,b\n1,2\n").unwrap();
        assert!(lib.playlist_open(&music.join("no.csv")).is_err());
        drop(lib);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
