# Homescar

A music player shaped like a limpet. It sits on your desktop, its ridges rise with the music, and light
comes through the shell while something plays.

![The shell playing a song, docked to its library (a slab of rock) and its queue (a mermaid's purse)](docs/homescar.png)

*The bands and records in this picture are made up.*

A home scar is the mark a limpet grinds into its rock, and goes back to after every trip. This one also goes
back to the spot where you left it.

**This is 0.1, an early version.** It plays your own music files. Skins, the equaliser, Jellyfin and radio are
[still to come](#what-comes-next).

## Using it

| To | Do this |
|---|---|
| Play or pause | Click the peak, or press Space |
| Jump within a song | Click or drag along the rim, or press Left and Right |
| Change the volume | Turn the cone by its outer ridges, scroll over the shell, or press Up and Down |
| Change song | The two barnacles beside the peak, or Ctrl+Left and Ctrl+Right |
| Open the library or queue | The barnacles on the edge, or L and Q |
| Move it | Drag the middle of the shell, or the rock or leather of a panel |

Panels click into place beside the shell and move with it. Drag one away and it stays where you put it.

Your keyboard's media keys work, and the song shows up in the system's own media controls.

## What it does

- Plays FLAC, MP3, AAC and Apple Lossless (M4A), Ogg Vorbis, WAV and AIFF. Not Opus yet.
- Plays albums without gaps, including MP3s, whose files have silence added at both ends.
- Converts sample rates with its own filter, tested to come out accurate to better than 16 bits.
- Keeps an album together when a guest on one song would split it in two.
- Hides the songs on a drive you unplug, and brings them back when you plug it in.
- Remembers your queue, your place in the song and where everything sat.

It only reads your music files, it never changes them. It doesn't go online.

## Install

Download it from [Releases](https://github.com/subnetsmith/homescar/releases).

- **Windows 10 or 11:** run `Homescar_x64-setup.exe`. It isn't signed, so Windows may warn you: choose
  *More info*, then *Run anyway*. No admin rights needed.
- **Linux:** make `Homescar_amd64.AppImage` executable and run it. It needs a desktop with X11 or XWayland.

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
| `src/engine.rs` | Decoding, gapless playback, the sound device, the ridges' levels |
| `src/resample.rs` | The sample rate converter |
| `src/queue.rs` | What plays next: shuffle, repeat, reordering |
| `src/library.rs` | Folders, tags, albums, covers |
| `src/desk.rs` | The windows: docking, odd shapes, going home |
| `ui/` | The shell, rock and purse, each drawn by a shader |

## What comes next

1. **0.2** Skins: one file you can share, an editor, and old Winamp `.wsz` skins
2. **0.3** Equaliser, crossfade, volume levelling, speed, your own keys
3. **0.4** Jellyfin, internet radio, network shares
4. **0.5** Visualisers, playlists that fill themselves, play counts, tag and cover editing
5. **1.0** Sleep timer, alarm, Last.fm, ListenBrainz, Discord

## Licence

MIT. See [LICENSE](LICENSE).
