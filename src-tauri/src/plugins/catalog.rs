//! The public Astra plugin catalogue (github.com/mihailinl/astra-registry), verified offline:
//! compiled-in root key → `trust.json` → index key → `index.json` and `revocations.json`.

use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path, time::Duration};

const BASE: &str = "https://raw.githubusercontent.com/mihailinl/astra-registry/signed/registry/v1";
/// Public root keys from the registry's root.json. Only `trust.json` is checked against them.
const ROOT_KEYS: &[(&str, &str)] = &[
    ("astra-root-2026a", "gJqu8KVZ4bVKjogevpDnXlG7IEjD74aLTKsXrIc0PSE="),
    ("astra-root-2026a-reserve", "3Jo/0nEEe2mITfRQbRw7QPWz87dJgPk1qdMWzJHDaGk="),
];
const FILES: [&str; 3] = ["trust.json", "index.json", "revocations.json"];
const MAX_FILE: usize = 16 * 1024 * 1024;

/// RFC 8785 canonical JSON for the value shapes the registry uses.
fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonical(&map[k], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn b64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// Returns the `signed` member if a trusted key signed it under the expected schema.
fn verify(raw: &[u8], schema: &str, keys: &[(String, String)]) -> Result<Value, String> {
    let mut doc: Value = serde_json::from_slice(raw).map_err(|e| format!("каталог повреждён: {e}"))?;
    let signed = doc.get_mut("signed").map(Value::take).ok_or("в каталоге нет подписанной части")?;
    if signed.get("schema").and_then(Value::as_str) != Some(schema) {
        return Err(format!("неизвестная схема каталога (ожидалась {schema})"));
    }
    let mut text = String::new();
    canonical(&signed, &mut text);
    let digest = Sha256::new().chain_update(schema).chain_update([0u8]).chain_update(text).finalize();
    let ok = doc.get("signatures").and_then(Value::as_array).is_some_and(|sigs| {
        sigs.iter().any(|s| {
            let id = s.get("key_id").and_then(Value::as_str).unwrap_or_default();
            let sig = s.get("sig").and_then(Value::as_str).and_then(b64).and_then(|b| Signature::from_slice(&b).ok());
            let key = keys
                .iter()
                .find(|(k, _)| k == id)
                .and_then(|(_, k)| b64(k))
                .and_then(|b| <[u8; 32]>::try_from(b).ok())
                .and_then(|b| VerifyingKey::from_bytes(&b).ok());
            matches!((sig, key), (Some(sig), Some(key)) if key.verify_strict(&digest, &sig).is_ok())
        })
    });
    if ok { Ok(signed) } else { Err("подпись каталога не прошла проверку".into()) }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Artifact {
    /// Early releases carry no digest; those are never offered.
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
    pub url: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Permission {
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Release {
    pub version: String,
    #[serde(default)]
    pub protocol: u32,
    #[serde(default)]
    pub review: Option<String>,
    #[serde(default)]
    pub staging: Option<Value>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub permissions: BTreeMap<String, Permission>,
    pub artifacts: BTreeMap<String, Artifact>,
}

impl Release {
    pub fn artifact(&self) -> Option<&Artifact> {
        self.artifacts.get("windows-x64").or_else(|| self.artifacts.get("noarch")).filter(|a| a.sha256.len() == 64 && a.size > 0)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub repository_url: String,
    #[serde(default)]
    pub icon_url: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub i18n: BTreeMap<String, BTreeMap<String, Value>>,
    pub releases: Vec<Release>,
}

impl Entry {
    /// The newest release this computer can run (the registry lists newest first).
    pub fn latest(&self) -> Option<&Release> {
        self.releases.iter().find(|r| r.protocol == 1 && r.staging.is_none() && r.artifact().is_some())
    }

    pub fn localized(&self, field: &str, fallback: &str) -> String {
        self.i18n.get("ru").and_then(|m| m.get(field)).and_then(Value::as_str).unwrap_or(fallback).to_owned()
    }
}

#[derive(Clone, Debug, Deserialize)]
struct Revocation {
    kind: String,
    value: String,
    #[serde(default)]
    reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    revocations: Vec<Revocation>,
    pub serial: u64,
    pub issued_at: String,
    /// True when the catalogue came from disk because GitHub was unreachable.
    pub offline: bool,
}

impl Catalog {
    pub fn parse(trust: &[u8], index: &[u8], revocations: &[u8]) -> Result<Self, String> {
        let roots: Vec<_> = ROOT_KEYS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let trust = verify(trust, "astra.registry.trust/1", &roots)?;
        let keys: Vec<(String, String)> = trust["index_keys"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| Some((k["key_id"].as_str()?.to_owned(), k["public_key"].as_str()?.to_owned())))
            .collect();
        let index = verify(index, "astra.registry.index/1", &keys)?;
        let revoked = verify(revocations, "astra.registry.revocations/1", &keys)?;
        // One malformed listing must not hide the rest of the catalogue.
        let entries = index["plugins"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| serde_json::from_value::<Entry>(p.clone()).ok())
            .filter(|e| super::package::valid_id(&e.id))
            .collect();
        let revocations = serde_json::from_value(revoked["revocations"].clone()).map_err(|e| e.to_string())?;
        Ok(Self {
            entries,
            revocations,
            serial: index["serial"].as_u64().unwrap_or(0),
            issued_at: index["issued_at"].as_str().unwrap_or_default().to_owned(),
            offline: false,
        })
    }

    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Why this exact plugin build was withdrawn, if it was.
    pub fn revoked(&self, id: &str, version: &str, sha256: &str) -> Option<&str> {
        self.revocations
            .iter()
            .find(|r| match r.kind.as_str() {
                "digest" => r.value.eq_ignore_ascii_case(sha256),
                "id_version" => r.value == format!("{id}@{version}"),
                "id" => r.value == id,
                _ => false,
            })
            .map(|r| r.reason.as_str())
    }

    fn from_disk(cache: &Path) -> Result<Self, String> {
        let read = |n: &str| fs::read(cache.join(n)).map_err(|e| e.to_string());
        Self::parse(&read(FILES[0])?, &read(FILES[1])?, &read(FILES[2])?)
    }

    /// Downloads and verifies the catalogue; falls back to the last verified copy when offline.
    pub async fn load(cache: &Path, refresh: bool) -> Result<Self, String> {
        let cached = Self::from_disk(cache);
        if let (false, Ok(c)) = (refresh, &cached) {
            return Ok(c.clone());
        }
        match Self::fetch().await {
            Ok((catalog, raw)) => {
                if let Ok(old) = &cached {
                    if old.serial > catalog.serial {
                        return Err("GitHub отдал каталог старее уже сохранённого — обновление отклонено".into());
                    }
                }
                fs::create_dir_all(cache).map_err(|e| e.to_string())?;
                for (name, bytes) in FILES.iter().zip(raw) {
                    fs::write(cache.join(name), bytes).map_err(|e| e.to_string())?;
                }
                Ok(catalog)
            }
            Err(FetchError::Network(e)) => cached.map(|c| Self { offline: true, ..c }).map_err(|_| e),
            Err(FetchError::Invalid(e)) => Err(e),
        }
    }

    async fn fetch() -> Result<(Self, Vec<Vec<u8>>), FetchError> {
        let client = crate::net::client();
        let raw = futures_util::future::try_join_all(FILES.iter().map(|name| {
            let client = client.clone();
            async move {
                let net = |e: reqwest::Error| FetchError::Network(format!("Каталог плагинов недоступен: {e}"));
                let resp = client.get(format!("{BASE}/{name}")).timeout(Duration::from_secs(30)).send().await.map_err(net)?;
                let bytes = resp.error_for_status().map_err(net)?.bytes().await.map_err(net)?;
                if bytes.len() > MAX_FILE {
                    return Err(FetchError::Invalid("каталог слишком большой".into()));
                }
                Ok(bytes.to_vec())
            }
        }))
        .await?;
        let catalog = Self::parse(&raw[0], &raw[1], &raw[2]).map_err(FetchError::Invalid)?;
        Ok((catalog, raw))
    }
}

enum FetchError {
    Network(String),
    Invalid(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRUST: &[u8] = include_bytes!("../../tests/fixtures/trust.json");
    const REVOKED: &[u8] = include_bytes!("../../tests/fixtures/revocations.json");

    #[test]
    fn canonical_json_sorts_keys_and_escapes() {
        let v: Value = serde_json::from_str(r#"{"b":[1,true,null],"a":"я\n\"","A":{}}"#).unwrap();
        let mut s = String::new();
        canonical(&v, &mut s);
        assert_eq!(s, "{\"A\":{},\"a\":\"я\\n\\\"\",\"b\":[1,true,null]}");
    }

    fn keys() -> Vec<(String, String)> {
        ROOT_KEYS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn real_trust_document_verifies_and_tampering_is_caught() {
        assert!(verify(TRUST, "astra.registry.trust/1", &keys()).is_ok());
        let tampered = String::from_utf8(TRUST.to_vec()).unwrap().replace("astra-index-2026a", "astra-index-2026b");
        assert!(verify(tampered.as_bytes(), "astra.registry.trust/1", &keys()).is_err());
        assert!(verify(TRUST, "astra.registry.index/1", &keys()).is_err());
        // An index-level document is not accepted under the root keys.
        assert!(verify(REVOKED, "astra.registry.revocations/1", &keys()).is_err());
    }

    /// Needs network: checks the live catalogue end to end.
    #[tokio::test]
    #[ignore]
    async fn live_catalog_verifies() {
        let dir = std::env::temp_dir().join(format!("lumi-catalog-{}", std::process::id()));
        let c = Catalog::load(&dir, true).await.unwrap();
        println!("{} plugins, serial {}", c.entries.len(), c.serial);
        assert!(c.entries.len() > 45);
        assert!(c.revoked("game-companion", "0.1.1", "").is_some());
        assert_eq!(Catalog::load(&dir, false).await.unwrap().serial, c.serial);
        fs::remove_dir_all(dir).unwrap();
    }
}
