use std::time::Duration;

use serde::Deserialize;

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration: Option<Duration>,
}

#[derive(Debug, Clone)]
pub struct Word {
    pub text: String,
    pub start: Duration,
    pub end: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricsSource {
    LyricsFileWord,
    LyricsFileLine,
    SyncedLrc,
}

impl LyricsSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LyricsFileWord => "lyricsfile-word",
            Self::LyricsFileLine => "lyricsfile-line",
            Self::SyncedLrc => "synced-lrc",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Lyrics {
    pub words: Vec<Word>,
    pub source: LyricsSource,
}

impl Lyrics {
    pub fn word_at_with_timing(&self, position: Duration) -> Option<(&str, Duration)> {
        if self.words.is_empty() {
            return None;
        }

        let index = self.words.partition_point(|word| word.start <= position);

        if index == 0 {
            return None;
        }

        let word = &self.words[index - 1];

        /*
         * If the source provides an explicit end timestamp,
         * respect it.
         *
         * This prevents a word from remaining active after
         * its actual timing window has ended.
         */
        if word.end.is_some_and(|end| position >= end) {
            return None;
        }

        Some((word.text.as_str(), word.start))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibResponse {
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    synced_lyrics: Option<String>,
    #[serde(alias = "lyricsfile")]
    lyrics_file: Option<String>,
}

impl LrcLibResponse {
    fn timed(&self) -> Option<Lyrics> {
        self.lyrics_file
            .as_deref()
            .and_then(parse_lyricsfile_yaml)
            .or_else(|| self.synced_lyrics.as_deref().and_then(parse_lrc))
    }
}

#[derive(Debug, Deserialize)]
struct LyricsFile {
    lines: Vec<LyricsFileLine>,
}

#[derive(Debug, Deserialize)]
struct LyricsFileLine {
    text: Option<String>,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
    words: Option<Vec<LyricsFileWord>>,
}

#[derive(Debug, Deserialize)]
struct LyricsFileWord {
    text: Option<String>,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
}

pub fn fetch(track: &Track) -> Result<Option<Lyrics>, Box<dyn std::error::Error>> {
    let request = |url: &str| {
        ureq::get(url)
            .header(
                "User-Agent",
                concat!("LyriTempo/", env!("CARGO_PKG_VERSION")),
            )
            .query("track_name", &track.title)
            .query("artist_name", &track.artist)
            .config()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
    };
    if let (Some(album), Some(duration)) = (&track.album, track.duration) {
        let exact = request("https://lrclib.net/api/get")
            .query("album_name", album)
            .query("duration", duration.as_secs_f64().to_string())
            .call();
        match exact {
            Ok(mut response) => {
                let data: LrcLibResponse = response.body_mut().read_json()?;
                if let Some(lyrics) = data.timed() {
                    return Ok(Some(lyrics));
                }
            }
            Err(ureq::Error::StatusCode(404)) => (),
            Err(e) => return Err(e.into()),
        }
    }
    // Browser sessions often omit the album or report the channel name instead.
    let results: Vec<LrcLibResponse> = request("https://lrclib.net/api/search")
        .call()?
        .body_mut()
        .read_json()?;
    Ok(best_match(track, results))
}

fn best_match(track: &Track, mut results: Vec<LrcLibResponse>) -> Option<Lyrics> {
    let normalize = |s: &str| {
        s.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    let title = normalize(&track.title);
    let artist = normalize(&track.artist);
    let distance = |r: &LrcLibResponse| match (track.duration, r.duration) {
        (Some(a), Some(b)) => (a.as_secs_f64() - b).abs(),
        _ => 0.,
    };
    results.retain(|r| {
        r.track_name.as_deref().map(&normalize).as_ref() == Some(&title)
            && r.artist_name.as_deref().map(&normalize).as_ref() == Some(&artist)
            && distance(r) <= 8.
    });
    results.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    results.iter().find_map(LrcLibResponse::timed)
}

fn parse_lyricsfile_yaml(text: &str) -> Option<Lyrics> {
    let file: LyricsFile = serde_yaml::from_str(text).ok()?;
    let mut words = Vec::new();
    let mut lines = Vec::new();
    for line in file.lines {
        let before = words.len();
        let end = line.end_ms.map(Duration::from_millis);
        for word in line.words.into_iter().flatten() {
            let (Some(text), Some(start)) = (word.text, word.start_ms) else {
                continue;
            };
            let text = crate::media::clean(&text);
            if text.is_empty() {
                continue;
            }
            let start = Duration::from_millis(start);
            words.push(Word {
                text,
                start,
                end: word
                    .end_ms
                    .map(Duration::from_millis)
                    .filter(|e| *e > start),
            });
        }
        if words.len() > before {
            let last = words.last_mut().unwrap();
            if last.end.is_none() {
                last.end = end.filter(|e| *e > last.start);
            }
            // This boundary also limits any preceding line without an end.
            lines.push(TimedLine {
                start: words[before].start,
                end,
                text: String::new(),
            });
        } else if let (Some(text), Some(start)) = (line.text, line.start_ms) {
            lines.push(TimedLine {
                start: Duration::from_millis(start),
                end,
                text,
            });
        }
    }
    let source = if words.is_empty() {
        LyricsSource::LyricsFileLine
    } else {
        LyricsSource::LyricsFileWord
    };
    lines.sort_by_key(|l| l.start);
    words.extend(estimate_adaptive_timing(&lines));
    words.sort_by_key(|w| w.start);
    for i in 0..words.len() {
        if words[i].end.is_none() {
            words[i].end = words.get(i + 1).map(|w| w.start).or_else(|| {
                (!note_cue(&words[i].text))
                    .then(|| words[i].start.saturating_add(Duration::from_secs(2)))
            });
        }
    }
    (!words.is_empty()).then_some(Lyrics { words, source })
}

#[derive(Debug, Clone)]
struct TimedLine {
    start: Duration,
    end: Option<Duration>,
    text: String,
}

// Treat enhanced word markers as small timed lines. This also preserves
// ordinary lines in mixed files and silent boundaries such as [01:23.00].
pub fn parse_lrc(text: &str) -> Option<Lyrics> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw.trim();
        if let Some(value) = rest
            .strip_prefix("[offset:")
            .and_then(|v| v.strip_suffix(']'))
        {
            offset = value.trim().parse::<i64>().unwrap_or(0);
            continue;
        }
        let mut stamps = Vec::new();
        while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
            let Some(time) = parse_timestamp(tag) else {
                break;
            };
            stamps.push(time);
            rest = tail;
        }
        let mut segment = String::new();
        while let Some((prefix, tail)) = rest.split_once('<') {
            let Some((tag, after)) = tail.split_once('>') else {
                break;
            };
            segment.push_str(prefix);
            if let Some(time) = parse_timestamp(tag) {
                if !segment.trim().is_empty() {
                    for start in &stamps {
                        lines.push(TimedLine {
                            start: *start,
                            end: Some(time),
                            text: segment.trim().into(),
                        });
                    }
                }
                segment.clear();
                stamps = vec![time];
            } else {
                segment.push_str(&format!("<{tag}>"));
            }
            rest = after;
        }
        segment.push_str(rest);
        for start in stamps {
            lines.push(TimedLine {
                start,
                end: None,
                text: segment.trim().into(),
            });
        }
    }
    lines.sort_by_key(|line| line.start);
    lines.dedup_by(|a, b| a.start == b.start && a.text == b.text);
    let mut words = estimate_adaptive_timing(&lines);
    for word in &mut words {
        word.start = crate::clock::lookup(word.start, offset.saturating_neg());
        word.end = word
            .end
            .map(|end| crate::clock::lookup(end, offset.saturating_neg()));
    }
    (!words.is_empty()).then_some(Lyrics {
        words,
        source: LyricsSource::SyncedLrc,
    })
}

fn estimate_adaptive_timing(lines: &[TimedLine]) -> Vec<Word> {
    let mut words = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let text = crate::media::clean(&line.text);
        if text.is_empty() {
            continue;
        }
        let next = lines
            .get(index + 1)
            .map(|l| l.start)
            .filter(|t| *t > line.start);
        let explicit = line.end.filter(|e| *e > line.start);
        // An instrumental cue spans its timed interval, even when the next
        // lyric is many seconds away. Keep a group of notes together.
        if note_cue(&text) {
            words.push(Word {
                text,
                start: line.start,
                end: explicit.or(next),
            });
            continue;
        }
        let tokens = split_words(&text);
        let limit = Duration::from_millis(2500 * tokens.len() as u64);
        let duration = explicit
            .map(|e| e - line.start)
            .or_else(|| next.map(|e| (e - line.start).min(limit)));
        let allocations = allocate_word_timing(&tokens, duration);
        let mut start = line.start;
        for (i, (word, step)) in tokens.iter().zip(allocations).enumerate() {
            let end = if i + 1 == tokens.len() {
                duration
                    .map(|d| line.start.saturating_add(d))
                    .unwrap_or_else(|| start.saturating_add(Duration::from_secs(2)))
            } else {
                start.saturating_add(step)
            };
            words.push(Word {
                text: word.text.clone(),
                start,
                end: Some(end),
            });
            start = end;
        }
    }
    words.sort_by_key(|word| word.start);
    words
}

// Word weighting
// ------------------------------------------------------------

#[derive(Debug, Clone)]
struct LyricWord {
    text: String,
    weight: f64,
}

fn note_cue(text: &str) -> bool {
    let mut found = false;
    for c in text.chars() {
        match c {
            '♩' | '♪' | '♫' | '♬' | '🎵' | '🎶' | '𝅘'..='𝅘𝅥𝅲' => found = true,
            ' ' | '\u{fe0e}' | '\u{fe0f}' => {}
            _ => return false,
        }
    }
    found
}

fn split_words(text: &str) -> Vec<LyricWord> {
    text.split_whitespace()
        .filter(|word| !word.is_empty())
        .map(|word| LyricWord {
            text: word.to_string(),
            weight: word_weight(word),
        })
        .collect()
}

fn word_weight(word: &str) -> f64 {
    let chars = word.chars().filter(|c| c.is_alphanumeric()).count();

    let base = match chars {
        0 => 0.5,
        1 => 0.65,
        2 => 0.80,
        3 => 0.95,
        4 => 1.05,
        5 => 1.15,
        6 => 1.25,
        7 => 1.35,
        8 => 1.45,
        9 => 1.55,
        10 => 1.65,
        _ => 1.65 + ((chars - 10) as f64 * 0.08),
    };

    let punctuation = if word.ends_with('.') || word.ends_with('!') || word.ends_with('?') {
        0.35
    } else if word.ends_with(',') || word.ends_with(';') || word.ends_with(':') {
        0.18
    } else {
        0.0
    };

    base + punctuation
}

fn allocate_word_timing(
    words: &[LyricWord],
    available_duration: Option<Duration>,
) -> Vec<Duration> {
    if words.is_empty() {
        return Vec::new();
    }

    let duration = match available_duration {
        Some(duration) if duration > Duration::ZERO => duration,
        _ => return fallback_word_durations(words),
    };

    let total_weight: f64 = words.iter().map(|word| word.weight).sum();

    if total_weight <= 0.0 {
        return fallback_word_durations(words);
    }

    let reserve = if duration >= Duration::from_millis(500) {
        Duration::from_millis(40)
    } else {
        Duration::ZERO
    };

    let usable = duration.saturating_sub(reserve);
    let usable_seconds = usable.as_secs_f64();

    let mut result = Vec::with_capacity(words.len());

    for word in words {
        let fraction = word.weight / total_weight;
        let seconds = usable_seconds * fraction;

        result.push(Duration::from_secs_f64(seconds.max(0.001)));
    }

    let current_total = result
        .iter()
        .copied()
        .fold(Duration::ZERO, |a, b| a.saturating_add(b));

    if let Some(last) = result.last_mut() {
        if current_total < usable {
            *last = last.saturating_add(usable - current_total);
        } else if current_total > usable {
            *last = last.saturating_sub(current_total - usable);
        }
    }

    result
}

fn fallback_word_durations(words: &[LyricWord]) -> Vec<Duration> {
    words
        .iter()
        .map(|word| {
            let milliseconds = 220.0 * word.weight;

            Duration::from_millis(milliseconds.round().clamp(120.0, 700.0) as u64)
        })
        .collect()
}

// ------------------------------------------------------------
// Timestamp parser
// ------------------------------------------------------------

fn parse_timestamp(text: &str) -> Option<Duration> {
    let text = text.trim();

    if text.is_empty() {
        return None;
    }

    if let Some((minutes, seconds)) = text.split_once(':') {
        let minutes: u64 = minutes.parse().ok()?;
        let seconds: f64 = seconds.parse().ok()?;

        if !seconds.is_finite() || seconds < 0.0 {
            return None;
        }

        let total = minutes as f64 * 60.0 + seconds;

        return Duration::try_from_secs_f64(total).ok();
    }

    let seconds: f64 = text.parse().ok()?;

    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }

    Duration::try_from_secs_f64(seconds).ok()
}

// ------------------------------------------------------------
// Tests
// ------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: u64, end: Option<u64>) -> Word {
        Word {
            text: text.to_string(),
            start: Duration::from_millis(start),
            end: end.map(Duration::from_millis),
        }
    }

    #[test]
    fn music_notes_follow_their_own_timestamps() {
        let l = parse_lrc("[00:01]♪ ♫\n[00:15]\n[00:18]sing 🎵\n[00:20]🎶").unwrap();
        let at = |s| {
            l.word_at_with_timing(Duration::from_secs(s))
                .map(|(t, _)| t)
        };
        assert_eq!(at(0), None);
        assert_eq!(at(1), Some("♪ ♫"));
        assert_eq!(at(14), Some("♪ ♫"));
        assert_eq!(at(15), None);
        assert_eq!(at(18), Some("sing"));
        assert_eq!(l.words[2].text, "🎵");
        assert_eq!(at(25), Some("🎶"));
        let explicit = parse_lrc("[00:00]<00:01>♬<00:03>\n[00:10]Hello").unwrap();
        assert_eq!(explicit.words[0].end, Some(Duration::from_secs(3)));
        let yaml =
            parse_lyricsfile_yaml("lines:\n  - words:\n      - text: ♪\n        start_ms: 500")
                .unwrap();
        assert_eq!(yaml.words[0].end, None);
    }

    #[test]
    fn parses_timestamp() {
        let value = parse_timestamp("01:23.456").unwrap();

        assert_eq!(value, Duration::from_millis(83_456));
    }

    #[test]
    fn parses_seconds_timestamp() {
        let value = parse_timestamp("12.500").unwrap();

        assert_eq!(value, Duration::from_millis(12_500));
    }

    #[test]
    fn parses_lyricsfile_word_timing() {
        let lyrics = parse_lyricsfile_yaml(
            r#"
version: "1.0"
metadata:
  title: "Test"
  artist: "Artist"
  duration_ms: 10000
lines:
  - text: "Hello world"
    start_ms: 1000
    end_ms: 2000
    words:
      - text: "Hello "
        start_ms: 1000
        end_ms: 1450
      - text: "world"
        start_ms: 1450
        end_ms: 2000
"#,
        )
        .unwrap();

        assert_eq!(lyrics.words.len(), 2);
        assert_eq!(lyrics.source, LyricsSource::LyricsFileWord);

        assert_eq!(lyrics.words[0].text, "Hello");
        assert_eq!(lyrics.words[0].start, Duration::from_millis(1000));
        assert_eq!(lyrics.words[0].end, Some(Duration::from_millis(1450)));

        assert_eq!(lyrics.words[1].text, "world");
        assert_eq!(lyrics.words[1].start, Duration::from_millis(1450));
        assert_eq!(lyrics.words[1].end, Some(Duration::from_millis(2000)));
    }

    #[test]
    fn infers_missing_word_end_from_next_word() {
        let lyrics = parse_lyricsfile_yaml(
            r#"
lines:
  - text: "one two"
    start_ms: 1000
    end_ms: 3000
    words:
      - text: "one"
        start_ms: 1000
      - text: "two"
        start_ms: 2000
        end_ms: 3000
"#,
        )
        .unwrap();

        assert_eq!(lyrics.words[0].end, Some(Duration::from_millis(2000)));
        assert_eq!(lyrics.words[1].end, Some(Duration::from_millis(3000)));
    }

    #[test]
    fn parses_lyricsfile_line_timing() {
        let lyrics = parse_lyricsfile_yaml(
            r#"
version: "1.0"
lines:
  - text: "Hello world"
    start_ms: 1000
    end_ms: 3000
"#,
        )
        .unwrap();

        assert_eq!(lyrics.source, LyricsSource::LyricsFileLine);
        assert_eq!(lyrics.words.len(), 2);
        assert_eq!(lyrics.words[0].text, "Hello");
        assert_eq!(lyrics.words[0].start, Duration::from_millis(1000));
        assert!(lyrics.words[1].start > lyrics.words[0].start);

        assert_eq!(lyrics.words[1].end, Some(Duration::from_millis(3000)));
    }

    #[test]
    fn ignores_plain_lyricsfile() {
        let lyrics = parse_lyricsfile_yaml(
            r#"
version: "1.0"
metadata:
  title: "Test"
  artist: "Artist"
lines: []
plain: |
  Hello world
  This has no timing
"#,
        );

        assert!(lyrics.is_none());
    }

    #[test]
    fn parses_enhanced_lrc() {
        let lyrics = parse_lrc("[00:01.000]<00:01.000>Hello <00:01.500>world").unwrap();

        assert_eq!(lyrics.source, LyricsSource::SyncedLrc);
        assert_eq!(lyrics.words.len(), 2);

        assert_eq!(lyrics.words[0].text, "Hello");
        assert_eq!(lyrics.words[1].text, "world");

        assert_eq!(lyrics.words[0].start, Duration::from_secs(1));
        assert_eq!(lyrics.words[1].start, Duration::from_millis(1500));

        assert!(lyrics.words[0].end.is_some());
    }

    #[test]
    fn parses_line_lrc() {
        let lyrics = parse_lrc(
            "[00:10.000]hello world\n\
             [00:12.000]this is another line",
        )
        .unwrap();

        assert_eq!(lyrics.source, LyricsSource::SyncedLrc);
        assert_eq!(lyrics.words.len(), 6);

        assert_eq!(lyrics.words[0].text, "hello");
        assert_eq!(lyrics.words[2].text, "this");
    }

    #[test]
    fn parses_multiple_lrc_timestamps() {
        let lyrics = parse_lrc("[00:10.000][00:20.000]same text").unwrap();

        assert_eq!(lyrics.words.len(), 4);

        assert_eq!(lyrics.words[0].text, "same");
        assert_eq!(lyrics.words[1].text, "text");
        assert_eq!(lyrics.words[2].text, "same");
        assert_eq!(lyrics.words[3].text, "text");

        assert_eq!(lyrics.words[0].start, Duration::from_secs(10));
        assert_eq!(lyrics.words[2].start, Duration::from_secs(20));
    }

    #[test]
    fn slow_line_gets_more_time() {
        let lyrics = parse_lrc(
            "[00:10.000]I really don't know\n\
             [00:20.000]next line",
        )
        .unwrap();

        assert_eq!(lyrics.words.len(), 6);

        assert!(lyrics.words[3].start > Duration::from_secs(15));
        assert!(lyrics.words[4].start > lyrics.words[3].start);
    }

    #[test]
    fn explicit_line_end_is_used() {
        let lyrics = parse_lyricsfile_yaml(
            r#"
lines:
  - text: "one two three"
    start_ms: 1000
    end_ms: 7000
"#,
        )
        .unwrap();

        assert_eq!(lyrics.source, LyricsSource::LyricsFileLine);
        assert_eq!(lyrics.words.len(), 3);

        assert!(lyrics.words[1].start > lyrics.words[0].start);
        assert!(lyrics.words[2].start > lyrics.words[1].start);
        assert!(lyrics.words[2].start < Duration::from_secs(7));

        assert_eq!(lyrics.words[2].end, Some(Duration::from_secs(7)));
    }

    #[test]
    fn word_lookup_works() {
        let lyrics = Lyrics {
            words: vec![
                word("one", 1000, Some(2000)),
                word("two", 2000, Some(3000)),
                word("three", 3000, Some(4000)),
            ],
            source: LyricsSource::LyricsFileWord,
        };

        assert_eq!(lyrics.word_at_with_timing(Duration::from_millis(500)), None);

        assert_eq!(
            lyrics
                .word_at_with_timing(Duration::from_millis(1500))
                .map(|(text, _)| text),
            Some("one")
        );

        assert_eq!(
            lyrics
                .word_at_with_timing(Duration::from_millis(2500))
                .map(|(text, _)| text),
            Some("two")
        );

        assert_eq!(
            lyrics
                .word_at_with_timing(Duration::from_millis(3500))
                .map(|(text, _)| text),
            Some("three")
        );
    }

    #[test]
    fn word_lookup_respects_explicit_end() {
        let lyrics = Lyrics {
            words: vec![word("one", 1000, Some(1500)), word("two", 2000, Some(2500))],
            source: LyricsSource::LyricsFileWord,
        };

        assert_eq!(
            lyrics
                .word_at_with_timing(Duration::from_millis(1200))
                .map(|(text, _)| text),
            Some("one")
        );

        /*
         * There is a gap between "one" and "two".
         * The previous word must not remain visible in that gap.
         */
        assert_eq!(
            lyrics.word_at_with_timing(Duration::from_millis(1700)),
            None
        );

        assert_eq!(
            lyrics
                .word_at_with_timing(Duration::from_millis(2200))
                .map(|(text, _)| text),
            Some("two")
        );
    }

    #[test]
    fn word_lookup_at_exact_end_returns_none() {
        let lyrics = Lyrics {
            words: vec![word("one", 1000, Some(2000)), word("two", 2200, Some(3000))],
            source: LyricsSource::LyricsFileWord,
        };

        assert_eq!(
            lyrics
                .word_at_with_timing(Duration::from_millis(1999))
                .map(|(text, _)| text),
            Some("one")
        );

        assert_eq!(
            lyrics.word_at_with_timing(Duration::from_millis(2000)),
            None
        );
    }
    #[test]
    fn preserves_mixed_timing_and_blanks() {
        let l = parse_lrc(
            "[offset:+100]\n[00:01]one <00:02>two<00:03>\n[00:04]three four\n[00:06]\n[00:12]five",
        )
        .unwrap();
        assert_eq!(l.words.len(), 5);
        assert_eq!(l.words[0].start, Duration::from_millis(900));
        assert_eq!(l.words[1].end, Some(Duration::from_millis(2900)));
        assert_eq!(l.word_at_with_timing(Duration::from_secs(3)), None);
        assert_eq!(l.words[2].text, "three");
        assert_eq!(l.word_at_with_timing(Duration::from_secs(7)), None);
        assert_eq!(l.word_at_with_timing(Duration::from_secs(15)), None);
    }

    #[test]
    fn interpolates_between_enhanced_markers() {
        let l = parse_lrc("[00:00]<00:00>one two<00:04>three").unwrap();
        assert_eq!(l.words[1].start, Duration::from_millis(1980));
        assert_eq!(l.words[1].end, Some(Duration::from_secs(4)));
    }

    #[test]
    fn retains_untagged_words_in_mixed_yaml() {
        let l = parse_lyricsfile_yaml("lines:\n  - text: one two\n    start_ms: 0\n  - words:\n      - text: three\n        start_ms: 2000\n    end_ms: 3000").unwrap();
        assert_eq!(l.words.len(), 3);
        assert_eq!(l.words[1].end, Some(Duration::from_secs(2)));
        assert_eq!(l.words[2].end, Some(Duration::from_secs(3)));
    }

    #[test]
    fn search_rejects_wrong_tracks_and_prefers_closest_duration() {
        let track = Track {
            title: "Home".into(),
            artist: "Band".into(),
            duration: Some(Duration::from_secs(180)),
            album: None,
        };
        let results = serde_json::from_str(r#"[
            {"trackName":"Home","artistName":"Other","duration":180,"syncedLyrics":"[00:01]wrong"},
            {"trackName":"Home","artistName":"Band","duration":185,"syncedLyrics":"[00:01]alternate"},
            {"trackName":"HOME","artistName":"Band","duration":181,"syncedLyrics":"[00:01]match"}
        ]"#).unwrap();
        assert_eq!(best_match(&track, results).unwrap().words[0].text, "match");
        assert!(parse_timestamp("1e100").is_none());
    }
}
