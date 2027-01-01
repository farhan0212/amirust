//! Helper packaging desktop (Tauri): direktori data, migrasi data bawaan,
//! dan listener loopback port acak.

use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

/// Pilih direktori data desktop: `AMIRUST_DATA_DIR` bila diset, selain itu
/// `app_data_dir`. Bila direktori app data belum berisi data dan direktori data
/// lokal (`cwd/data`) ada, salin data bawaan (migrasi) ke app data dir.
pub fn resolve_data_dir(
    env_value: Option<String>,
    app_data_dir: PathBuf,
    local_data: PathBuf,
) -> PathBuf {
    if let Some(v) = env_value {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    let has_data = |p: &Path| -> bool {
        fs::read_dir(p)
            .map(|rd| {
                rd.flatten().any(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    n.ends_with(".meta.json") || n.ends_with(".csv")
                })
            })
            .unwrap_or(false)
    };
    if !has_data(&app_data_dir) && local_data.is_dir() && has_data(&local_data) {
        let _ = migrate_data_dir(&local_data, &app_data_dir);
    }
    app_data_dir
}

/// Salin isi direktori data secara rekursif (CSV, meta, runs, composites).
pub fn migrate_data_dir(src: &Path, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dest.join(entry.file_name());
        if path.is_dir() {
            migrate_data_dir(&path, &target)?;
        } else if path.is_file() && !target.exists() {
            let _ = fs::copy(&path, &target);
        }
    }
    Ok(())
}

/// Bind listener TCP hanya loopback pada port acak (0). Listener diset
/// non-blocking agar bisa dikonversi ke tokio::net::TcpListener.
pub fn bind_loopback_ephemeral() -> io::Result<(TcpListener, u16)> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    Ok((listener, port))
}

/// Kunci single-instance berbasis file di direktori data.
pub struct InstanceLock {
    path: PathBuf,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Coba ambil lock instance tunggal. Jika lock lama dengan PID yang sudah tidak
/// hidup (Linux /proc), lock dibersihkan dan dicoba lagi.
pub fn acquire_instance_lock(data_dir: &Path) -> io::Result<InstanceLock> {
    fs::create_dir_all(data_dir)?;
    let path = data_dir.join(".amirust.lock");
    for attempt in 0..2 {
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                use std::io::Write;
                let _ = write!(f, "{}", std::process::id());
                return Ok(InstanceLock { path });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let stale = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .map(|pid| cfg!(target_os = "linux") && !Path::new(&format!("/proc/{pid}")).exists())
                    .unwrap_or(false);
                if stale && attempt == 0 {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "AmiRust sudah berjalan"));
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "AmiRust sudah berjalan"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_prefers_env_and_migrates_local_data() {
        let base = std::env::temp_dir().join(format!(
            "amirust-desktop-test-{}-{}",
            std::process::id(),
            ab_core::time::now_ms()
        ));
        let local = base.join("local_data");
        let app = base.join("app_data");
        fs::create_dir_all(&local).unwrap();
        fs::write(local.join("BBCA.meta.json"), "{}").unwrap();
        fs::write(local.join("BBCA.csv"), "ts,open\n1,2\n").unwrap();
        let chosen = resolve_data_dir(None, app.clone(), local.clone());
        assert_eq!(chosen, app);
        assert!(app.join("BBCA.meta.json").is_file());
        assert!(app.join("BBCA.csv").is_file());
        // Perubahan data lokal berikutnya tidak menimpa app data yang sudah ada.
        fs::write(local.join("NEW.csv"), "x").unwrap();
        let _ = resolve_data_dir(None, app.clone(), local.clone());
        assert!(!app.join("NEW.csv").exists());
        // Env override menang.
        let env_dir = base.join("env_data");
        let chosen2 = resolve_data_dir(Some(env_dir.to_string_lossy().into()), app.clone(), local.clone());
        assert_eq!(chosen2, env_dir);
        // Env kosong diabaikan.
        let chosen3 = resolve_data_dir(Some("  ".into()), app.clone(), local.clone());
        assert_eq!(chosen3, app);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn instance_lock_blocks_second_instance_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!(
            "amirust-lock-test-{}-{}",
            std::process::id(),
            ab_core::time::now_ms()
        ));
        let lock = acquire_instance_lock(&dir).unwrap();
        let err = acquire_instance_lock(&dir).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        drop(lock);
        let lock2 = acquire_instance_lock(&dir).unwrap();
        drop(lock2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn loopback_listener_uses_ephemeral_loopback_port() {
        let (listener, port) = bind_loopback_ephemeral().unwrap();
        assert!(port > 0);
        let addr = listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback());
        assert_eq!(addr.port(), port);
    }
}
