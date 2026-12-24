use super::*;
use mpris::{Metadata, PlaybackStatus, PlayerFinder};

pub struct Backend {
    finder: PlayerFinder,
    players: Vec<mpris::Player>,
    next_scan: Instant,
}

impl Backend {
    pub fn new() -> Result<Self, String> {
        let mut finder =
            PlayerFinder::new().map_err(|e| format!("Cannot connect to session D-Bus ({e})"))?;
        finder.set_player_timeout_ms(250);
        Ok(Self {
            finder,
            players: Vec::new(),
            next_scan: Instant::now(),
        })
    }

    pub fn sessions(&mut self) -> Result<Vec<Session>, String> {
        // Discovery queries identity and capabilities. Reuse those handles
        // between scans while continuing to poll playback more frequently.
        if Instant::now() >= self.next_scan {
            self.players = self
                .finder
                .iter_players()
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            self.next_scan = Instant::now() + Duration::from_secs(1);
        }
        Ok(self
            .players
            .iter()
            .filter_map(|player| {
                let playing = match player.get_playback_status().ok()? {
                    PlaybackStatus::Stopped => return None,
                    PlaybackStatus::Playing => true,
                    PlaybackStatus::Paused => false,
                };
                let track = from_metadata(&player.get_metadata().ok()?)?;
                let rate = player.get_playback_rate().unwrap_or(1.);
                let sent = Instant::now();
                let position = player.get_position().ok().filter(|d| d.as_secs() < 86400);
                // The position was sampled during the D-Bus round trip.
                let sampled_at = sent + sent.elapsed() / 2;
                Some(Session {
                    id: player.bus_name_trimmed().to_owned(),
                    name: clean(player.identity()),
                    track,
                    playing,
                    rate,
                    position,
                    sampled_at,
                })
            })
            .collect())
    }
}

fn from_metadata(meta: &Metadata) -> Option<Track> {
    let artist = meta
        .artists()
        .into_iter()
        .flatten()
        .chain(meta.album_artists().into_iter().flatten())
        .find(|s| !s.trim().is_empty())
        .or_else(|| meta.get("xesam:artist")?.as_str())
        .unwrap_or_default();
    track(
        meta.title()?,
        artist,
        meta.album_name().unwrap_or_default(),
        meta.length(),
    )
}

#[test]
fn reads_mpris_metadata() {
    use mpris::MetadataValue as V;
    let meta = Metadata::from(std::collections::HashMap::from([
        ("xesam:title".into(), V::String("Song".into())),
        (
            "xesam:artist".into(),
            V::Array(vec![V::String("Band".into())]),
        ),
        ("mpris:length".into(), V::I64(180_000_000)),
    ]));
    assert_eq!(
        from_metadata(&meta),
        track("Song", "Band", "", Some(Duration::from_secs(180)))
    );
}
