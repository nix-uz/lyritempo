# LyriTempo

Follow a song word by word in your terminal. LyriTempo watches desktop media sessions, looks up timed lyrics on [LRCLIB](https://lrclib.net/), and shows the current word with nearby lyrics, track details and playback progress.

Run `lyritempo --demo` to try the display and timing controls offline.

## Install

Use a recent stable Rust toolchain with Cargo and an interactive UTF-8 terminal. Set up playback discovery for your system first.

| System | Playback source | Setup |
| --- | --- | --- |
| Linux | MPRIS on your desktop session bus | Install the D-Bus, Pango and Cairo development files. On Debian or Ubuntu, run `sudo apt install build-essential pkg-config libdbus-1-dev libpango1.0-dev`. |
| Windows 10 1809 or later | [Windows system media sessions](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssessionmanager) | Use Windows PowerShell 5.1, included with Windows, and the MSVC build tools for Rust. |
| macOS | The current system Now Playing session | Install [nowplaying-cli](https://github.com/kirtan-shah/nowplaying-cli) with `brew install nowplaying-cli`. It uses private macOS APIs and may need an update after an OS upgrade. |

From the project directory, run

```sh
cargo install --path . --locked
lyritempo
```

If the command is missing, add Cargo's bin directory to your PATH. The default is `~/.cargo/bin` on Linux and macOS or `%USERPROFILE%\.cargo\bin` on Windows. You can also run `cargo run --locked -- --demo` from the checkout.

## Find a player

Start a song in Spotify, YouTube Music, Liner, Riff, or another app that shares its playback with the operating system. LyriTempo prefers playing sessions over paused ones and keeps the same player when several are playing. You can start the app before your player and leave it open when switching players.

```sh
lyritempo --list-players
lyritempo --player spotify
lyritempo --player firefox --offset -100
```

- On Linux and Windows, pass any part of the name or ID shown by `--list-players`. Matching ignores case. A browser tab may appear under the browser's name. Electron apps may also report a generic name.
- On macOS, the helper exposes a single session named `Now Playing`. Switch sources in macOS and run LyriTempo without a player filter.
- If a song is missing, check that your desktop media controls show its title and artist. A player that hides its media session or metadata cannot be detected. If it omits position, timing starts when LyriTempo first sees the song and seeks cannot be tracked reliably.

## Adjust the display

Run `lyritempo --no-context` to hide the small lyric line below the current word while keeping track details, progress and controls visible. Press `c` to toggle that line during playback.

| Key | Action |
| --- | --- |
| `s` | Align the nearest sung line with what you hear |
| ← or `-` | Show lyrics 50 ms later |
| → or `+` | Show lyrics 50 ms earlier |
| `0` | Use the timestamps without an offset |
| `t` | Toggle regular and enlarged text |
| `c` | Show or hide the small lyric line |
| `m` | Toggle the word-only view |
| `q`, Esc or Ctrl+C | Quit |

LyriTempo starts at 0 ms and follows the supplied timestamps. Choose a starting offset between −10,000 and +10,000 ms with `--offset`. Timing adjustments made during playback apply to that song for the current session. Other songs keep the starting offset. Use `lyritempo --minimal --plain` for a single word in regular text at the supplied timestamp.

### If a song is out of sync

Press `s` as you hear the first word of a distinct line, ideally just after a pause. LyriTempo aligns the closest sung line within 2.5 seconds. It ignores empty lines, musical notes and individual word markers when choosing the line. If there is no nearby line, the offset stays unchanged.

If lyrics still appear late, press → to bring them forward. If they appear early, press ← to delay them. Press `0` to clear the correction for this song.

### Matugen colors

LyriTempo reads Matugen’s QuickShell palette from `$XDG_CACHE_HOME/quickshell-colors.json` (normally `~/.cache/quickshell-colors.json`). The active word uses `primary`, the progress bar and paused lyrics use `secondary`, and the surrounding text uses `text` and `subtext`. The display picks up changes within a second. Without a palette, LyriTempo uses terminal colors. A nonempty `NO_COLOR` disables colors.

To use another Matugen JSON template, set `LYRITEMPO_COLORS` to its output path. The file needs a top-level `primary` color in `#RRGGBB` format. The other colors are optional. Run `lyritempo --preview "คืนนี้"` to check the active color in your terminal.

### Large lyrics across languages

Large lettering is on by default. Try your own text without music or a network connection.

```sh
lyritempo --preview "คืนนี้"
lyritempo --preview "Hello 東京"
lyritempo --preview "♫"
lyritempo --preview "مرحبا"
lyritempo --preview "café"
```

LyriTempo draws whole words using your installed fonts through Pango on Linux, Core Text on macOS and Uniscribe on Windows. English uses the same renderer as other scripts and keeps the original capitalization and punctuation. Long Thai and East Asian phrases can span multiple rows. Narrow windows use finer dots or regular text when space runs out.

For missing characters, install a system font for that script and restart LyriTempo. On Debian or Ubuntu, `sudo apt install fonts-noto-core fonts-noto-cjk` covers Thai, Arabic, Hindi, Chinese, Japanese, Korean and many other scripts. The terminal font needs block and Braille characters for the enlarged view. Press `t` for the original text.

## Timing and privacy

LyriTempo sends the song title and artist to LRCLIB, plus album and duration when both are available. It keeps the last 12 successful lookups in memory. No account or microphone access is needed. The demo and player listing make no lyric requests.

Word timestamps are used when available. For line-only lyrics, LyriTempo estimates word timing from word lengths, punctuation and the typical pace of the song. Long breaks between lines can otherwise stretch a short phrase across a silence. When both durations are known, recordings more than two seconds apart are excluded from lyric matching. Exact results depend on the recording and the quality of the player timestamps. Untimed lyrics are skipped. A line containing only musical notes such as ♪ or ♫ stays visible until its end timestamp or the next timed line. Gaps without a cue stay blank.

For diagnostics, run `lyritempo --debug --debug-clock 2> lyritempo.log`. The log can contain song lyrics and player information.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

GitHub Actions builds and tests Linux, Windows and macOS, then saves the executable for each runner as a workflow artifact. Live playback requires an interactive desktop session.

[MIT license](LICENSE)
