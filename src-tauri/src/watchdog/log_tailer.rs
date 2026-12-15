use crate::win32::process::PlayerId;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use zeroize::{Zeroize, Zeroizing};

const LAUNCH_WINDOW: u64 = 15 * 10_000_000;
const REPARSE_POINT: u32 = 0x400;
const OPEN_REPARSE_POINT: u32 = 0x00200000;
const MAX_LINE: usize = 4096;
const READ_LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Signal {
    Network(Option<u16>),
    Kicked,
    Idle,
    Unclear,
}

pub(super) struct Tail {
    pub path: PathBuf,
    file: File,
    offset: u64,
    line: Zeroizing<Vec<u8>>,
    discard_line: bool,
}

impl Tail {
    pub(super) fn at_end(path: PathBuf, mut file: File) -> io::Result<Self> {
        let offset = file.seek(SeekFrom::End(0))?;
        let mut last = *b"\n";
        if offset != 0 {
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
        }
        Ok(Self {
            path,
            file,
            offset,
            line: Zeroizing::new(Vec::with_capacity(MAX_LINE)),
            discard_line: last[0] != b'\n',
        })
    }

    pub fn poll(&mut self) -> io::Result<Option<Signal>> {
        let size = self.file.metadata()?.len();
        if size < self.offset {
            // A rewritten file is no longer safely attributable to this process.
            return Err(io::Error::other("Log was truncated"));
        }
        self.file.seek(SeekFrom::Start(self.offset))?;
        let start = self.offset;
        let mut chunk = Zeroizing::new([0_u8; 8192]);
        let mut result = None;
        while self.offset - start < READ_LIMIT as u64 {
            let count = self.file.read(&mut *chunk)?;
            if count == 0 {
                break;
            }
            self.offset += count as u64;
            for &byte in &chunk[..count] {
                if byte == b'\n' {
                    if !self.discard_line
                        && let Some(signal) = parse(&self.line)
                    {
                        if matches!(signal, Signal::Kicked | Signal::Idle | Signal::Unclear) {
                            self.line.zeroize();
                            return Ok(Some(signal));
                        }
                        if result.is_none() || matches!(result, Some(Signal::Network(None))) {
                            result = Some(signal);
                        }
                    }
                    self.line.zeroize();
                    self.discard_line = false;
                } else if !self.discard_line {
                    if self.line.len() >= MAX_LINE {
                        self.line.zeroize();
                        self.discard_line = true;
                    } else {
                        self.line.push(byte);
                    }
                }
            }
        }
        Ok(result)
    }
}

fn in_window(player: PlayerId, created: u64) -> bool {
    created
        .checked_sub(player.creation_time())
        .is_some_and(|elapsed| elapsed <= LAUNCH_WINDOW)
}

pub(super) fn associate(
    root: &Path,
    player: PlayerId,
    live: &[PlayerId],
    reserved: &[PathBuf],
) -> Option<Tail> {
    if !live.contains(&player)
        || fs::symlink_metadata(root).ok()?.file_attributes() & REPARSE_POINT != 0
    {
        return None;
    }
    let mut candidate = None;
    for entry in root.read_dir().ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let name = name.to_str().unwrap_or("");
        if !name.contains("_Player_")
            || !name.ends_with(".log")
            || !entry.file_type().ok()?.is_file()
        {
            continue;
        }
        let data = entry.metadata().ok()?;
        let created = data.creation_time();
        if !in_window(player, created) {
            continue;
        }
        let path = entry.path();
        if data.file_attributes() & REPARSE_POINT != 0
            || candidate.is_some()
            || reserved.contains(&path)
            || live
                .iter()
                .any(|other| *other != player && in_window(*other, created))
        {
            return None;
        }
        candidate = Some((path, created));
    }
    let (path, created) = candidate?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(&path)
        .ok()?;
    let data = file.metadata().ok()?;
    if data.creation_time() != created || data.file_attributes() & REPARSE_POINT != 0 {
        return None;
    }
    Tail::at_end(path, file).ok()
}

fn parse(line: &[u8]) -> Option<Signal> {
    let text = std::str::from_utf8(line).ok()?;
    let (_, channel) = text.split_once('[')?;
    let (channel, message) = channel.split_once(']')?;
    // Exclude game-generated output and other user-controlled text channels.
    if !matches!(
        channel,
        "FLog::Network" | "DFLog::Network" | "FLog::GameJoinUtil" | "FLog::SingleSurfaceApp"
    ) {
        return None;
    }
    let message = Zeroizing::new(message.to_ascii_lowercase());
    if message.contains("being idle") || message.contains("idle timeout") {
        return Some(Signal::Idle);
    }
    if message.contains("banned from this") || message.contains("you have been kicked") {
        return Some(Signal::Kicked);
    }
    for marker in ["error code", "disconnect reason"] {
        if let Some((_, tail)) = message.split_once(marker) {
            let tail = tail.trim_start_matches([' ', '\t', ':', '=']);
            let end = tail
                .bytes()
                .position(|byte| !byte.is_ascii_digit())
                .unwrap_or(tail.len());
            if let Ok(code) = tail[..end].parse::<u16>() {
                match code {
                    267 => return Some(Signal::Kicked),
                    278 => return Some(Signal::Idle),
                    260 | 277 | 279 => return Some(Signal::Network(Some(code))),
                    _ => return None,
                }
            }
        }
    }
    if message.contains("connection lost") {
        Some(Signal::Network(None))
    } else {
        message
            .contains("disconnected from game")
            .then_some(Signal::Unclear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_transport_events_and_keeps_restrictions_separate() {
        for code in [260, 277, 279] {
            assert_eq!(
                parse(format!("12:00 [FLog::Network] Error Code: {code}").as_bytes()),
                Some(Signal::Network(Some(code)))
            );
        }
        assert_eq!(
            parse(b"[FLog::Network] Connection lost"),
            Some(Signal::Network(None))
        );
        assert_eq!(
            parse(b"[FLog::Network] Disconnect Reason: 267"),
            Some(Signal::Kicked)
        );
        assert_eq!(
            parse(b"[FLog::SingleSurfaceApp] Error Code: 278"),
            Some(Signal::Idle)
        );
        assert_eq!(
            parse(b"[FLog::Network] Disconnected from game"),
            Some(Signal::Unclear)
        );
        assert_eq!(
            parse(b"[FLog::Network] You were disconnected for being idle"),
            Some(Signal::Idle)
        );
        assert_eq!(
            parse(b"[FLog::Output] [FLog::Network] Connection lost"),
            None
        );
        assert_eq!(parse(b"[FLog::Network] Error Code: 2774"), None);
    }

    #[test]
    fn tails_only_new_complete_lines_and_rejects_rewrites() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("rbxdeck-tail-{}.log", uuid::Uuid::new_v4()));
        fs::write(&path, b"[FLog::Network] Error Code: 267\n").unwrap();
        let mut tail = Tail::at_end(path.clone(), File::open(&path).unwrap()).unwrap();
        assert_eq!(tail.poll().unwrap(), None);
        let mut writer = OpenOptions::new().append(true).open(&path).unwrap();
        writer.write_all(b"[FLog::Network] Error Code: 2").unwrap();
        assert_eq!(tail.poll().unwrap(), None);
        writer.write_all(b"77\n").unwrap();
        assert_eq!(tail.poll().unwrap(), Some(Signal::Network(Some(277))));
        assert_eq!(tail.poll().unwrap(), None);
        drop(writer);
        fs::write(&path, b"").unwrap();
        assert!(tail.poll().is_err());
        drop(tail);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn associates_only_when_one_player_can_own_the_log() {
        let root = std::env::temp_dir().join(format!("rbxdeck-log-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let log = root.join("0.1_Player_fixture_last.log");
        fs::write(&log, b"").unwrap();
        fs::write(root.join("0.1_Studio_fixture_last.log"), b"").unwrap();
        let created = log.metadata().unwrap().creation_time();
        let player = PlayerId::fixture(11, created);
        let other = PlayerId::fixture(12, created);
        assert!(associate(&root, player, &[player, other], &[]).is_none());
        assert!(associate(&root, player, &[player], std::slice::from_ref(&log)).is_none());
        assert!(associate(&root, player, &[player], &[]).is_some());
        fs::remove_dir_all(root).unwrap();
    }
}
