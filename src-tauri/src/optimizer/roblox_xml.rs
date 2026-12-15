use std::{
    fs,
    io::{self, ErrorKind},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{storage::replace_file, win32::process::player_running};

const SETTINGS_FILE: &str = "GlobalBasicSettings_13.xml";
const BACKUP_FILE: &str = "GlobalBasicSettings_13.xml.bak";
const JOURNAL_FILE: &str = "roblox-preset.json";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Property {
    SavedQuality,
    GraphicsQuality,
    Volume,
    Fullscreen,
    Framerate,
}

impl Property {
    fn xml(self) -> (&'static str, &'static str) {
        match self {
            Self::SavedQuality => ("token", "<token name=\"SavedQualityLevel\">"),
            Self::GraphicsQuality => ("int", "<int name=\"GraphicsQualityLevel\">"),
            Self::Volume => ("float", "<float name=\"MasterVolume\">"),
            Self::Fullscreen => ("bool", "<bool name=\"Fullscreen\">"),
            Self::Framerate => ("int", "<int name=\"FramerateCap\">"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Change {
    property: Property,
    original: String,
    applied: String,
}

pub(crate) struct Preset {
    file: PathBuf,
    backups: PathBuf,
}

impl Preset {
    pub fn new(local: &Path, backups: PathBuf) -> Self {
        Self {
            file: local.join("Roblox").join(SETTINGS_FILE),
            backups,
        }
    }

    pub fn pending(&self) -> bool {
        self.backups.join(JOURNAL_FILE).exists()
    }

    pub fn apply(&self, fps: Option<u32>, mute: bool) -> &'static str {
        if player_running() != Some(false) {
            return "Close Roblox to apply the settings file preset.";
        }
        match self.write_preset(fps, mute) {
            Ok(true) => "Preset saved. Roblox applies supported settings when it opens.",
            Ok(false) => "No supported fields needed changing.",
            Err(error) if error.kind() == ErrorKind::NotFound => {
                "Roblox settings file has not been created."
            }
            Err(_) => "The settings file could not be safely updated.",
        }
    }

    fn write_preset(&self, fps: Option<u32>, mute: bool) -> io::Result<bool> {
        if self.pending() {
            return Err(io::Error::other("Pending restore"));
        }
        let source = self.read_source()?;
        let mut targets = vec![
            (Property::SavedQuality, "1".into()),
            (Property::GraphicsQuality, "1".into()),
            (Property::Fullscreen, "false".into()),
        ];
        if mute {
            targets.push((Property::Volume, "0".into()));
        }
        if let Some(fps) = fps {
            targets.push((Property::Framerate, fps.to_string()));
        }
        let (patched, changes) = patch(&source, targets);
        if changes.is_empty() {
            return Ok(false);
        }
        fs::create_dir_all(&self.backups)?;
        let backup = self.backups.join(BACKUP_FILE);
        if !backup.try_exists()? {
            replace_file(&backup, source.as_bytes())?;
        }
        replace_file(
            &self.backups.join(JOURNAL_FILE),
            &serde_json::to_vec(&changes)?,
        )?;
        if self.read_source()? != source || player_running() != Some(false) {
            return Err(io::Error::other("Settings changed before write"));
        }
        replace_file(&self.file, patched.as_bytes())?;
        Ok(true)
    }

    pub fn restore(&self) -> bool {
        let journal = self.backups.join(JOURNAL_FILE);
        let changes: Vec<Change> = match fs::read(&journal) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(changes) => changes,
                Err(_) => return false,
            },
            Err(error) => return error.kind() == ErrorKind::NotFound,
        };
        if player_running() != Some(false) {
            return false;
        }
        let source = match self.read_source() {
            Ok(source) => source,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return fs::remove_file(journal).is_ok();
            }
            Err(_) => return false,
        };
        let restored = merge_restore(&source, &changes);
        if restored != source
            && (!self.read_source().is_ok_and(|current| current == source)
                || player_running() != Some(false)
                || replace_file(&self.file, restored.as_bytes()).is_err())
        {
            return false;
        }
        fs::remove_file(journal).is_ok()
    }

    fn read_source(&self) -> io::Result<String> {
        for path in [
            self.file
                .parent()
                .ok_or_else(|| io::Error::other("Missing parent"))?,
            self.file.as_path(),
        ] {
            if fs::symlink_metadata(path)?.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other("Settings path is a reparse point"));
            }
        }
        fs::read_to_string(&self.file)
    }
}

fn scalar(source: &str, property: Property) -> Option<std::ops::Range<usize>> {
    let (tag, start_tag) = property.xml();
    let (start, _) = source.match_indices(start_tag).next()?;
    if source[start + start_tag.len()..].contains(start_tag) {
        return None;
    }
    // Only change existing scalar fields in the normal settings document, never markup.
    let prefix = &source[..start];
    if prefix.rfind("<!--") > prefix.rfind("-->") || prefix.rfind("<![CDATA[") > prefix.rfind("]]>")
    {
        return None;
    }
    let begin = start + start_tag.len();
    let value = &source[begin..];
    let end = begin + value.find('<')?;
    if !source[end..].starts_with(&format!("</{tag}>")) {
        return None;
    }
    let value = source[begin..end].trim();
    let valid = if matches!(property, Property::Fullscreen) {
        matches!(value, "true" | "false")
    } else if matches!(property, Property::Volume) {
        value.parse::<f32>().is_ok_and(f32::is_finite)
    } else {
        value.parse::<i32>().is_ok()
    };
    valid.then_some(begin..end)
}

fn patch(source: &str, targets: Vec<(Property, String)>) -> (String, Vec<Change>) {
    let mut patched = source.to_owned();
    let mut changes = Vec::new();
    for (property, applied) in targets {
        if let Some(range) = scalar(&patched, property)
            && patched[range.clone()] != applied
        {
            let original = patched[range.clone()].to_owned();
            patched.replace_range(range, &applied);
            changes.push(Change {
                property,
                original,
                applied,
            });
        }
    }
    (patched, changes)
}

fn merge_restore(source: &str, changes: &[Change]) -> String {
    let mut restored = source.to_owned();
    for change in changes {
        if let Some(range) = scalar(&restored, change.property)
            && restored[range.clone()] == change.applied
        {
            restored.replace_range(range, &change.original);
        }
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patches_only_existing_fields_and_restores_without_clobbering_user_edits() {
        let source = "<roblox><int name=\"FramerateCap\">240</int><float name=\"MasterVolume\">0.75</float></roblox>";
        let (patched, changes) = patch(
            source,
            vec![
                (Property::Framerate, "5".into()),
                (Property::Volume, "0".into()),
                (Property::Fullscreen, "false".into()),
            ],
        );
        assert_eq!(changes.len(), 2);
        assert_eq!(merge_restore(&patched, &changes), source);
        let edited = patched.replace(">0</float>", ">0.5</float>");
        assert_eq!(
            merge_restore(&edited, &changes),
            source.replace("0.75", "0.5")
        );
        let comment = "<!-- <int name=\"FramerateCap\">30</int> -->";
        assert!(scalar(comment, Property::Framerate).is_none());
    }
}
