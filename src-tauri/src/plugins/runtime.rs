//! Interpreters for plugins: a private Python managed by uv, and the user's Node.js.

use super::package::{is_safe_relative, Manifest};
use crate::{net, proc};
use std::path::{Path, PathBuf};
use tokio::process::Command;

const UV_URL: &str = "https://github.com/astral-sh/uv/releases/download/0.14.0/uv-x86_64-pc-windows-msvc.zip";
const UV_SHA256: &str = "4599e5fcab7f4eb1c1524c2ead0a95f825971b5d32015cdc22477193b4b7e27f";
const UV_SIZE: u64 = 15_809_813;
const PYTHON: &str = "3.12";

fn uses_python(m: &Manifest) -> bool {
    matches!(m.entry.command.as_str(), "python" | "python3" | "python.exe")
}

fn venv_python(home: &Path) -> PathBuf {
    if cfg!(windows) { home.join("venv/Scripts/python.exe") } else { home.join("venv/bin/python") }
}

async fn ensure_uv(tools: &Path) -> Result<PathBuf, String> {
    let dir = tools.join("uv-0.14.0");
    let exe = dir.join("uv.exe");
    if !exe.exists() {
        let zip = tools.join("uv.zip");
        net::download_verified(UV_URL, &zip, UV_SIZE, UV_SHA256, |_| {}).await?;
        let result = super::package::unzip(&zip, &dir);
        let _ = std::fs::remove_file(&zip);
        result.map_err(|e| format!("Не удалось распаковать uv: {e}"))?;
    }
    Ok(exe)
}

async fn uv(exe: &Path, tools: &Path, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .env("UV_PYTHON_INSTALL_DIR", tools.join("python"))
        .env("UV_CACHE_DIR", tools.join("uv-cache"))
        .env("UV_NO_CONFIG", "1")
        .kill_on_drop(true);
    proc::hide_window(&mut cmd);
    let out = cmd.output().await.map_err(|e| format!("Не удалось запустить uv: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let tail: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
    Err(tail[tail.len().saturating_sub(4)..].join("\n"))
}

/// Prepares everything the plugin needs before its first start.
pub async fn prepare(m: &Manifest, home: &Path, pkg: &Path, tools: &Path) -> Result<(), String> {
    if !uses_python(m) {
        return command(m, home, pkg).map(|_| ());
    }
    let exe = ensure_uv(tools).await?;
    let venv = home.join("venv");
    uv(&exe, tools, &["venv".as_ref(), "--clear".as_ref(), "--managed-python".as_ref(), "--python".as_ref(), PYTHON.as_ref(), venv.as_os_str()])
        .await
        .map_err(|e| format!("Не удалось подготовить Python: {e}"))?;
    let mut last = Ok(());
    // A lock file may have been made for another system; plain requirements are the fallback.
    for name in ["requirements.lock", "requirements.txt"] {
        let file = pkg.join(name);
        if file.exists() {
            let py = venv_python(home);
            last = uv(&exe, tools, &["pip".as_ref(), "install".as_ref(), "--python".as_ref(), py.as_os_str(), "-r".as_ref(), file.as_os_str()]).await;
            if last.is_ok() {
                return Ok(());
            }
        }
    }
    last.map_err(|e| format!("Не удалось установить зависимости плагина: {e}"))
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())
}

/// The process to start, without the protocol arguments.
pub fn command(m: &Manifest, home: &Path, pkg: &Path) -> Result<Command, String> {
    let program = match m.entry.command.as_str() {
        _ if uses_python(m) => venv_python(home),
        "node" | "node.exe" => find_in_path(if cfg!(windows) { "node.exe" } else { "node" })
            .ok_or("Плагину нужен Node.js 20 или новее. Установите его с nodejs.org и попробуйте снова.")?,
        other => {
            let rel = other.trim_start_matches("./");
            if !is_safe_relative(rel) || !rel.contains('/') {
                return Err(format!("Неподдерживаемая команда запуска: {other}"));
            }
            pkg.join(rel)
        }
    };
    let cwd = match m.entry.cwd.as_str() {
        "" | "." => pkg.to_path_buf(),
        c if is_safe_relative(c) => pkg.join(c),
        c => return Err(format!("Опасная рабочая папка: {c}")),
    };
    let mut cmd = Command::new(program);
    cmd.args(&m.entry.args).current_dir(cwd);
    Ok(cmd)
}
