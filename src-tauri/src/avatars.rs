//! Characters: the downloadable ones and the user's own `.vrm` files.

use crate::voice::components::{self, CATALOG};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const PREFIX: &str = "file:";
const MAX_SIZE: u64 = 300 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
pub struct Character {
    pub id: String,
    pub title: String,
    pub license: String,
    pub size: u64,
    pub installed: bool,
    /// Added by the user rather than listed in the catalogue.
    pub custom: bool,
}

fn own_dir(root: &Path) -> PathBuf {
    root.join("avatars/own")
}

pub fn list(root: &Path) -> Vec<Character> {
    let mut all: Vec<Character> = CATALOG
        .iter()
        .filter(|c| c.id.starts_with("avatar-"))
        .map(|c| Character {
            id: c.id.into(),
            title: c.title.into(),
            license: c.license.into(),
            size: c.size,
            installed: components::is_installed(root, c),
            custom: false,
        })
        .collect();
    let mut own: Vec<Character> = fs::read_dir(own_dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            Some(Character {
                id: format!("{PREFIX}{name}"),
                title: name.strip_suffix(".vrm")?.into(),
                license: String::new(),
                size: e.metadata().ok()?.len(),
                installed: true,
                custom: true,
            })
        })
        .collect();
    own.sort_by(|a, b| a.title.cmp(&b.title));
    all.extend(own);
    all
}

/// Where an installed character's file is.
pub fn path(root: &Path, id: &str) -> Option<PathBuf> {
    if let Some(name) = id.strip_prefix(PREFIX) {
        // Only a bare file name: an id must never point outside the folder.
        let plain = Path::new(name).file_name().is_some_and(|n| n == name);
        return Some(own_dir(root).join(name)).filter(|p| plain && p.is_file());
    }
    let c = components::find(id).filter(|c| c.id.starts_with("avatar-") && components::is_installed(root, c))?;
    Some(root.join(c.folder()))
}

/// Copies a file into Lumi's folder, so it keeps working when the original is moved.
pub fn import(root: &Path, file: &Path) -> Result<String, String> {
    check(file)?;
    let dir = own_dir(root);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("avatar");
    let name = (1..)
        .map(|n| if n == 1 { format!("{stem}.vrm") } else { format!("{stem} {n}.vrm") })
        .find(|n| !dir.join(n).exists())
        .expect("some number is free");
    fs::copy(file, dir.join(&name)).map_err(|e| format!("Не удалось скопировать файл: {e}"))?;
    Ok(format!("{PREFIX}{name}"))
}

/// Reads the glTF header and makes sure a VRM character is inside.
fn check(file: &Path) -> Result<(), String> {
    let wrong = || "Это не персонаж VRM. Нужен файл .vrm, например из VRoid Studio или VRoid Hub.".to_string();
    let mut f = File::open(file).map_err(|e| format!("Не удалось открыть файл: {e}"))?;
    let size = f.metadata().map_err(|e| e.to_string())?.len();
    if size > MAX_SIZE {
        return Err("Файл больше 300 МБ, это слишком много для персонажа.".into());
    }
    let mut head = [0u8; 20];
    f.read_exact(&mut head).map_err(|_| wrong())?;
    let length = u32::from_le_bytes(head[12..16].try_into().expect("4 bytes")) as u64;
    if &head[..4] != b"glTF" || &head[16..] != b"JSON" || length > size {
        return Err(wrong());
    }
    let mut json = vec![0; length as usize];
    f.read_exact(&mut json).map_err(|_| wrong())?;
    let v: Value = serde_json::from_slice(&json).map_err(|_| wrong())?;
    let ext = &v["extensions"];
    if ext["VRM"].is_object() || ext["VRMC_vrm"].is_object() { Ok(()) } else { Err(wrong()) }
}

/// Deletes the user's own character or a downloaded one (which can be downloaded again).
pub fn remove(root: &Path, id: &str) -> Result<(), String> {
    let path = path(root, id).ok_or("Такого персонажа нет")?;
    fs::remove_file(path).map_err(|e| format!("Не удалось удалить персонажа: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glb(json: &str) -> Vec<u8> {
        let mut b = b"glTF".to_vec();
        b.extend(2u32.to_le_bytes());
        b.extend((20 + json.len() as u32).to_le_bytes());
        b.extend((json.len() as u32).to_le_bytes());
        b.extend(b"JSON");
        b.extend(json.as_bytes());
        b
    }

    #[test]
    fn own_characters_are_copied_listed_and_removed() {
        let root = std::env::temp_dir().join(format!("lumi-avatars-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("Моя.vrm");
        fs::write(&file, glb(r#"{"extensions":{"VRM":{}}}"#)).unwrap();
        assert_eq!(import(&root, &file).unwrap(), "file:Моя.vrm");
        assert_eq!(import(&root, &file).unwrap(), "file:Моя 2.vrm");
        assert_eq!(list(&root).iter().filter(|c| c.custom).count(), 2);
        assert!(path(&root, "file:Моя.vrm").is_some());
        remove(&root, "file:Моя.vrm").unwrap();
        assert!(path(&root, "file:Моя.vrm").is_none() && file.exists());
        // Ids cannot reach other files, and uninstalled characters have no file.
        for bad in ["file:../../Моя.vrm", "file:..\\..\\Моя.vrm", "avatar-vita", "whisper-cli", ""] {
            assert!(path(&root, bad).is_none(), "{bad}");
        }
        // Ordinary 3D models and random files are refused with an explanation.
        for bytes in [glb("{}"), b"hello".to_vec(), glb("not json")] {
            fs::write(&file, bytes).unwrap();
            assert!(import(&root, &file).unwrap_err().contains("VRM"));
        }
        fs::remove_dir_all(root).unwrap();
    }
}
