use crossterm::style::Color;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub primary: Color,
    pub secondary: Color,
    pub text: Color,
    pub muted: Color,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            primary: Color::Cyan,
            secondary: Color::DarkCyan,
            text: Color::Reset,
            muted: Color::DarkGrey,
        }
    }
}

#[derive(Deserialize)]
struct Matugen {
    primary: String,
    secondary: Option<String>,
    #[serde(alias = "on_surface")]
    text: Option<String>,
    #[serde(alias = "on_surface_variant")]
    subtext: Option<String>,
    outline: Option<String>,
}

fn rgb(value: &str) -> Option<Color> {
    let hex = value.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(Color::Rgb {
        r: (n >> 16) as u8,
        g: (n >> 8) as u8,
        b: n as u8,
    })
}

fn parse(json: &[u8]) -> Option<Palette> {
    let colors: Matugen = serde_json::from_slice(json).ok()?;
    let primary = rgb(&colors.primary)?;
    let secondary = colors.secondary.as_deref().and_then(rgb).unwrap_or(primary);
    Some(Palette {
        primary,
        secondary,
        text: colors.text.as_deref().and_then(rgb).unwrap_or(Color::Reset),
        muted: colors
            .subtext
            .as_deref()
            .and_then(rgb)
            .or_else(|| colors.outline.as_deref().and_then(rgb))
            .unwrap_or(secondary),
    })
}

fn palette_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("LYRITEMPO_COLORS").filter(|p| !p.is_empty()) {
        return Some(path.into());
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".cache")))?;
    Some(cache.join("quickshell-colors.json"))
}

pub struct Theme {
    path: Option<PathBuf>,
    colors: Palette,
    next_check: Instant,
}

impl Theme {
    pub fn new() -> Self {
        Self {
            path: palette_path(),
            colors: Palette::default(),
            next_check: Instant::now(),
        }
    }

    pub fn colors(&mut self) -> Palette {
        let now = Instant::now();
        if now >= self.next_check {
            self.next_check = now + Duration::from_secs(1);
            // Matugen can briefly truncate the file while regenerating it.
            // Keep the last usable palette until the new one is complete.
            if let Some(path) = &self.path
                && let Ok(bytes) = std::fs::read(path)
                && let Some(colors) = parse(&bytes)
            {
                self.colors = colors;
            }
        }
        self.colors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_matugen_roles() {
        let palette = parse(br##"{"primary":"#A1b2c3","text":"#ffffee","secondary":"#ecabcd","subtext":"#ababab","background":"#000000"}"##).unwrap();
        assert_eq!(
            palette.primary,
            Color::Rgb {
                r: 161,
                g: 178,
                b: 195
            }
        );
        assert_eq!(palette.text, rgb("#ffffee").unwrap());
        assert_eq!(palette.secondary, rgb("#ecabcd").unwrap());
        assert_eq!(palette.muted, rgb("#ababab").unwrap());
    }

    #[test]
    fn handles_missing_or_invalid_roles() {
        assert!(parse(b"{").is_none());
        assert!(parse(br##"{"primary":"#foobar"}"##).is_none());
        assert!(parse(br##"{"primary":"#123"}"##).is_none());
        let palette = parse(br##"{"primary":"#000102","on_surface":"#FFffFF"}"##).unwrap();
        assert_eq!(palette.secondary, palette.primary);
        assert_eq!(
            palette.text,
            Color::Rgb {
                r: 255,
                g: 255,
                b: 255
            }
        );
    }
}
