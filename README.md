# Homescar

A music player you can wear as a limpet, a tape recorder, an old television or twelve other things. It sits on your
desktop cut to its own shape, and moves with the music.

![The limpet playing a song, with its settings, its queue, its library and the small overlay around it, all cut from rock](docs/homescar.png)

*The bands and records in these pictures are made up.*

A home scar is the mark a limpet grinds into its rock, and goes back to after every trip. This one also goes
back to the spot where you left it.

**This is 0.1, an early version.** It plays your own music files. Shareable skins, the equaliser, Jellyfin and radio are
[still to come](#what-comes-next).

## The players

![All fifteen](docs/looks.png)

- **Shells:** Limpet, Night dive, Squid ink. They light up from inside.
- **Things:** Tape recorder, Old TV, Round scope, Walkman, Needle meter, 90s laptop, Craft hour, Bizarre. The reels turn,
  the needle swings, and on Windows the television shows the picture of an MP4 video.
- **Plain players:** Simple, Simple dark, Frutiger Aero, Streaming.

Right-click the player to change it. Change any of its colours in Settings and it becomes your own, which you can name
and keep. Everything can be drawn at 100, 125, 150 or 200%.

The shells and things also sound like what they are: keys click, tape clunks, the television warms up. Settings has a
volume for that, and a way to mute it. The plain players are silent.

On the Old TV, changing channel changes album: turn the knob under the screen, or press Page Up and Page Down. On the
Tape recorder and the Walkman, an album turns over to side B halfway through, without stopping the music.

## Using it

Every button says what it does when you point at it. There are keys too:

| To | Press, or do this |
|---|---|
| Play or pause | Space |
| Jump within a song | Left and Right |
| Change song | Ctrl+Left and Ctrl+Right |
| Next or previous album (Old TV) | Page Up and Page Down, or the right and left half of its knob |
| Change the volume | Up and Down, or scroll over the player |
| Mute | M, or the middle mouse button |
| Open the library, queue, settings or overlay | L, Q, S and O |
| Change the player or a setting | Right-click the player or the overlay |
| Find the song that's playing | G |
| Sleep timer: off, 15, 30 or 60 minutes, or the end of this song | Z goes through them, or choose in Settings |
| Fill the screen with a video (Windows) | F, or double-click the television. Escape goes back |
| Add music | Choose a folder in the library, or drop one on any window |
| Move it | Drag it anywhere that isn't a button |

Panels click into place beside the player and move with it. Drag one away and it stays where you put it.

Cleared the queue by mistake? The button says Undo for ten seconds.

The sleep timer fades the music out over ten seconds, then pauses it, so Space carries on from there. Pointing at
the player says how long is left.

Your keyboard's media keys work, and the song shows up in the system's own media controls.

## Playlists

Select songs or an album in the library and choose *Add to a playlist*, or keep the whole queue as one. They're in the
library's Playlists tab, where you can drag songs into order. Drop an `.m3u` or `.m3u8` file on Homescar to bring a
playlist in from another player.

Two lists at the top of that tab fill themselves: *Most played* and *Recently added*, up to 100 songs each. A song
counts as played when it ends by itself, or when you move on after hearing more than half of it or four minutes.

**Spotify playlists:** save one as a `.csv` with [Exportify](https://exportify.net), then drop it on Homescar or use
*Open a playlist file...*. Homescar finds the songs you already have by their title and artist, and lists the rest by
name. When you add one of those later, it fills its place by itself. Homescar doesn't download anything.

## The overlay

Press O for a small player that stays over your other windows. Drag it where you like; its buttons come out when
the mouse is on it. In Settings you can make it see-through, or let clicks go through it to whatever is underneath.

It stays over windows and borderless games. A game in exclusive full screen draws over everything, so use
borderless mode there.

## What it does

- Plays FLAC, MP3, AAC and Apple Lossless (M4A), Ogg Vorbis, Opus, WAV and AIFF, and the sound of MP4 videos.
- Plays albums without gaps, including MP3s, whose files have silence added at both ends.
- Levels the volume from ReplayGain tags (Opus's R128 too), by album or by song, and never so far that it clips.
- Converts sample rates with its own filter, tested to come out accurate to better than 16 bits.
- Keeps an album together when a guest on one song would split it in two.
- Hides the songs on a drive you unplug, and brings them back when you plug it in.
- Remembers your queue, your place in the song and where everything sat.

It only reads your music files, it never changes them. It only goes online when you press
*Look for a new version* in Settings.

## Install

Download it from [Releases](https://github.com/subnetsmith/homescar/releases).

- **Windows 10 or 11:** run `Homescar_x64-setup.exe`. It isn't signed, so Windows may warn you: choose
  *More info*, then *Run anyway*. No admin rights needed.
- **Linux:** make `Homescar_amd64.AppImage` executable and run it. It needs a desktop with X11 or XWayland.

**Updating:** from 0.1.2 on, Settings → Updates → *Look for a new version* fetches the next one, checks
it was signed by this project, puts it in place and starts Homescar again. Your music, folders and
settings stay as they are.

## Build it yourself

You need [Rust](https://rustup.rs) and Tauri's [system packages](https://tauri.app/start/prerequisites/)
(on Linux, `libasound2-dev` as well).

```
cargo run --release
cargo test
```

`HOMESCAR_DATA=/some/folder` keeps the library and settings in that folder instead of the usual place.

| File | What is in it |
|---|---|
| `src/engine.rs` | Decoding, gapless playback, the sound device, the levels the players move to |
| `src/opus.rs` | Opus, which the decoding library doesn't have |
| `src/resample.rs` | The sample rate converter |
| `src/queue.rs` | What plays next: shuffle, repeat, reordering |
| `src/library.rs`, `src/playlists.rs` | Folders, tags, albums, covers, playlists |
| `src/plays.rs` | Play counts, and the lists that fill themselves |
| `src/settings.rs` | The settings and the player you picked |
| `src/desk.rs` | The windows: docking, odd shapes, sizes, going home |
| `ui/` | The pages. Every player's look is in `looks.css`, its pictures in `art/` and its sounds in `sounds/` |
| `tools/try_linux.py` | Uses the finished Linux app the way a person would |

## What comes next

1. **0.2** Skins: your own shapes and pictures in one file you can share, and old Winamp `.wsz` skins
2. **0.3** Equaliser, crossfade, speed, your own keys
3. **0.4** Jellyfin, internet radio, network shares
4. **0.5** Visualisers, tag and cover editing
5. **1.0** Alarm, Last.fm, ListenBrainz, Discord

## Licence

The code is MIT, see [LICENSE](LICENSE). The shells, objects and sounds are real ones that people gave away:
[CREDITS.md](CREDITS.md) says whose.
