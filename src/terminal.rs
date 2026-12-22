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

const GLYPH_HEIGHT: usize = 7;
const SCALE_NUMERATOR: usize = 3;
const SCALE_DENOMINATOR: usize = 2;
const LETTER_SPACING: usize = 2;

#[derive(Default)]
pub struct Display {
    pub minimal: bool,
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

pub fn input(display: &mut Display) -> io::Result<bool> {
    if event::poll(Duration::from_millis(30))?
        && let Event::Key(key) = event::read()?
        && key.kind != KeyEventKind::Release
    {
        match key.code {
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => return Ok(false),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Ok(false);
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
    Ok(true)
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
                "{}{} ms  ·  ←/→ sync  ·  t text  ·  m minimal  ·  q quit",
                if display.offset > 0 { "+" } else { "" },
                display.offset
            ),
            colors.muted,
        );
    }
    let lookup = crate::clock::lookup(frame.position, display.offset);
    let active = frame.lyrics.and_then(|l| l.word_at_with_timing(lookup));
    if let Some((word, _)) = active {
        let context = chrome && h >= 10;
        let max_h = h - 2 * reserved - if context { 2 } else { 0 };
        let lines = cache.get(word, w, max_h, display.plain);
        let top = reserved + (max_h - lines.len()) / 2;
        for (i, line) in lines.iter().enumerate() {
            put(
                top + i,
                line,
                if s.playing {
                    colors.primary
                } else {
                    colors.secondary
                },
            );
        }
        if context && let Some(lyrics) = frame.lyrics {
            let i = lyrics.words.partition_point(|word| word.start <= lookup) - 1;
            let mut left = i;
            let mut right = i;
            let mut width = word.width() + 4;
            for n in 1..=4 {
                if let Some(j) = i.checked_sub(n)
                    && j + 1 == left
                    && width + lyrics.words[j].text.width() < w
                {
                    width += lyrics.words[j].text.width() + 1;
                    left = j;
                }
                if let Some(next) = lyrics.words.get(i + n)
                    && right + 1 == i + n
                    && width + next.text.width() < w
                {
                    width += next.text.width() + 1;
                    right += 1;
                }
            }
            let text = (left..=right)
                .map(|j| {
                    if j == i {
                        format!("‹ {word} ›")
                    } else {
                        lyrics.words[j].text.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            put(top + lines.len() + 1, &text, colors.text);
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
    if !plain
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " !?.,-'\"♪".contains(c))
    {
        let count = word.chars().count();
        if height >= 10 && count * 9 <= width + 2 {
            return render_word(word);
        }
        if height >= 7 && count * 6 <= width + 1 {
            return (0..7)
                .map(|y| {
                    word.chars()
                        .map(|c| glyph(c)[y])
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect();
        }
    }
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

fn render_word(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();

    let scaled_rows = scale_rows(GLYPH_HEIGHT);

    let mut lines = Vec::with_capacity(scaled_rows.len());

    for &source_row in &scaled_rows {
        let mut line = String::new();

        for (char_index, character) in chars.iter().enumerate() {
            let glyph = glyph(*character);
            let row = glyph[source_row];

            let scaled = scale_row(row);

            line.push_str(&scaled);

            if char_index + 1 < chars.len() {
                line.push_str(&" ".repeat(LETTER_SPACING));
            }
        }

        lines.push(line);
    }

    lines
}

/// Scale the 5x7 glyph vertically by exactly 1.5x.
///
/// 7 source rows become 10 output rows.
///
/// Mapping:
///
/// 0
/// 0
/// 1
/// 2
/// 2
/// 3
/// 4
/// 4
/// 5
/// 6
fn scale_rows(height: usize) -> Vec<usize> {
    let output_height = height * SCALE_NUMERATOR / SCALE_DENOMINATOR;

    (0..output_height)
        .map(|output_row| {
            let source_row = output_row * SCALE_DENOMINATOR / SCALE_NUMERATOR;

            source_row.min(height - 1)
        })
        .collect()
}

/// Scale a single 5-column row horizontally by 1.5x.
///
/// 5 source columns become 7 output columns.
fn scale_row(row: &str) -> String {
    let chars: Vec<char> = row.chars().collect();

    let output_width = chars.len() * SCALE_NUMERATOR / SCALE_DENOMINATOR;

    let mut result = String::with_capacity(output_width);

    for output_column in 0..output_width {
        let source_column = output_column * SCALE_DENOMINATOR / SCALE_NUMERATOR;

        let character = chars.get(source_column).copied().unwrap_or(' ');

        result.push(character);
    }

    result
}

fn glyph(character: char) -> [&'static str; GLYPH_HEIGHT] {
    match character.to_ascii_uppercase() {
        'A' => [
            "  █  ",
            " █ █ ",
            "█   █",
            "█████",
            "█   █",
            "█   █",
            "█   █",
        ],

        'B' => [
            "████ ",
            "█   █",
            "█   █",
            "████ ",
            "█   █",
            "█   █",
            "████ ",
        ],

        'C' => [
            " ████",
            "█    ",
            "█    ",
            "█    ",
            "█    ",
            "█    ",
            " ████",
        ],

        'D' => [
            "████ ",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            "████ ",
        ],

        'E' => [
            "█████",
            "█    ",
            "█    ",
            "████ ",
            "█    ",
            "█    ",
            "█████",
        ],

        'F' => [
            "█████",
            "█    ",
            "█    ",
            "████ ",
            "█    ",
            "█    ",
            "█    ",
        ],

        'G' => [
            " ████",
            "█    ",
            "█    ",
            "█ ███",
            "█   █",
            "█   █",
            " ████",
        ],

        'H' => [
            "█   █",
            "█   █",
            "█   █",
            "█████",
            "█   █",
            "█   █",
            "█   █",
        ],

        'I' => [
            "█████",
            "  █  ",
            "  █  ",
            "  █  ",
            "  █  ",
            "  █  ",
            "█████",
        ],

        'J' => [
            "█████",
            "    █",
            "    █",
            "    █",
            "    █",
            "█   █",
            " ███ ",
        ],

        'K' => [
            "█   █",
            "█  █ ",
            "█ █  ",
            "███  ",
            "█ █  ",
            "█  █ ",
            "█   █",
        ],

        'L' => [
            "█    ",
            "█    ",
            "█    ",
            "█    ",
            "█    ",
            "█    ",
            "█████",
        ],

        'M' => [
            "█   █",
            "██ ██",
            "█ █ █",
            "█ █ █",
            "█   █",
            "█   █",
            "█   █",
        ],

        'N' => [
            "█   █",
            "██  █",
            "██  █",
            "█ █ █",
            "█  ██",
            "█  ██",
            "█   █",
        ],

        'O' => [
            " ███ ",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            " ███ ",
        ],

        'P' => [
            "████ ",
            "█   █",
            "█   █",
            "████ ",
            "█    ",
            "█    ",
            "█    ",
        ],

        'Q' => [
            " ███ ",
            "█   █",
            "█   █",
            "█   █",
            "█ █ █",
            "█  ██",
            " ████",
        ],

        'R' => [
            "████ ",
            "█   █",
            "█   █",
            "████ ",
            "█ █  ",
            "█  █ ",
            "█   █",
        ],

        'S' => [
            " ████",
            "█    ",
            "█    ",
            " ███ ",
            "    █",
            "    █",
            "████ ",
        ],

        'T' => [
            "█████",
            "  █  ",
            "  █  ",
            "  █  ",
            "  █  ",
            "  █  ",
            "  █  ",
        ],

        'U' => [
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            " ███ ",
        ],

        'V' => [
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            " █ █ ",
            "  █  ",
        ],

        'W' => [
            "█   █",
            "█   █",
            "█   █",
            "█ █ █",
            "█ █ █",
            "██ ██",
            "█   █",
        ],

        'X' => [
            "█   █",
            "█   █",
            " █ █ ",
            "  █  ",
            " █ █ ",
            "█   █",
            "█   █",
        ],

        'Y' => [
            "█   █",
            "█   █",
            " █ █ ",
            "  █  ",
            "  █  ",
            "  █  ",
            "  █  ",
        ],

        'Z' => [
            "█████",
            "    █",
            "   █ ",
            "  █  ",
            " █   ",
            "█    ",
            "█████",
        ],

        '0' => [
            " ███ ",
            "█   █",
            "█  ██",
            "█ █ █",
            "██  █",
            "█   █",
            " ███ ",
        ],

        '1' => [
            "  █  ",
            " ██  ",
            "█ █  ",
            "  █  ",
            "  █  ",
            "  █  ",
            "█████",
        ],

        '2' => [
            " ███ ",
            "█   █",
            "    █",
            "   █ ",
            "  █  ",
            " █   ",
            "█████",
        ],

        '3' => [
            "████ ",
            "    █",
            "    █",
            " ███ ",
            "    █",
            "    █",
            "████ ",
        ],

        '4' => [
            "   █ ",
            "  ██ ",
            " █ █ ",
            "█  █ ",
            "█████",
            "   █ ",
            "   █ ",
        ],

        '5' => [
            "█████",
            "█    ",
            "█    ",
            "████ ",
            "    █",
            "    █",
            "████ ",
        ],

        '6' => [
            " ███ ",
            "█    ",
            "█    ",
            "████ ",
            "█   █",
            "█   █",
            " ███ ",
        ],

        '7' => [
            "█████",
            "    █",
            "   █ ",
            "  █  ",
            " █   ",
            " █   ",
            " █   ",
        ],

        '8' => [
            " ███ ",
            "█   █",
            "█   █",
            " ███ ",
            "█   █",
            "█   █",
            " ███ ",
        ],

        '9' => [
            " ███ ",
            "█   █",
            "█   █",
            " ████",
            "    █",
            "    █",
            " ███ ",
        ],

        '!' => [
            "  █  ", "  █  ", "  █  ", "  █  ", "  █  ", "     ", "  █  ",
        ],

        '?' => [
            " ███ ",
            "█   █",
            "    █",
            "   █ ",
            "  █  ",
            "     ",
            "  █  ",
        ],

        '.' => [
            "     ", "     ", "     ", "     ", "     ", "  █  ", "  █  ",
        ],

        ',' => [
            "     ", "     ", "     ", "     ", "     ", "  █  ", " █   ",
        ],

        '-' => [
            "     ",
            "     ",
            "     ",
            "█████",
            "     ",
            "     ",
            "     ",
        ],

        '\'' => [
            "  █  ", "  █  ", "     ", "     ", "     ", "     ", "     ",
        ],

        '"' => [
            " █ █ ",
            " █ █ ",
            "     ",
            "     ",
            "     ",
            "     ",
            "     ",
        ],

        '♪' => [
            "    █",
            "    █",
            "    █",
            "    █",
            "  ███",
            " █ █ ",
            "█  █ ",
        ],

        ' ' => [
            "     ", "     ", "     ", "     ", "     ", "     ", "     ",
        ],

        _ => [
            "     ",
            "     ",
            "     ",
            " ███ ",
            "     ",
            "     ",
            "     ",
        ],
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
    fn text_scales_and_wraps() {
        assert_eq!(word_lines("HELLO", 44, 10, false).len(), 10);
        assert_eq!(word_lines("HELLO", 29, 7, false).len(), 7);
        assert_eq!(word_lines("東京音楽", 4, 2, false), ["東京", "音楽"]);
        assert_eq!(word_lines("เพลง", 20, 7, true), ["เพลง"]);
        assert_eq!(fit("e\u{301}中x", 3), "e\u{301}…");
    }
}
