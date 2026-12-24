//! Shape whole words with the desktop's text engine before reducing them to
//! terminal cells. One half block is approximately square in a typical font.
use std::ffi::{CString, c_char, c_int};

use unicode_segmentation::UnicodeSegmentation;

unsafe extern "C" {
    fn lyri_raster(
        text: *const c_char,
        pixels: *mut u8,
        width: c_int,
        height: c_int,
        baseline: *mut c_int,
    ) -> c_int;
}

pub const MAX_ROWS: usize = 12;

// The 64 px native font gets 56 pixels above the baseline and 16 below.
// Express the result in half cells so both drawing modes share the same origin.
pub fn baseline(rows: usize) -> usize {
    (rows * 2 * 56 + 36) / 72
}

struct Mask {
    pixels: Vec<u8>,
    stride: usize,
    origin: usize,
    width: usize,
    height: usize,
    // Distance from the cropped top to the baseline. Some marks sit entirely below it.
    baseline: i32,
}

impl Mask {
    fn shape(word: &str) -> Option<Self> {
        if word.is_empty() || word.len() > 1024 {
            return None;
        }
        let stride = (word.chars().count() * 96 + 128).min(8192);
        let rows = 160;
        let mut pixels = vec![0; stride * rows];
        let text = CString::new(word).ok()?;
        let mut baseline = 0;
        // SAFETY: text is terminated and valid for this synchronous call.
        // The native engines write only to the supplied stride × rows buffer and baseline.
        // The stride is a multiple of four, as required by Cairo's A8 format.
        if unsafe {
            lyri_raster(
                text.as_ptr(),
                pixels.as_mut_ptr(),
                stride as c_int,
                rows as c_int,
                &mut baseline,
            )
        } == 0
        {
            return None;
        }
        // All engines use a different baseline. Measure the actual ink,
        // including any accents above and below the base characters.
        let mut left = stride;
        let mut right = 0;
        let mut top = rows;
        let mut bottom = 0;
        for (y, row) in pixels.chunks_exact(stride).enumerate() {
            if let Some(x) = row.iter().position(|&v| v >= 32) {
                left = left.min(x);
                right = right.max(row.iter().rposition(|&v| v >= 32).unwrap() + 1);
                top = top.min(y);
                bottom = y + 1;
            }
        }
        if right == 0 {
            return None;
        }
        Some(Self {
            pixels,
            stride,
            origin: top * stride + left,
            width: right - left,
            height: bottom - top,
            baseline: baseline - top as i32,
        })
    }

    fn filled(&self, x: usize, y: usize, width: usize, height: usize) -> bool {
        if y >= height {
            return false;
        }
        let left = x * self.width / width;
        let right = ((x + 1) * self.width / width).max(left + 1);
        let top = y * self.height / height;
        let bottom = ((y + 1) * self.height / height).max(top + 1);
        let mut ink = 0;
        for row in top..bottom {
            let offset = self.origin + row * self.stride;
            ink += self.pixels[offset + left..offset + right]
                .iter()
                .map(|&p| p as usize)
                .sum::<usize>();
        }
        ink >= 90 * (right - left) * (bottom - top)
    }

    fn draw(&self, columns: usize, rows: usize) -> Option<Vec<String>> {
        // All three backends use a 64 px font. Reserve the same space for
        // ascenders and descenders even when this word has neither.
        let rows = rows.min(MAX_ROWS);
        if rows < 3 || columns == 0 {
            return None;
        }
        let baseline = baseline(rows);
        let above = self.baseline.max(1) as f64;
        let below = (self.height as i32 - self.baseline).max(1) as f64;
        let scale = (rows as f64 * 2.0 / 72.0)
            .min(baseline as f64 / above)
            .min((rows * 2 - baseline) as f64 / below)
            .min(columns as f64 / self.width as f64);
        if scale * 64.0 < 5.0 {
            return None;
        }
        // Braille doubles the sampling resolution on both axes.
        let dense = scale * 48.0 < 12.0;
        let density = if dense { 2 } else { 1 };
        let zoom = scale * density as f64;
        let w = ((self.width as f64 * zoom).round() as usize).max(1);
        let top = (baseline * density) as i32 - (self.baseline as f64 * zoom).round() as i32;
        let bottom = (baseline * density) as i32
            + ((self.height as i32 - self.baseline) as f64 * zoom).round() as i32;
        let h = (bottom - top).max(1) as usize;
        let filled = |x, y| {
            let local_y = y as i32 - top;
            local_y >= 0 && self.filled(x, local_y as usize, w, h)
        };
        let mut lines = Vec::new();
        if dense {
            const DOTS: [(usize, usize); 8] = [
                (0, 0),
                (0, 1),
                (0, 2),
                (1, 0),
                (1, 1),
                (1, 2),
                (0, 3),
                (1, 3),
            ];
            for y in (0..rows * 4).step_by(4) {
                let mut line = String::new();
                for x in (0..w).step_by(2) {
                    let mut dots = 0;
                    for (bit, (dx, dy)) in DOTS.iter().enumerate() {
                        if x + dx < w && filled(x + dx, y + dy) {
                            dots |= 1 << bit;
                        }
                    }
                    line.push(if dots == 0 {
                        ' '
                    } else {
                        char::from_u32(0x2800 + dots).unwrap()
                    });
                }
                lines.push(line);
            }
        } else {
            for y in (0..rows * 2).step_by(2) {
                let line = (0..w)
                    .map(|x| match (filled(x, y), filled(x, y + 1)) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        _ => ' ',
                    })
                    .collect();
                lines.push(line);
            }
        }
        lines
            .iter()
            .any(|line| !line.trim().is_empty())
            .then_some(lines)
    }
}

pub fn large_word(word: &str, width: usize, height: usize) -> Option<Vec<String>> {
    if height < 3 || width < 5 {
        return None;
    }
    // Color emoji fonts may have no monochrome mask. Use the matching
    // text glyphs for enlarged notes and preserve the original in plain mode.
    let notes;
    let word = if word.contains(['🎵', '🎶']) {
        notes = word.replace('🎵', "♪").replace('🎶', "♫");
        notes.as_str()
    } else {
        word
    };
    let mask = Mask::shape(word)?;
    if height >= 9 && width * mask.height < 12 * mask.width {
        // Prefer spaces, keeping English words intact in mixed-language
        // lyrics. For unspaced text, allow breaks beside Thai or CJK clusters.
        let breaks = wrap_points(word);
        let mut best = None;
        let mut best_size = (width * mask.height / mask.width).div_ceil(2);
        for count in 2..=3.min(breaks.len()) {
            let available = (height + 1) / count - 1;
            if available <= best_size {
                break;
            }
            let mut lines = Vec::new();
            let mut smallest = available;
            for i in 0..count {
                let start = breaks[i * breaks.len() / count];
                let end = breaks
                    .get((i + 1) * breaks.len() / count)
                    .copied()
                    .unwrap_or(word.len());
                let Some(part) =
                    Mask::shape(word[start..end].trim()).and_then(|m| m.draw(width, available))
                else {
                    smallest = 0;
                    break;
                };
                let visible = part.iter().filter(|line| !line.trim().is_empty()).count();
                smallest = smallest.min(visible);
                if i != 0 {
                    lines.push(String::new());
                }
                lines.extend(part);
            }
            if smallest > best_size {
                best_size = smallest;
                best = Some(lines);
            }
        }
        if best.is_some() {
            return best;
        }
    }
    mask.draw(width, height)
}

fn wrap_points(word: &str) -> Vec<usize> {
    let mut points = vec![0];
    points.extend(
        word.match_indices(char::is_whitespace)
            .map(|(i, c)| i + c.len()),
    );
    if points.len() == 1 {
        let mut previous_breakable = false;
        for (i, cluster) in word.grapheme_indices(true) {
            let breakable = cluster
                .starts_with(|c| matches!(c, 'ก'..='๛' | 'ぁ'..='ヿ' | '㐀'..='鿿' | '가'..='힣'));
            if i > 0 && (previous_breakable || breakable) {
                points.push(i);
            }
            previous_breakable = breakable;
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn words_share_a_baseline_without_stretching_short_letters() {
        for rows in [7, 12] {
            let bounds = |word| {
                let lines = large_word(word, 100, rows).unwrap();
                assert_eq!(lines.len(), rows);
                let mut ink = lines
                    .iter()
                    .enumerate()
                    .filter(|(_, line)| !line.trim().is_empty())
                    .map(|(y, _)| y);
                (ink.next().unwrap(), ink.next_back().unwrap())
            };
            let (cap_top, cap_bottom) = bounds("H");
            let (lower_top, lower_bottom) = bounds("x");
            assert!(cap_top < lower_top);
            assert_eq!(cap_bottom, lower_bottom);
            assert!(bounds("p").1 > lower_bottom);
        }
    }

    #[test]
    fn wrap_keeps_english_words_and_combining_marks_together() {
        assert_eq!(wrap_points("Hello world"), [0, 6]);
        assert_eq!(wrap_points("Hello 東京"), [0, 6]);
        assert_eq!(wrap_points("Hello東京"), [0, 5, 8]);
        assert_eq!(
            wrap_points("คืนนี้Hello"),
            [0, "คื".len(), "คืน".len(), "คืนนี้".len()]
        );
        assert_eq!(wrap_points("don't"), [0]);
    }

    #[test]
    fn enlarged_music_notes() {
        for (emoji, symbol) in [("🎵", "♪"), ("🎶", "♫")] {
            let lines = large_word(emoji, 80, 12).unwrap();
            assert_eq!(lines, large_word(symbol, 80, 12).unwrap());
            assert!(lines.len() > 1);
        }
    }

    #[test]
    fn accented_text_renders_as_large_type() {
        for word in ["café", "e\u{301}té", "Привет", "Αθήνα"] {
            let lines = large_word(word, 100, 12).unwrap();
            assert!(lines.len() >= 6);
            assert!(lines.iter().all(|s| s.width() <= 100));
            assert!(lines.iter().any(|s| s.contains('█')));
        }
        assert_ne!(large_word("café", 80, 10), large_word("cafe", 80, 10));
    }

    #[test]
    #[ignore = "requires fonts for Thai, CJK, Arabic and Devanagari"]
    fn multilingual_fonts() {
        for word in ["คืนนี้", "東京", "안녕", "你好", "مرحبا", "नमस्ते"]
        {
            let block = large_word(word, 80, 12).unwrap();
            assert!(block.len() >= 6, "{word}");
            assert!(block.iter().any(|s| s.contains('█')), "{word}");
        }
        assert_ne!(large_word("นี", 80, 12), large_word("นี้", 80, 12));
        let wrapped = large_word("僕は今日も君を想っている", 80, 16).unwrap();
        assert!(wrapped.iter().any(String::is_empty));
        assert!(wrapped.len() <= 16 && wrapped.iter().all(|s| s.width() <= 80));
    }

    #[test]
    fn respects_terminal_bounds_and_input_limits() {
        let mask = Mask::shape("élégance").unwrap();
        for width in 1..120 {
            for height in [1, 3, 5, 9, 14] {
                if let Some(lines) = mask.draw(width, height) {
                    assert!(lines.len() <= height);
                    assert!(lines.iter().all(|s| s.width() <= width));
                }
            }
        }
        assert!(large_word("x\0y", 80, 12).is_none());
        assert!(large_word(&"a".repeat(1025), 80, 12).is_none());
        assert!(large_word("  ", 80, 12).is_none());
    }
}
