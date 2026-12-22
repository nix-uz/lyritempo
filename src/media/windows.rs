use super::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};

pub struct Backend {
    child: Child,
    output: BufReader<ChildStdout>,
}

impl Backend {
    pub fn new() -> Result<Self, String> {
        let mut child = Command::new("powershell.exe")
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("windows.ps1"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start Windows PowerShell ({e})"))?;
        let output = BufReader::new(child.stdout.take().unwrap());
        Ok(Self { child, output })
    }
    pub fn sessions(&mut self) -> Result<Vec<Session>, String> {
        writeln!(self.child.stdin.as_mut().unwrap(), "poll").map_err(|e| e.to_string())?;
        let mut line = String::new();
        if self
            .output
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            return Err("Windows media session helper exited".into());
        }
        parse(&line)
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(serde::Deserialize)]
struct Player {
    id: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    playing: bool,
    rate: f64,
    position: Option<f64>,
    duration: Option<f64>,
}

fn parse(line: &str) -> Result<Vec<Session>, String> {
    let players: Vec<Player> = serde_json::from_str(line).map_err(|e| e.to_string())?;
    Ok(players
        .into_iter()
        .filter_map(|p| {
            let track = track(
                p.title.as_deref()?,
                p.artist.as_deref().unwrap_or_default(),
                p.album.as_deref().unwrap_or_default(),
                seconds(p.duration),
            )?;
            let name = clean(
                p.id.split(['!', '_'])
                    .next()
                    .unwrap_or(&p.id)
                    .trim_end_matches(".exe"),
            );
            Some(Session {
                id: p.id,
                name,
                track,
                playing: p.playing,
                rate: p.rate,
                position: seconds(p.position),
                sampled_at: Instant::now(),
            })
        })
        .collect())
}

#[test]
fn reads_windows_sessions() {
    let players = parse(r#"[{"id":"Riff.exe","playing":true,"rate":1.25,"artist":"Band","title":"เพลง","position":1.5}]"#).unwrap();
    assert_eq!(players[0].name, "Riff");
    assert_eq!(players[0].position, Some(Duration::from_millis(1500)));
    assert!(parse("[]").unwrap().is_empty());
    let _ = (Backend::new, Backend::sessions);
}
