//! How often each song has been played, and the two lists that fill themselves.

use crate::library::{oops, Library, Res};

/// How many songs a list that fills itself holds.
const MOST: i64 = 100;
/// This many seconds count as a play, however long the song is.
const PLENTY: f64 = 240.0;

/// Songs, and how often each was played.
pub type Plays = Vec<(i64, i64)>;

/// One listen to one song, from when it starts until it ends or you move on.
#[derive(Default)]
pub struct Listen {
    track: i64,
    secs: f64,
    /// Seconds that really came out of the speakers: a jump adds nothing.
    heard: f64,
    at: f64,
    jumps: u32,
}

impl Listen {
    pub fn new(track: i64, secs: f64, at: f64, jumps: u32) -> Self {
        Self { track, secs, heard: 0.0, at, jumps }
    }

    /// The song has got to `at`, after `jumps` jumps. Gives the song if it just came round again by itself.
    pub fn hear(&mut self, at: f64, jumps: u32) -> Option<i64> {
        let (by, jumped) = (at - self.at, jumps != self.jumps);
        (self.at, self.jumps) = (at, jumps);
        if jumped {
            return None;
        }
        // back without a jump: on repeat, the end runs on into the start
        if by < 0.0 {
            return self.over(true);
        }
        self.heard += by;
        None
    }

    /// This listen is over. Gives the song if it counts as played.
    pub fn over(&mut self, by_itself: bool) -> Option<i64> {
        let heard = std::mem::take(&mut self.heard);
        // a file that can't be played also "ends by itself", but nothing was heard of it
        let counts = (by_itself && heard > 0.0) || heard >= PLENTY || (self.secs > 0.0 && heard > self.secs / 2.0);
        counts.then_some(self.track)
    }
}

impl Library {
    /// Counted by the file's path, so it's still there after a rescan or a forgotten folder.
    pub fn played(&self, track: i64) -> Res<()> {
        let sql = "INSERT INTO plays (path, count, last) SELECT path, 1, unixepoch() FROM tracks WHERE id = ?1
                   ON CONFLICT (path) DO UPDATE SET count = count + 1, last = unixepoch()";
        self.db().execute(sql, [track]).map(|_| ()).map_err(oops)
    }

    /// The songs played most, and how often.
    pub fn most_played(&self) -> Res<Plays> {
        self.hundred("SELECT id, count FROM plays JOIN tracks USING (path) WHERE missing = 0 AND count > 0 ORDER BY count DESC, last DESC, id LIMIT ?1", |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
    }

    /// The newest songs in the library, newest first.
    pub fn recently_added(&self) -> Res<Vec<i64>> {
        self.hundred("SELECT id FROM tracks WHERE missing = 0 ORDER BY added DESC, id DESC LIMIT ?1", |r| r.get(0))
    }

    fn hundred<T>(&self, sql: &str, row: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>) -> Res<Vec<T>> {
        let db = self.db();
        let mut q = db.prepare(sql).map_err(oops)?;
        let rows = q.query_map([MOST], row).map_err(oops)?;
        rows.collect::<Result<_, _>>().map_err(oops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays from `from` to `to`, looked at every 60 ms the way follow() does.
    fn play(l: &mut Listen, from: f64, to: f64, jumps: u32) -> usize {
        (0..=((to - from) / 0.06) as usize).filter(|i| l.hear(from + *i as f64 * 0.06, jumps).is_some()).count()
    }

    #[test]
    fn what_counts_as_played() {
        let song = || Listen::new(7, 100.0, 0.0, 1);
        let mut l = song();
        play(&mut l, 0.0, 100.0, 1);
        assert_eq!(l.over(true), Some(7), "to the end");
        assert_eq!(l.over(true), None, "the same listen never counts twice");

        let mut l = song();
        play(&mut l, 0.0, 40.0, 1);
        assert_eq!(l.over(false), None, "skipped early");
        let mut l = song();
        play(&mut l, 0.0, 51.0, 1);
        assert_eq!(l.over(false), Some(7), "more than half");

        let mut l = song();
        play(&mut l, 0.0, 5.0, 1);
        play(&mut l, 90.0, 95.0, 2);
        assert_eq!(l.over(false), None, "jumping past the middle isn't hearing half of it");
        let mut l = song();
        play(&mut l, 99.7, 100.0, 2);
        assert_eq!(l.over(true), Some(7), "but it did end by itself");

        // heard nearly all of it, then back to the top: still the one listen
        let mut l = song();
        assert_eq!(play(&mut l, 0.0, 90.0, 1) + play(&mut l, 0.0, 99.0, 2), 0);
        assert_eq!((l.over(false), l.over(false)), (Some(7), None));

        // on repeat it comes round with no jump: once each time
        let mut l = song();
        assert_eq!((0..3).map(|_| play(&mut l, 0.0, 99.9, 1)).sum::<usize>(), 2);
        assert_eq!(l.over(true), Some(7));

        let mut l = Listen::new(7, 3600.0, 0.0, 1);
        play(&mut l, 0.0, 239.0, 1);
        assert_eq!(l.over(false), None);
        play(&mut l, 239.0, 480.0, 1);
        assert_eq!(l.over(false), Some(7), "four minutes of a long one");
        assert_eq!(Listen::new(7, 100.0, 0.0, 1).over(true), None, "a broken file");
        let mut l = Listen::new(7, 0.0, 0.0, 1);
        play(&mut l, 0.0, 5.0, 1);
        assert_eq!(l.over(false), None, "no length known, so no half of it");
    }

    #[test]
    fn lists_that_fill_themselves() {
        let dir = std::env::temp_dir().join(format!("homescar-plays-{}", std::process::id()));
        let music = dir.join("music");
        std::fs::create_dir_all(&music).unwrap();
        for i in 0..105 {
            std::fs::write(music.join(format!("{i:03}.mp3")), b"not really music").unwrap();
        }
        let lib = Library::open(&dir.join("test.db")).unwrap();
        let scan = || {
            lib.add_folder(&music).unwrap();
            lib.scan(&|_| ()).unwrap();
        };
        scan();
        let id = |name: &str| lib.tracks().unwrap().iter().find(|t| t.title == name).unwrap().id;
        assert!(lib.most_played().unwrap().is_empty());
        for name in ["001", "002", "002"] {
            lib.played(id(name)).unwrap();
        }
        lib.played(-5).unwrap();
        assert_eq!(lib.most_played().unwrap(), [(id("002"), 2), (id("001"), 1)]);

        lib.db().execute("UPDATE tracks SET added = added + 60 WHERE title = '003'", []).unwrap();
        lib.db().execute("UPDATE tracks SET added = added - 60 WHERE title > '099'", []).unwrap();
        let new = lib.recently_added().unwrap();
        assert_eq!((new.len(), new[0]), (100, id("003")));
        assert!(!new[..99].contains(&id("100")), "the oldest come last");

        // a drive that's away hides its songs, and the counts are there when it's back, even if the folder was forgotten
        std::fs::rename(&music, dir.join("away")).unwrap();
        lib.scan(&|_| ()).unwrap();
        assert!(lib.most_played().unwrap().is_empty() && lib.recently_added().unwrap().is_empty());
        std::fs::rename(dir.join("away"), &music).unwrap();
        lib.remove_folder(lib.folders().unwrap()[0].id).unwrap();
        scan();
        assert_eq!(lib.most_played().unwrap(), [(id("002"), 2), (id("001"), 1)]);
        drop(lib);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
