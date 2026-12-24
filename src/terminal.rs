use crate::{
    lyrics::Lyrics,
    media::Session,
    theme::{Palette, Theme},
};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Color, Print, ResetColor, SetForegroundColor},
    terminal::{
        self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
        enable_raw_mode,
    },
};
use std::io::{self, IsTerminal, Write};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub struct Display {
    pub minimal: bool,
    pub hide_context: bool,
    pub plain: bool,
    pub offset: i64,
}

#[derive(Default)]
struct WordCache {
    word: String,
    dimensions: (usize, usize),
    plain: bool,
    lines: Vec<String>,
}

impl WordCache {
    fn get(&mut self, word: &str, width: usize, height: usize, plain: bool) -> &[String] {
        if self.word != word || self.dimensions != (width, height) || self.plain != plain {
            self.lines = word_lines(word, width, height, plain);
            word.clone_into(&mut self.word);
            self.dimensions = (width, height);
            self.plain = plain;
        }
        &self.lines
    }
}

pub struct Screen {
    theme: Theme,
    cache: WordCache,
    last: Vec<Row>,
    size: (usize, usize),
}

#[derive(PartialEq, Debug)]
struct Row {
    y: usize,
    text: String,
    color: Color,
}

pub struct Frame<'a> {
    pub session: Option<&'a Session>,
    pub position: Duration,
    pub lyrics: Option<&'a Lyrics>,
    pub message: &'a str,
}

impl Screen {
    pub fn new() -> io::Result<Self> {
        enable_raw_mode()?;
        let screen = Self {
            theme: Theme::new(),
            cache: WordCache::default(),
            last: Vec::new(),
            size: (0, 0),
        };
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            Hide,
            Clear(ClearType::All)
        )?;
        Ok(screen)
    }

    pub fn render(&mut self, frame: Frame<'_>, options: &Display) -> io::Result<()> {
        let (width, height) = terminal::size()?;
        let size = (usize::from(width.saturating_sub(1)), usize::from(height));
        let rows = layout(&frame, options, size, &mut self.cache, self.theme.colors());
        if size == self.size && rows == self.last {
            return Ok(());
        }
        let mut out = io::stdout().lock();
        if size != self.size {
            queue!(out, Clear(ClearType::All))?;
        } else {
            for row in &self.last {
                if !rows.contains(row) {
                    queue!(out, MoveTo(0, row.y as u16), Clear(ClearType::CurrentLine))?;
                }
            }
        }
        for row in &rows {
            if size != self.size || !self.last.contains(row) {
                let x = size.0.saturating_sub(row.text.width()) / 2;
                queue!(
                    out,
                    MoveTo(x as u16, row.y as u16),
                    SetForegroundColor(row.color),
                    Print(&row.text),
                    ResetColor
                )?;
            }
        }
        out.flush()?;
        self.last = rows;
        self.size = size;
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), ResetColor, Show, LeaveAlternateScreen);
        let _ = disable_raw_mode();
    }
}

pub enum Action {
    Continue,
    Align,
    Quit,
}

pub fn input(display: &mut Display) -> io::Result<Action> {
    if event::poll(Duration::from_millis(30))?
        && let Event::Key(key) = event::read()?
        && key.kind != KeyEventKind::Release
    {
        match key.code {
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => return Ok(Action::Quit),
            KeyCode::Char('c' | 'C') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Ok(Action::Quit);
            }
            KeyCode::Char('c' | 'C') => display.hide_context = !display.hide_context,
            KeyCode::Char('s' | 'S') if key.kind == KeyEventKind::Press => {
                return Ok(Action::Align);
            }
            KeyCode::Char('m' | 'M') => display.minimal = !display.minimal,
            KeyCode::Char('t' | 'T') => display.plain = !display.plain,
            KeyCode::Left | KeyCode::Char('-') => {
                display.offset = (display.offset - 50).max(-10000)
            }
            KeyCode::Right | KeyCode::Char('+' | '=') => {
                display.offset = (display.offset + 50).min(10000)
            }
            KeyCode::Char('0') => display.offset = 0,
            _ => {}
        }
    }
    Ok(Action::Continue)
}

fn fit(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if text.width() <= width {
        return text.into();
    }
    let mut used = 0;
    let mut result = String::new();
    for g in text.graphemes(true) {
        used += g.width();
        if used >= width {
            break;
        }
        result.push_str(g);
    }
    result.push('…');
    result
}

fn context_line(lyrics: &Lyrics, i: usize, width: usize) -> String {
    let words = &lyrics.words;
    if width <= 4 {
        return fit(&words[i].text, width);
    }
    let focus = format!("‹ {} ›", fit(&words[i].text, width - 4));
    let room = width.saturating_sub(focus.width()) / 2;
    let mut left = String::new();
    let mut right = String::new();
    for word in words[..i].iter().rev().take(4) {
        if left.width() + word.text.width() >= room {
            break;
        }
        left.insert(0, ' ');
        left.insert_str(0, &word.text);
    }
    for word in words[i + 1..].iter().take(4) {
        if right.width() + word.text.width() >= room {
            break;
        }
        right.push(' ');
        right.push_str(&word.text);
    }
    // Equal cell widths keep the marked word centered even at song boundaries.
    let side = left.width().max(right.width());
    format!(
        "{}{}{}{}{}",
        " ".repeat(side - left.width()),
        left,
        focus,
        right,
        " ".repeat(side - right.width())
    )
}

fn time(t: Duration) -> String {
    format!("{}:{:02}", t.as_secs() / 60, t.as_secs() % 60)
}

fn layout(
    frame: &Frame<'_>,
    display: &Display,
    (w, h): (usize, usize),
    cache: &mut WordCache,
    colors: Palette,
) -> Vec<Row> {
    let mut rows = Vec::new();
    if w == 0 || h == 0 {
        return rows;
    }
    let mut put = |y, text: &str, color| {
        rows.push(Row {
            y,
            text: fit(text, w),
            color,
        })
    };
    let Some(s) = frame.session else {
        if h >= 5 {
            put(h / 2 - 2, "LyriTempo", colors.primary);
        }
        put(h / 2, frame.message, colors.text);
        if h >= 5 {
            put(h / 2 + 2, "q  quit", colors.muted);
        }
        return rows;
    };
    let chrome = !display.minimal && h >= 7;
    let reserved = if chrome { 3 } else { 0 };
    if chrome {
        let state = if s.playing { "Playing" } else { "Paused" };
        put(
            0,
            &format!("{}  ·  {}", s.track.title, s.track.artist),
            colors.text,
        );
        put(1, &format!("{state}  /  {}", s.name), colors.secondary);
        let mut progress = time(frame.position);
        if let Some(length) = s.track.duration {
            let n = w.saturating_sub(20).min(32);
            let done =
                (n as f64 * (frame.position.as_secs_f64() / length.as_secs_f64()).min(1.)) as usize;
            progress = format!(
                "{progress}  {}{}  {}",
                "━".repeat(done),
                "─".repeat(n - done),
                time(length)
            );
        }
        put(h - 2, &progress, colors.secondary);
        put(
            h - 1,
            &format!(
                "{}{} ms  ·  ←/→ adjust  ·  s sync  ·  t text  ·  c context  ·  m minimal  ·  q quit",
                if display.offset > 0 { "+" } else { "" },
                display.offset
            ),
            colors.muted,
        );
    }
    let lookup = crate::clock::lookup(frame.position, display.offset);
    let active = frame.lyrics.and_then(|l| l.word_at_with_timing(lookup));
    if let Some((word, _)) = active {
        let context = !display.hide_context && chrome && h >= 10;
        let max_h = h - 2 * reserved - if context { 2 } else { 0 };
        // Anchor the context to the viewport. Wrapped phrases can use
        // additional space above the normal word without moving that row.
        let slot = if display.plain {
            1
        } else {
            max_h.min(crate::lettering::MAX_ROWS)
        };
        let end = if context {
            (max_h - slot) / 2 + slot
        } else {
            max_h
        };
        let lines = cache.get(word, w, end, display.plain);
        let top = if lines.len() == 1 && !display.plain && slot >= 3 {
            // A missing glyph may fall back to a single terminal character.
            reserved + (max_h - slot) / 2 + crate::lettering::baseline(slot).div_ceil(2) - 1
        } else {
            reserved + ((max_h - lines.len()) / 2).min(end - lines.len())
        };
        let color = if s.playing {
            colors.primary
        } else {
            colors.secondary
        };
        for (i, line) in lines.iter().enumerate() {
            if !line.trim().is_empty() {
                put(top + i, line, color);
            }
        }
        if context && let Some(lyrics) = frame.lyrics {
            let i = lyrics.words.partition_point(|word| word.start <= lookup) - 1;
            put(reserved + end + 1, &context_line(lyrics, i, w), colors.text);
        }
    } else if !display.minimal && !frame.message.is_empty() {
        put(h / 2, frame.message, colors.muted);
    }
    rows
}

pub fn preview(text: &str, plain: bool) -> io::Result<()> {
    let (width, height) = terminal::size().unwrap_or((81, 17));
    let width = usize::from(width.saturating_sub(1).max(1));
    let height = usize::from(height.saturating_sub(1).max(1));
    let mut out = io::stdout().lock();
    let color = out.is_terminal();
    if color {
        queue!(out, SetForegroundColor(Theme::new().colors().primary))?;
    }
    for line in word_lines(text, width, height, plain) {
        let padding = width.saturating_sub(line.width()) / 2;
        writeln!(out, "{:padding$}{}", "", line.trim_end())?;
    }
    if color {
        queue!(out, ResetColor)?;
    }
    out.flush()
}

fn word_lines(word: &str, width: usize, height: usize, plain: bool) -> Vec<String> {
    if !plain && let Some(lines) = crate::lettering::large_word(word, width, height) {
        return lines;
    }
    let mut lines = vec![String::new()];
    let mut used = 0;
    for g in word.graphemes(true) {
        if used + g.width() > width {
            if lines.len() == height || g.width() > width {
                let last = lines.last_mut().unwrap();
                *last = fit(&format!("{last}…"), width);
                break;
            }
            lines.push(String::new());
            used = 0;
        }
        lines.last_mut().unwrap().push_str(g);
        used += g.width();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_session() -> Session {
        Session {
            name: "Player".into(),
            id: "player".into(),
            playing: true,
            rate: 1.,
            position: Some(Duration::ZERO),
            sampled_at: std::time::Instant::now(),
            track: crate::lyrics::Track {
                title: "Song".into(),
                ..Default::default()
            },
        }
    }

    #[test]
    fn context_stays_under_the_center_as_words_change() {
        let session = test_session();
        let lyrics = crate::lyrics::parse_lrc(
            "[00:00]I
[00:01]東京
[00:02]extraordinary
[00:03]café
[00:04]♫",
        )
        .unwrap();
        let mut cache = WordCache::default();
        for (w, h) in [(80, 24), (37, 17), (12, 10)] {
            let mut context_y = None;
            for word in &lyrics.words {
                let frame = Frame {
                    session: Some(&session),
                    position: word.start,
                    lyrics: Some(&lyrics),
                    message: "",
                };
                let rows = layout(
                    &frame,
                    &Display::default(),
                    (w, h),
                    &mut cache,
                    Palette::default(),
                );
                let row = rows.iter().find(|r| r.text.contains('‹')).unwrap();
                assert_eq!(*context_y.get_or_insert(row.y), row.y);
                let (before, rest) = row.text.split_once("‹ ").unwrap();
                let (current, after) = rest.split_once(" ›").unwrap();
                assert_eq!(before.width(), after.width());
                assert_eq!(current, fit(&word.text, w - 4));
                assert!(rows.iter().all(|r| r.text.width() <= w && r.y < h));
                assert!(rows.iter().any(|r| r.y >= 3 && r.y < row.y));
            }
        }
    }

    #[test]
    fn hiding_context_keeps_the_word_and_player_controls() {
        let session = test_session();
        let lyrics = crate::lyrics::parse_lrc("[00:00]Hello world").unwrap();
        let frame = Frame {
            session: Some(&session),
            position: Duration::ZERO,
            lyrics: Some(&lyrics),
            message: "",
        };
        let mut cache = WordCache::default();
        let mut draw =
            |display: &Display| layout(&frame, display, (80, 24), &mut cache, Palette::default());
        let mut display = Display {
            plain: true,
            ..Default::default()
        };
        let visible = draw(&display);
        assert!(
            visible
                .iter()
                .any(|row| row.text.trim() == "‹ Hello › world")
        );
        display.hide_context = true;
        let hidden = draw(&display);
        assert!(!hidden.iter().any(|row| row.text.contains("world")));
        assert!(hidden.iter().any(|row| row.text == "Hello"));
        for y in [0, 1, 22, 23] {
            assert!(hidden.contains(visible.iter().find(|row| row.y == y).unwrap()));
        }
        display.hide_context = false;
        assert_eq!(draw(&display), visible);
    }

    #[test]
    fn cache_tracks_text_mode_and_resize() {
        let mut cache = WordCache::default();
        assert!(cache.get("café", 80, 12, false).len() > 1);
        assert_eq!(cache.get("café", 80, 12, true), ["café"]);
        assert_eq!(cache.get("café", 80, 2, false), ["café"]);
        assert!(cache.get("café", 80, 12, false).len() > 1);
        assert_eq!(cache.get("เพลง", 80, 12, true), ["เพลง"]);
    }

    #[test]
    fn english_uses_the_same_font_and_preserves_case() {
        for word in ["Hello", "HELLO", "don't", "café", "Hello café"] {
            let lines = word_lines(word, 100, 12, false);
            assert_eq!(lines, crate::lettering::large_word(word, 100, 12).unwrap());
            assert!(lines.len() > 1);
        }
        assert_ne!(
            word_lines("Hello", 100, 12, false),
            word_lines("HELLO", 100, 12, false)
        );
        assert_eq!(word_lines("Hello", 80, 12, true), ["Hello"]);
    }

    #[test]
    fn text_scales_and_wraps() {
        for (width, height) in [(44, 10), (29, 7)] {
            let lines = word_lines("Hello", width, height, false);
            assert!((2..=height).contains(&lines.len()));
            assert!(lines.iter().all(|line| line.width() <= width));
        }
        assert_eq!(word_lines("東京音楽", 4, 2, false), ["東京", "音楽"]);
        assert_eq!(word_lines("เพลง", 20, 7, true), ["เพลง"]);
        assert_eq!(fit("e\u{301}中x", 3), "e\u{301}…");
    }
}
