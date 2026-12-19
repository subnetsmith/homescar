//! What the settings panel can change, and the check on what it sends.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on_top: bool,
    pub play_on_start: bool,
    /// Show the time left in place of the song's length.
    time_left: bool,
    /// How see-through the overlay is, in percent.
    overlay_clear: u8,
    /// Clicks go through the overlay to what's behind it.
    pub overlay_through: bool,
    /// How big everything is, in percent. 0 is a file from before this could be chosen.
    size: u16,
    /// How loud the sounds the player itself makes are, in percent. None: never changed.
    clicks: Option<u8>,
    clicks_off: bool,
    /// Play loud and quiet songs at about the same level, by their ReplayGain tags.
    pub level: Level,
    theme: Theme,
    /// Themes the user made and kept.
    mine: Vec<Theme>,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Off,
    Song,
    /// An album keeps its own loud and quiet parts. Songs on their own go by their song gain.
    #[default]
    Album,
}

/// Colours by name, as `#rrggbb`. One that isn't given keeps its usual colour.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Theme {
    name: String,
    /// Which body it goes on: empty is the limpet, anything else a style of the card.
    look: String,
    colours: BTreeMap<String, String>,
}

impl Settings {
    pub fn look(&self) -> &str {
        &self.theme.look
    }

    pub fn size(&self) -> f64 {
        if self.size == 0 { 1.0 } else { self.size as f64 / 100.0 }
    }

    /// How loud the player's own sounds are against the music, 0 to 1 on the same kind of curve as the volume.
    pub fn clicks(&self) -> f32 {
        if self.clicks_off { 0.0 } else { (self.clicks.unwrap_or(60) as f32 / 100.0).powi(2) }
    }

    pub fn sound(&self) -> bool {
        (self.size == 0 || (100..=200).contains(&self.size)) && self.overlay_clear <= 80 && self.clicks.is_none_or(|c| c <= 100) && self.mine.len() <= 200 && self.mine.iter().chain([&self.theme]).all(Theme::sound)
    }
}

impl Theme {
    fn sound(&self) -> bool {
        let hex = |c: &str| c.strip_prefix('#').is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        let name = |n: &str| n.len() <= 20 && n.bytes().all(|b| b.is_ascii_lowercase());
        self.name.chars().count() <= 40 && name(&self.look) && self.colours.len() <= 40 && self.colours.iter().all(|(k, c)| name(k) && hex(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_colours_get_in() {
        let with = |c: &str| serde_json::from_str::<Settings>(&format!(r#"{{"theme":{{"name":"x","colours":{{"shell":"{c}"}}}}}}"#)).unwrap();
        assert!(Settings::default().sound());
        assert!(with("#12aBcf").sound());
        for size in ["-1", "50", "201", "1e9"] {
            assert!(!serde_json::from_str::<Settings>(&format!(r#"{{"size":{size}}}"#)).is_ok_and(|s| s.sound()), "{size}");
        }
        // a level that isn't one of the three doesn't get as far as sound()
        assert!(serde_json::from_str::<Settings>(r#"{"level":"loud"}"#).is_err());
        assert!(serde_json::from_str::<Settings>(r#"{"level":"song"}"#).is_ok_and(|s| s.level == Level::Song && s.sound()));
        assert!(Settings::default().level == Level::Album);
        for bad in ["", "red", "#12345", "#12345g", "#1234567", "url(x)", "#12é45"] {
            assert!(!with(bad).sound(), "{bad}");
        }
    }
}
