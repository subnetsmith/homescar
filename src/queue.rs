//! What plays, in what order. No sound and no files in here.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Its place in history: the same song queued twice is two entries. Never reused, never 0.
    pub uid: u64,
    pub track: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Queue {
    pub entries: Vec<Entry>,
    /// The current entry's uid, 0 for none.
    pub current: u64,
    pub shuffle: bool,
    pub repeat: Repeat,
    last_uid: u64,
    /// What the last clear() took away, and what was current then.
    #[serde(skip)]
    cleared: (Vec<Entry>, u64),
}

impl Queue {
    fn at(&self, uid: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.uid == uid)
    }

    pub fn track(&self, uid: u64) -> Option<i64> {
        self.at(uid).map(|i| self.entries[i].track)
    }

    /// Past the middle song, by count: where a tape would be on its other side.
    pub fn past_half(&self) -> bool {
        self.at(self.current).is_some_and(|i| i * 2 >= self.entries.len())
    }

    fn make(&mut self, tracks: &[i64]) -> Vec<Entry> {
        tracks
            .iter()
            .map(|&track| {
                self.last_uid += 1;
                Entry { uid: self.last_uid, track }
            })
            .collect()
    }

    /// Throw the old queue away and start on `tracks[start]`.
    pub fn replace(&mut self, tracks: &[i64], start: usize) {
        self.entries = self.make(tracks);
        self.cleared = Default::default();
        self.current = self.entries.get(start).or(self.entries.first()).map_or(0, |e| e.uid);
        if self.shuffle {
            self.set_shuffle(true);
        }
    }

    pub fn append(&mut self, tracks: &[i64]) {
        let new = self.make(tracks);
        self.entries.extend(new);
    }

    pub fn play_next(&mut self, tracks: &[i64]) {
        let new = self.make(tracks);
        let i = self.at(self.current).map_or(0, |i| i + 1);
        self.entries.splice(i..i, new);
    }

    /// Returns what should play instead, if the current one was taken out (Some(0): nothing is left to play).
    pub fn remove(&mut self, uid: u64) -> Option<u64> {
        let i = self.at(uid)?;
        self.entries.remove(i);
        if uid != self.current {
            return None;
        }
        self.current = self.entries.get(i).map_or(0, |e| e.uid);
        Some(self.current)
    }

    pub fn shift(&mut self, uid: u64, to: usize) {
        if let Some(i) = self.at(uid) {
            let e = self.entries.remove(i);
            self.entries.insert(to.min(self.entries.len()), e);
        }
    }

    /// Empty it, apart from the current song if that is to stay.
    pub fn clear(&mut self, keep_current: bool) {
        let kept = self.entries.iter().copied().filter(|e| keep_current && e.uid == self.current).collect();
        self.cleared = (std::mem::replace(&mut self.entries, kept), self.current);
        self.current = self.entries.first().map_or(0, |e| e.uid);
    }

    /// Put back what clear() took, with anything added since at the end.
    pub fn unclear(&mut self) {
        let (mut all, was) = std::mem::take(&mut self.cleared);
        let new: Vec<_> = self.entries.iter().filter(|e| !all.contains(e)).copied().collect();
        all.extend(new);
        self.entries = all;
        if self.current == 0 {
            self.current = was;
        }
    }

    /// Off puts everything back in the order it was added. On mixes it, with the current song first.
    pub fn set_shuffle(&mut self, on: bool) {
        self.shuffle = on;
        self.entries.sort_by_key(|e| e.uid);
        if on {
            for i in (1..self.entries.len()).rev() {
                self.entries.swap(i, below(i + 1));
            }
            if let Some(i) = self.at(self.current) {
                self.entries.swap(0, i);
            }
        }
    }

    /// What follows `uid` when it ends by itself.
    pub fn after(&self, uid: u64) -> Option<u64> {
        if self.repeat == Repeat::One && self.at(uid).is_some() {
            return Some(uid);
        }
        self.skip(uid, 1)
    }

    /// One step forwards or back from `uid`, for the buttons: repeat-one doesn't hold you there.
    pub fn skip(&self, uid: u64, by: i64) -> Option<u64> {
        let n = self.entries.len() as i64;
        let i = self.at(uid)? as i64 + by;
        match (0..n).contains(&i) {
            true => Some(self.entries[i as usize].uid),
            false if self.repeat == Repeat::All => Some(self.entries[i.rem_euclid(n) as usize].uid),
            false => None,
        }
    }
}

/// A fair random number below `n`.
fn below(n: usize) -> usize {
    // shortcut: modulo bias of n / 2^64, which no queue is long enough to show
    (getrandom::u64().unwrap_or(0) % n as u64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(q: &Queue) -> Vec<i64> {
        q.entries.iter().map(|e| e.track).collect()
    }

    #[test]
    fn plays_through_and_stops() {
        let mut q = Queue::default();
        q.replace(&[10, 20, 30], 1);
        assert_eq!(q.track(q.current), Some(20));
        let last = q.after(q.current).unwrap();
        assert_eq!(q.track(last), Some(30));
        assert_eq!(q.after(last), None);
        q.repeat = Repeat::All;
        assert_eq!(q.track(q.after(last).unwrap()), Some(10));
        q.repeat = Repeat::One;
        assert_eq!(q.after(last), Some(last));
        assert_ne!(q.skip(last, -1), Some(last));
    }

    #[test]
    fn shuffle_keeps_everything_and_goes_back() {
        let all: Vec<i64> = (0..200).collect();
        let mut q = Queue { shuffle: true, ..Default::default() };
        q.replace(&all, 50);
        assert_eq!(q.entries[0].track, 50, "the song you clicked plays first");
        assert_ne!(tracks(&q), all);
        let mut sorted = tracks(&q);
        sorted.sort();
        assert_eq!(sorted, all);
        q.set_shuffle(false);
        assert_eq!(tracks(&q), all);
        assert_eq!(q.track(q.current), Some(50));
    }

    #[test]
    fn edits() {
        let mut q = Queue::default();
        q.replace(&[1, 2, 3], 0);
        q.play_next(&[9]);
        q.append(&[4]);
        assert_eq!(tracks(&q), [1, 9, 2, 3, 4]);
        q.shift(q.entries[4].uid, 1);
        assert_eq!(tracks(&q), [1, 4, 9, 2, 3]);
        assert_eq!(q.remove(q.entries[1].uid), None);
        let after = q.remove(q.current).unwrap();
        assert_eq!(q.track(after), Some(9));
        q.replace(&[7], 0);
        assert_eq!(q.remove(q.current), Some(0));
        assert_eq!(q.skip(0, 1), None);
    }

    #[test]
    fn a_tape_turns_over_halfway() {
        let sides = |n: i64| {
            let mut q = Queue::default();
            (0..n as usize).map(|i| { q.replace(&(0..n).collect::<Vec<_>>(), i); if q.past_half() { 'B' } else { 'A' } }).collect::<String>()
        };
        assert_eq!([1, 2, 5, 6].map(sides), ["A", "AB", "AAABB", "AAABBB"]);
        assert!(!Queue::default().past_half());
    }

    #[test]
    fn clearing_can_be_undone() {
        let mut q = Queue::default();
        q.replace(&[1, 2, 3], 1);
        q.clear(true);
        assert_eq!((tracks(&q), q.track(q.current)), (vec![2], Some(2)), "the song that's playing stays");
        q.append(&[4]);
        q.unclear();
        assert_eq!((tracks(&q), q.track(q.current)), (vec![1, 2, 3, 4], Some(2)));
        q.clear(false);
        assert_eq!((q.entries.len(), q.current), (0, 0));
        q.unclear();
        assert_eq!((tracks(&q), q.track(q.current)), (vec![1, 2, 3, 4], Some(2)));
        q.unclear();
        assert_eq!(tracks(&q), [1, 2, 3, 4], "undoing twice changes nothing");
    }
}
