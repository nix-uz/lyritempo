use super::*;
use std::process::Command;

pub struct Backend;

impl Backend {
    pub fn new() -> Result<Self, String> {
        Ok(Self)
    }

    pub fn sessions(&mut self) -> Result<Vec<Session>, String> {
        let result = Command::new("nowplaying-cli")
            .args([
                "get",
                "title",
                "artist",
                "album",
                "duration",
                "elapsedTime",
                "playbackRate",
            ])
            .output()
            .map_err(|e| format!("Install nowplaying-cli with Homebrew ({e})"))?;
        if !result.status.success() {
            return Err("nowplaying-cli failed to read Now Playing".into());
        }
        Ok(parse(&String::from_utf8_lossy(&result.stdout))
            .into_iter()
            .collect())
    }
}

fn parse(output: &str) -> Option<Session> {
    let mut fields = output.lines().map(|value| match value.trim() {
        "null" | "(null)" | "nil" => "",
        s => s,
    });
    let track = track(
        fields.next()?,
        fields.next()?,
        fields.next()?,
        seconds(fields.next()?.parse().ok()),
    )?;
    let position = seconds(fields.next()?.parse().ok());
    let rate = fields.next()?.parse().unwrap_or(1.);
    Some(Session {
        id: "nowplaying".into(),
        name: "Now Playing".into(),
        track,
        playing: rate > 0.,
        rate,
        position,
        sampled_at: Instant::now(),
    })
}

#[test]
fn reads_now_playing() {
    let s = parse("曲\nArtist\nnull\n110.5\n10.2\n0\n").unwrap();
    assert_eq!(s.position, Some(Duration::from_millis(10200)));
    assert!(!s.playing);
    assert_eq!(s.track.album, None);
    assert!(parse("null\nnull\nnull\nnull\nnull\nnull\n").is_none());
    let _ = (Backend::new, Backend::sessions);
}
