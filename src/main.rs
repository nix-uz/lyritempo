mod clock;
mod lettering;
mod lyrics;
mod media;
mod terminal;
mod theme;

use clock::PlaybackClock;
use lyrics::{Lyrics, Track};
use media::{Backend, Session};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use terminal::{Action, Display, Frame, Screen};

const HELP: &str = "LyriTempo — synchronized terminal lyrics

Usage: lyritempo [OPTIONS]

  --list-players   List detected media sessions, then exit
  --player NAME    Follow a player by name or ID (case-insensitive substring)
  --offset MS      Show words earlier (+) or later (-), default 0 ms
  --plain          Use regular text instead of enlarged letters
  --no-context     Hide the small lyric line below the current word
  --minimal        Hide the track, context and controls
  --preview TEXT   Print enlarged text once without a media player
  --demo           Try an offline sample without a media player
  --debug          Print lyric source and word timing to stderr
  --debug-clock    Print playback samples and clock estimates to stderr
  -h, --help       Show this help
  -V, --version    Show version

Keys: s align to a sung line, ←/→ adjust by 50 ms, 0 reset
      t text, c context, m minimal, q quit";

#[derive(Default)]
struct Options {
    display: Display,
    player: String,
    debug: bool,
    debug_clock: bool,
    preview: Option<String>,
    demo: bool,
    list: bool,
}

fn options(mut args: impl Iterator<Item = String>) -> Result<Option<Options>, String> {
    let mut opts = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--player" => {
                opts.player = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.starts_with('-'))
                    .ok_or("Expected a player name")?
            }
            "--offset" => {
                opts.display.offset = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|n| (-10000..=10000).contains(n))
                    .ok_or("Expected an offset from -10000 to 10000 ms")?
            }
            "--debug" => opts.debug = true,
            "--debug-clock" => opts.debug_clock = true,
            "--plain" => opts.display.plain = true,
            "--no-context" => opts.display.hide_context = true,
            "--minimal" => opts.display.minimal = true,
            "--preview" => {
                opts.preview = Some(
                    args.next()
                        .map(|s| media::clean(&s))
                        .filter(|s| !s.is_empty())
                        .ok_or("Expected text to preview")?,
                );
            }
            "--demo" => opts.demo = true,
            "--list-players" => opts.list = true,
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("LyriTempo {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            _ => return Err(format!("Unknown option {arg}. See --help.")),
        }
    }
    Ok(Some(opts))
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("LyriTempo: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let Some(mut opts) = options(std::env::args().skip(1))? else {
        return Ok(());
    };
    if let Some(text) = opts.preview {
        terminal::preview(&text, opts.display.plain)?;
        return Ok(());
    }
    if opts.list {
        let sessions = Backend::new()?.sessions()?;
        if sessions.is_empty() {
            println!("No active media sessions with track information.");
        }
        for s in sessions {
            let state = if s.playing { "playing" } else { "paused" };
            println!(
                "{} ({})  {state}  {} — {}",
                s.name, s.id, s.track.artist, s.track.title
            );
        }
        return Ok(());
    }

    let mut screen = Screen::new()?;
    let (tx, rx) = mpsc::channel();
    let (requests, work) = mpsc::channel();
    if opts.demo {
        thread::spawn(move || demo(tx));
    } else {
        let updates = tx.clone();
        thread::spawn(move || monitor(opts.player, updates));
        thread::spawn(move || load_lyrics(work, tx));
    }
    let mut current: Option<(Session, PlaybackClock)> = None;
    let mut lyrics: Option<Lyrics> = None;
    let mut message = "Looking for a media player…".to_owned();
    let mut last_word = None;
    let mut default_offset = opts.display.offset;
    let mut offsets = HashMap::<Track, i64>::new();
    loop {
        for update in rx.try_iter() {
            match update {
                Update::Idle(reason) => {
                    current = None;
                    lyrics = None;
                    message = reason;
                }
                Update::Playback(s) => {
                    if let Some((old, clock)) = &mut current
                        && !opts.demo
                        && old.id == s.id
                        && old.track == s.track
                    {
                        if opts.debug_clock {
                            eprintln!(
                                "[clock] {} reported={:?} estimate={:.3}s rate={}",
                                s.name,
                                s.position,
                                clock.position(s.sampled_at).as_secs_f64(),
                                s.rate
                            );
                        }
                        clock.update(&s);
                        *old = s;
                    } else {
                        last_word = None;
                        opts.display.offset =
                            offsets.get(&s.track).copied().unwrap_or(default_offset);
                        lyrics = None;
                        message = "Looking up lyrics…".into();
                        if !opts.demo {
                            requests.send(s.track.clone())?;
                        }
                        let clock = PlaybackClock::new(&s);
                        current = Some((s, clock));
                    }
                }
                Update::Lyrics(track, result) => {
                    if !current.as_ref().is_some_and(|(s, _)| s.track == track) {
                        continue;
                    }
                    match result {
                        Ok(Some(data)) => {
                            if opts.debug {
                                eprintln!(
                                    "[lyrics] {}  {} words",
                                    data.source.as_str(),
                                    data.words.len()
                                );
                            }
                            lyrics = Some(data);
                            message.clear();
                        }
                        Ok(None) => message = "No timed lyrics found".into(),
                        Err(error) => {
                            if opts.debug {
                                eprintln!("[lyrics] {error}");
                            }
                            message = "Could not load lyrics from LRCLIB".into();
                        }
                    }
                }
            }
        }
        let session = current.as_ref().map(|(s, _)| s);
        let position = current
            .as_ref()
            .map(|(s, c)| {
                let p = c.position(Instant::now());
                s.track.duration.map_or(p, |d| p.min(d))
            })
            .unwrap_or_default();
        if opts.debug {
            let lookup = clock::lookup(position, opts.display.offset);
            let word = lyrics.as_ref().and_then(|l| l.word_at_with_timing(lookup));
            if last_word != word.map(|(_, t)| t) {
                last_word = word.map(|(_, t)| t);
                eprintln!("[sync] clock={position:.3?} lookup={lookup:.3?} word={word:?}");
            }
        }
        screen.render(
            Frame {
                session,
                position,
                lyrics: lyrics.as_ref(),
                message: &message,
            },
            &opts.display,
        )?;
        let previous_offset = opts.display.offset;
        match terminal::input(&mut opts.display)? {
            Action::Quit => break,
            Action::Continue => {}
            Action::Align => {
                // Use the clock at keypress, not the previous render frame.
                if let Some((_, clock)) = &current
                    && let Some(data) = &lyrics
                    && let Some(offset) =
                        data.align_line(clock.position(Instant::now()), previous_offset)
                {
                    opts.display.offset = offset;
                }
            }
        }
        if opts.display.offset != previous_offset {
            if let Some(s) = session {
                offsets.insert(s.track.clone(), opts.display.offset);
            } else {
                default_offset = opts.display.offset;
            }
        }
    }
    Ok(())
}

enum Update {
    Playback(Session),
    Idle(String),
    Lyrics(Track, Result<Option<Lyrics>, String>),
}

fn monitor(filter: String, tx: Sender<Update>) {
    let mut previous = None;
    let mut backend = None;
    loop {
        let result = backend
            .take()
            .map_or_else(Backend::new, Ok)
            .and_then(|mut b| {
                let sessions = b.sessions()?;
                backend = Some(b);
                Ok(media::select(sessions, &filter, previous.as_deref()))
            });
        let update = match result {
            Ok(Some(s)) => {
                previous = Some(s.id.clone());
                Update::Playback(s)
            }
            Ok(None) if !filter.is_empty() => {
                Update::Idle(format!("Waiting for {}", media::clean(&filter)))
            }
            Ok(None) => Update::Idle("Play a song in a media player or browser".into()),
            Err(e) => Update::Idle(media::clean(&e)),
        };
        let interval = match &update {
            Update::Idle(_) => 1000,
            Update::Playback(s) if !s.playing => 180,
            _ => 100,
        };
        if tx.send(update).is_err() {
            break;
        }
        thread::sleep(Duration::from_millis(interval));
    }
}

fn load_lyrics(work: Receiver<Track>, tx: Sender<Update>) {
    let mut cache = VecDeque::<(Track, Lyrics)>::new();
    while let Ok(first) = work.recv() {
        // Skip obsolete requests after a burst of track changes.
        let track = work.try_iter().last().unwrap_or(first);
        let result = if let Some((_, hit)) = cache.iter().find(|(t, _)| t == &track) {
            Ok(Some(hit.clone()))
        } else {
            let result = lyrics::fetch(&track).map_err(|err| err.to_string());
            if let Ok(Some(data)) = &result {
                cache.push_front((track.clone(), data.clone()));
                cache.truncate(12);
            }
            result
        };
        if tx.send(Update::Lyrics(track, result)).is_err() {
            break;
        }
    }
}

fn demo(tx: Sender<Update>) {
    let track = Track {
        title: "After Midnight".into(),
        artist: "LyriTempo".into(),
        album: None,
        duration: Some(Duration::from_secs(20)),
    };
    let lyrics = lyrics::parse_lrc(
        "[00:00]Watch the city lights\n[00:04]Dance across the water\n[00:08]One beat at a time\n[00:12]คืนนี้ 東京 café again\n[00:16]♫\n[00:20]",
    );
    loop {
        let s = Session {
            id: "demo".into(),
            name: "Offline demo".into(),
            track: track.clone(),
            playing: true,
            rate: 1.,
            position: Some(Duration::ZERO),
            sampled_at: Instant::now(),
        };
        if tx.send(Update::Playback(s)).is_err()
            || tx
                .send(Update::Lyrics(track.clone(), Ok(lyrics.clone())))
                .is_err()
        {
            break;
        }
        thread::sleep(track.duration.unwrap());
    }
}

#[test]
fn parses_user_preferences() {
    let defaults = options(std::iter::empty()).unwrap().unwrap();
    assert_eq!(defaults.display.offset, 0);
    assert!(!defaults.display.hide_context);
    let hidden = options(["--no-context".into()].into_iter())
        .unwrap()
        .unwrap();
    assert!(hidden.display.hide_context);
    assert!(!hidden.display.minimal);
    let args = [
        "--offset",
        "-125",
        "--player",
        "Riff",
        "--plain",
        "--minimal",
    ];
    let o = options(args.into_iter().map(String::from))
        .unwrap()
        .unwrap();
    assert_eq!(o.display.offset, -125);
    assert_eq!(o.player, "Riff");
    assert!(o.display.plain && o.display.minimal);
    assert!(options(["--offset", "10001"].into_iter().map(String::from)).is_err());
}
