//! `.astraplugin` packages: a zip with `plugin.toml` at the root.

use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Component, Path},
};

const MAX_FILES: usize = 20_000;
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub plugin: PluginInfo,
    pub entry: EntryPoint,
    #[serde(default)]
    pub capabilities: BTreeMap<String, bool>,
    #[serde(default)]
    pub config: Option<Config>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub call_timeout_secs: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct EntryPoint {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    pub schema: String,
}

impl Manifest {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(dir.join("plugin.toml")).map_err(|e| format!("Нет plugin.toml: {e}"))?;
        toml::from_str(&text).map_err(|e| format!("Ошибка в plugin.toml: {}", e.message()))
    }

    pub fn capability_list(&self) -> Vec<String> {
        self.capabilities.iter().filter(|(_, on)| **on).map(|(k, _)| k.clone()).collect()
    }
}

/// Plugin ids become folder and host names, so only this alphabet is allowed.
pub fn valid_id(id: &str) -> bool {
    (1..=63).contains(&id.len())
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

/// True for `a/b.html`, false for anything absolute or climbing out of the folder.
pub fn is_safe_relative(path: &str) -> bool {
    !path.is_empty() && !path.contains(':') && Path::new(path).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// Unpacks a zip into a new folder, refusing escaping paths and zip bombs.
pub fn unzip(archive: &Path, dest: &Path) -> io::Result<()> {
    if dest.exists() {
        fs::remove_dir_all(dest)?;
    }
    fs::create_dir_all(dest)?;
    let mut zip = zip::ZipArchive::new(fs::File::open(archive)?).map_err(io::Error::other)?;
    if zip.len() > MAX_FILES {
        return Err(io::Error::other("в архиве слишком много файлов"));
    }
    let mut left = MAX_UNPACKED;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(io::Error::other)?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(io::Error::other(format!("опасный путь в архиве: {}", entry.name())));
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(dir) = out.parent() {
            fs::create_dir_all(dir)?;
        }
        let copied = io::copy(&mut entry.by_ref().take(left + 1), &mut fs::File::create(&out)?)?;
        left = left.checked_sub(copied).ok_or_else(|| io::Error::other("архив распаковывается в слишком большой объём"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_restricted() {
        assert!(valid_id("sea-battle"));
        for bad in ["", "..", "a/b", "A", "-x", "x-", "a.b", "con:"] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn ui_paths_cannot_escape() {
        assert!(is_safe_relative("web/index.html"));
        for bad in ["", "../x", "/etc", "C:/x", "a/../../x", "\\\\srv\\x"] {
            assert!(!is_safe_relative(bad), "{bad}");
        }
    }

    #[test]
    fn manifest_parses_and_ignores_unknown_sections() {
        let m: Manifest = toml::from_str(
            "[plugin]\nid='x'\nname='X'\nversion='1.0.0'\n[entry]\ncommand='python'\nargs=['-m','src.plugin']\n\
             [capabilities]\ntools=true\nstt=false\n[permissions]\nspeak={reason='r'}\n[bundle]\nschema='astra.bundle/2'\n",
        )
        .unwrap();
        assert_eq!(m.capability_list(), ["tools"]);
    }
}
