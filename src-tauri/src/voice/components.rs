//! Downloadable voice components: pinned URLs, sizes and SHA-256, verified before use.

use crate::{net, plugins::package};
use serde::Serialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[cfg(test)]
const WHISPER_MODELS_REV: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";

/// Builds a Hugging Face URL pinned to one revision of ggerganov/whisper.cpp.
macro_rules! hf_url {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/",
            "5359861c739e955e79d9a303bcbc70fb988958b1", // keep equal to WHISPER_MODELS_REV
            "/",
            $file
        )
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A single file saved as `dest` inside the components folder.
    File { dest: &'static str },
    /// A zip archive unpacked into `dir` inside the components folder.
    Zip { dir: &'static str },
    /// A .tar.bz2 archive unpacked into `dir` inside the components folder.
    TarBz2 { dir: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct Component {
    pub id: &'static str,
    pub title: &'static str,
    pub license: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    pub kind: Kind,
}

impl Component {
    pub fn folder(&self) -> &'static str {
        match self.kind {
            Kind::File { dest } => dest,
            Kind::Zip { dir } | Kind::TarBz2 { dir } => dir,
        }
    }
}

pub const CATALOG: &[Component] = &[
    Component {
        id: "whisper-cli",
        title: "whisper.cpp 1.9.6 (программа распознавания)",
        license: "MIT",
        // v1.9.6 itself has no files attached: its binaries live in the linked build b5907.
        url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
        sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
        size: 9_168_428,
        kind: Kind::Zip { dir: "whisper" },
    },
    Component {
        id: "stt-base",
        title: "Модель Whisper base (быстрая)",
        license: "MIT",
        url: hf_url!("ggml-base.bin"),
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        size: 147_951_465,
        kind: Kind::File { dest: "models/ggml-base.bin" },
    },
    Component {
        id: "stt-small",
        title: "Модель Whisper small (точнее, медленнее)",
        license: "MIT",
        url: hf_url!("ggml-small.bin"),
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        size: 487_601_967,
        kind: Kind::File { dest: "models/ggml-small.bin" },
    },
    Component {
        id: "tts-engine",
        title: "sherpa-onnx 1.13.8 (движок нейронных голосов)",
        license: "Apache-2.0, внутри espeak-ng GPL-3.0",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-win-x64-shared-MT-Release.tar.bz2",
        sha256: "6dffdc715a4465b989446a6105265d2cb345e7101591a17d35534b6758f6e8df",
        size: 24_805_859,
        kind: Kind::TarBz2 { dir: "sherpa" },
    },
    Component {
        id: "tts-supertonic",
        title: "Supertonic 3 (женские и мужские голоса)",
        license: "Supertone Inc., OpenRAIL-M",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2",
        sha256: "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427",
        size: 128_774_318,
        kind: Kind::TarBz2 { dir: "voices/supertonic" },
    },
    Component {
        id: "tts-denis",
        title: "Денис (нейронный голос)",
        license: "датасет CC0",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-ru_RU-denis-medium.tar.bz2",
        sha256: "efa4c18e0b5e32b81d1b6df36b9d312831e5d545200e27848ef926a4cd930300",
        size: 67_190_991,
        kind: Kind::TarBz2 { dir: "voices/denis" },
    },
    Component {
        id: "tts-dmitri",
        title: "Дмитрий (нейронный голос)",
        license: "датасет CC0",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-ru_RU-dmitri-medium.tar.bz2",
        sha256: "c86d0803737de13d441923ff3b3f309482fab8d7af3ec85949942809eb9a3660",
        size: 67_188_551,
        kind: Kind::TarBz2 { dir: "voices/dmitri" },
    },
    // Characters by VRoid (pixiv). Terms: https://vroid.pixiv.help/hc/en-us/articles/4402614652569
    Component {
        id: "avatar-cardigan",
        title: "Девушка в кардигане",
        license: "pixiv, свободное использование",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/stable/AvatarSample_A.vrm",
        sha256: "b86b0b8a66d48911431d6f920a5211a974226f83aa672eca3f3dfade58ac346e",
        size: 15_096_320,
        kind: Kind::File { dest: "avatars/cardigan.vrm" },
    },
    Component {
        id: "avatar-violet",
        title: "Девушка с фиолетовыми волосами",
        license: "pixiv, свободное использование",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/stable/AvatarSample_B.vrm",
        sha256: "4a271bd3b5a3d19e054fd113ee154635b72e7141f4a8ccbcdba3c7f9cea6ee8d",
        size: 15_433_736,
        kind: Kind::File { dest: "avatars/violet.vrm" },
    },
    Component {
        id: "avatar-jacket",
        title: "Парень в куртке",
        license: "pixiv, свободное использование",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/stable/AvatarSample_C.vrm",
        sha256: "395d5b04696e888f07bc856ae01bf72a974b7e773132c7443dc59d1688045b8a",
        size: 13_132_268,
        kind: Kind::File { dest: "avatars/jacket.vrm" },
    },
    Component {
        id: "avatar-vita",
        title: "Вита",
        license: "pixiv, CC0",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/beta/Vita.vrm",
        sha256: "f2bf78f28a24e2f75f5ca0b6c3b646654c394e4b03592dfaa0d0633ef0972b4d",
        size: 14_359_044,
        kind: Kind::File { dest: "avatars/vita.vrm" },
    },
    Component {
        id: "avatar-vivi",
        title: "Виви",
        license: "pixiv, CC0",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/beta/Vivi.vrm",
        sha256: "eaf902e041a7a810f1423599ae75682f61184ab6ef0206da9a8ed9caa8ec3a9d",
        size: 18_089_136,
        kind: Kind::File { dest: "avatars/vivi.vrm" },
    },
    Component {
        id: "avatar-victoria",
        title: "Виктория Рубин",
        license: "pixiv, CC0",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/beta/Victoria_Rubin.vrm",
        sha256: "b1372131bdbf233f46320146d565f342a7e4f6f4b8f2aefb301f1a283ec07e1e",
        size: 15_479_480,
        kind: Kind::File { dest: "avatars/victoria.vrm" },
    },
    Component {
        id: "avatar-shino",
        title: "Сэндагая Сино",
        license: "pixiv, CC0",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/beta/Sendagaya_Shino.vrm",
        sha256: "1e177c1a7b14f783a9c48395831db8616260d3bddd4154cb2784b779adca49b5",
        size: 15_074_328,
        kind: Kind::File { dest: "avatars/shino.vrm" },
    },
    Component {
        id: "avatar-shibu",
        title: "Тёмная Сибу",
        license: "pixiv, CC0",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/beta/Darkness_Shibu.vrm",
        sha256: "0b50573d2d054d98c0a6fc5a5ce872e1b2c8bff8718476ff72a9a68c48674fd8",
        size: 20_423_112,
        kind: Kind::File { dest: "avatars/shibu.vrm" },
    },
    Component {
        id: "avatar-fumiriya",
        title: "Сакурада Фумирия",
        license: "pixiv, CC0",
        url: "https://raw.githubusercontent.com/madjin/vrm-samples/e16eb187100149a315ad92c3c9968f1d5baa6c7d/vroid/beta/Sakurada_Fumiriya.vrm",
        sha256: "d8fb05f33e377df028cb6b9d58c441ce68326c41fa23f6c735d40c65ae3dc710",
        size: 19_342_280,
        kind: Kind::File { dest: "avatars/fumiriya.vrm" },
    },
    Component {
        id: "avatar-seed-san",
        title: "Seed-san",
        license: "VirtualCast, Inc., VRM Public License 1.0",
        url: "https://raw.githubusercontent.com/vrm-c/vrm-specification/94e82dd346fa6cf0337c4421728640e5252dd38e/samples/Seed-san/vrm/Seed-san.vrm",
        sha256: "624d0d554bc205bbdc33e22a68a2c3c20edebb3e573011ead8878a65e5329b23",
        size: 10_917_800,
        kind: Kind::File { dest: "avatars/seed-san.vrm" },
    },
];

/// Neural voices in the catalogue.
pub fn voices() -> impl Iterator<Item = &'static Component> {
    CATALOG.iter().filter(|c| matches!(c.kind, Kind::TarBz2 { dir } if dir.starts_with("voices/")))
}

pub fn find(id: &str) -> Option<&'static Component> {
    CATALOG.iter().find(|c| c.id == id)
}

/// Marker written after a successful install; holds the verified hash.
fn marker(root: &Path, c: &Component) -> PathBuf {
    root.join(format!(".{}.ok", c.id))
}

pub fn is_installed(root: &Path, c: &Component) -> bool {
    fs::read_to_string(marker(root, c)).map(|s| s.trim() == c.sha256).unwrap_or(false)
}

#[derive(Clone, Debug, Serialize)]
pub struct ComponentStatus {
    pub id: &'static str,
    pub title: &'static str,
    pub license: &'static str,
    pub size: u64,
    pub installed: bool,
}

pub fn statuses(root: &Path) -> Vec<ComponentStatus> {
    CATALOG
        .iter()
        .map(|c| ComponentStatus {
            id: c.id,
            title: c.title,
            license: c.license,
            size: c.size,
            installed: is_installed(root, c),
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DownloadEvent {
    Progress { done: u64, total: u64 },
    Verifying,
    Done,
    Error { message: String },
}

/// Downloads, verifies and installs one component.
pub async fn install(root: &Path, c: &Component, mut on_event: impl FnMut(DownloadEvent)) -> Result<(), String> {
    let part = root.join(format!(".{}.part", c.id));
    net::download_verified(c.url, &part, c.size, c.sha256, |done| on_event(DownloadEvent::Progress { done, total: c.size })).await?;
    on_event(DownloadEvent::Verifying);
    let dest = root.join(c.folder());
    let (archive, target, kind) = (part.clone(), dest, c.kind);
    // Unpacking takes seconds; keep it off the async threads.
    let unpacked = tokio::task::spawn_blocking(move || match kind {
        Kind::File { .. } => {
            fs::create_dir_all(target.parent().expect("inside the components folder"))?;
            fs::rename(&archive, &target)
        }
        Kind::Zip { .. } => package::unzip(&archive, &target),
        Kind::TarBz2 { .. } => untar_bz2(&archive, &target),
    })
    .await
    .map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&part);
    unpacked.map_err(|e| format!("Не удалось распаковать {}: {e}", c.id))?;
    fs::write(marker(root, c), c.sha256).map_err(|e| e.to_string())?;
    on_event(DownloadEvent::Done);
    Ok(())
}

fn untar_bz2(archive: &Path, dest: &Path) -> io::Result<()> {
    if dest.exists() {
        fs::remove_dir_all(dest)?;
    }
    fs::create_dir_all(dest)?;
    let mut tar = tar::Archive::new(bzip2::read::BzDecoder::new(io::BufReader::new(fs::File::open(archive)?)));
    for entry in tar.entries()? {
        // `unpack_in` refuses paths and links that lead outside `dest`.
        if !entry?.unpack_in(dest)? {
            return Err(io::Error::other("опасный путь в архиве"));
        }
    }
    Ok(())
}

/// Finds a file by name anywhere under `dir` (archives differ in their folder layout).
pub fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)) {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_well_formed() {
        for c in CATALOG {
            assert_eq!(c.sha256.len(), 64, "{}", c.id);
            assert!(c.sha256.chars().all(|ch| ch.is_ascii_hexdigit()), "{}", c.id);
            assert!(c.url.starts_with("https://"), "{}", c.id);
            if c.url.contains("huggingface.co") {
                assert!(c.url.contains(WHISPER_MODELS_REV), "{} must be pinned", c.id);
            }
        }
    }

    #[test]
    fn marker_must_match_pinned_hash() {
        let root = std::env::temp_dir().join(format!("lumi-components-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let c = find("stt-base").unwrap();
        assert!(!is_installed(&root, c));
        fs::write(marker(&root, c), "deadbeef").unwrap();
        assert!(!is_installed(&root, c));
        fs::write(marker(&root, c), c.sha256).unwrap();
        assert!(is_installed(&root, c));
        fs::remove_dir_all(root).unwrap();
    }

    /// Needs network: `cargo test -- --ignored catalog_urls`.
    #[tokio::test]
    #[ignore]
    async fn catalog_urls_exist_with_pinned_size() {
        let client = reqwest::Client::new();
        for c in CATALOG {
            let resp = client.get(c.url).send().await.unwrap();
            assert!(resp.status().is_success(), "{}: {}", c.id, resp.status());
            assert_eq!(resp.content_length(), Some(c.size), "{}", c.id);
        }
    }

    /// Needs network: downloads, verifies, unpacks and starts whisper-cli (~9 MB).
    #[tokio::test]
    #[ignore]
    async fn whisper_cli_installs_and_starts() {
        let root = std::env::temp_dir().join(format!("lumi-install-test-{}", std::process::id()));
        let c = find("whisper-cli").unwrap();
        install(&root, c, |_| {}).await.unwrap();
        assert!(is_installed(&root, c));
        let exe = find_file(&root.join("whisper"), "whisper-cli.exe").expect("whisper-cli.exe in archive");
        let out = std::process::Command::new(exe).arg("--help").output().unwrap();
        assert!(out.status.success(), "{}", out.status);
        fs::remove_dir_all(root).unwrap();
    }
}
