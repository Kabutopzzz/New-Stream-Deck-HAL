//! The player's layout on disk: `%APPDATA%\Mark Deck\layout.json`, and their own sounds beside it.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use serde_json::{json, Value as Json};

pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn open() -> Self {
        let folder = env::var_os("MARKDECK_DATA").map_or_else(
            || {
                PathBuf::from(env::var_os("APPDATA").unwrap_or_else(|| ".".into())).join("Mark Deck")
            },
            PathBuf::from,
        );
        let _ = fs::create_dir_all(folder.join("sounds"));
        Self { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The saved layout, or an empty one, which the pages fill with the default.
    /// A file that cannot be read is kept aside, never overwritten.
    pub fn load(&self) -> Json {
        let path = self.folder.join("layout.json");
        match fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Json>(&text) {
                Ok(layout) if layout.is_object() => layout,
                _ => {
                    let _ = fs::rename(&path, self.folder.join("layout.broken.json"));
                    json!({})
                }
            },
            Err(_) => json!({}),
        }
    }

    /// Writes beside the old file and swaps, so a crash never leaves half a layout.
    pub fn save(&self, layout: &Json) -> io::Result<()> {
        let path = self.folder.join("layout.json");
        let fresh = self.folder.join("layout.new.json");
        fs::write(&fresh, serde_json::to_vec_pretty(layout)?)?;
        fs::rename(fresh, path)
    }

    /// Keeps a sound the player picked; returns the name to play it by.
    pub fn add_sound(&self, name: &str, bytes: &[u8]) -> Option<String> {
        let name = safe_name(name)?;
        fs::write(self.folder.join("sounds").join(&name), bytes).ok()?;
        Some(name)
    }

    pub fn sound(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.folder.join("sounds").join(safe_name(name)?)).ok()
    }

    pub fn sounds(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.folder.join("sounds"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| safe_name(name).is_some())
            .collect();
        names.sort();
        names
    }
}

/// A plain file name with a sound's ending: no folders, no tricks.
fn safe_name(name: &str) -> Option<String> {
    let clean: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || " ._-()".contains(c) { c } else { '_' })
        .take(80)
        .collect();
    let clean = clean.trim().trim_start_matches('.').to_owned();
    let ending = clean.rsplit_once('.')?.1.to_ascii_lowercase();
    ["mp3", "wav", "ogg", "m4a", "flac"]
        .contains(&ending.as_str())
        .then_some(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        let folder = env::temp_dir().join(format!("markdeck-{name}-{}", std::process::id()));
        fs::create_dir_all(folder.join("sounds")).expect("a folder");
        Store { folder }
    }

    #[test]
    fn a_layout_survives_and_a_broken_one_is_kept_aside() {
        let store = store("layout");
        assert_eq!(store.load(), json!({}));
        store.save(&json!({"pages": [1, 2]})).expect("saves");
        store.save(&json!({"pages": [3]})).expect("saves over the old one");
        assert_eq!(store.load(), json!({"pages": [3]}));
        fs::write(store.folder.join("layout.json"), "{ half").expect("writes");
        assert_eq!(store.load(), json!({}));
        assert!(store.folder.join("layout.broken.json").exists());
        fs::remove_dir_all(&store.folder).expect("cleans up");
    }

    #[test]
    fn a_sound_name_never_leaves_its_folder() {
        assert_eq!(safe_name(r"..\..\evil.mp3").as_deref(), Some("_.._evil.mp3"));
        assert_eq!(safe_name("a/b.wav").as_deref(), Some("a_b.wav"));
        assert_eq!(safe_name("run.exe"), None);
        assert_eq!(safe_name("noending"), None);
    }
}
