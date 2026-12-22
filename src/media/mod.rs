use crate::lyrics::Track;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Backend;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::Backend;
#[cfg(any(windows, test))]
mod windows;
#[cfg(windows)]
pub use windows::Backend;

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub track: Track,
    pub playing: bool,
    pub rate: f64,
    pub position: Option<Duration>,
    pub sampled_at: Instant,
}

pub fn select(sessions: Vec<Session>, filter: &str, previous: Option<&str>) -> Option<Session> {
    let filter = filter.to_lowercase();
    sessions
        .into_iter()
        .filter(|s| {
            s.name.to_lowercase().contains(&filter) || s.id.to_lowercase().contains(&filter)
        })
        .max_by_key(|s| {
            (
                s.playing,
                Some(s.id.as_str()) == previous,
                s.position.is_some(),
            )
        })
}

pub fn clean(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(char::is_control, "")
}

// Browsers sometimes put both fields in the title or append channel branding.
fn track(title: &str, artist: &str, album: &str, duration: Option<Duration>) -> Option<Track> {
    let mut title = clean(title);
    let mut artist = clean(artist);
    if artist.is_empty() {
        let (a, t) = title
            .split_once(" - ")
            .or_else(|| title.split_once(" – "))?;
        artist = a.trim().to_owned();
        title = t.trim().to_owned();
    }
    if let Some(a) = artist.strip_suffix(" - Topic") {
        artist = a.trim().to_owned();
    }
    if let Some(t) = title.strip_prefix(&format!("{artist} - ")) {
        title = t.trim().to_owned();
    }
    for suffix in [
        " (official music video)",
        " (official video)",
        " (official audio)",
        " [official audio]",
        " (lyrics)",
        " (lyric video)",
    ] {
        if title.to_ascii_lowercase().ends_with(suffix) {
            title.truncate(title.len() - suffix.len());
        }
    }
    let album = clean(album);
    if title.is_empty() || artist.is_empty() {
        return None;
    }
    Some(Track {
        title,
        artist,
        album: (!album.is_empty()).then_some(album),
        duration: duration.filter(|d| !d.is_zero() && d.as_secs() < 86400),
    })
}

#[cfg(any(target_os = "macos", windows, test))]
fn seconds(value: Option<f64>) -> Option<Duration> {
    value.and_then(|n| Duration::try_from_secs_f64(n).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn session(id: &str, playing: bool) -> Session {
        Session {
            id: id.into(),
            name: id.into(),
            playing,
            track: track("Artist - Title", "", "", None).unwrap(),
            rate: 1.,
            position: None,
            sampled_at: Instant::now(),
        }
    }
    #[test]
    fn follows_active_player_and_respects_pin() {
        let players = vec![
            session("Spotify", false),
            session("Liner", true),
            session("Riff", true),
        ];
        assert_eq!(
            select(players.clone(), "", Some("Spotify")).unwrap().id,
            "Riff"
        );
        assert_eq!(
            select(players.clone(), "", Some("Liner")).unwrap().id,
            "Liner"
        );
        assert_eq!(select(players.clone(), "spot", None).unwrap().id, "Spotify");
        assert!(select(players, "absent", None).is_none());
    }
    #[test]
    fn browser_metadata() {
        let t = track("Band - 曲 (Official Audio)", "Band - Topic", "", None).unwrap();
        assert_eq!((t.artist.as_str(), t.title.as_str()), ("Band", "曲"));
        assert!(track("No artist", "", "", None).is_none());
        assert_eq!(clean("a\n\u{1b}b"), "a b");
    }
}
