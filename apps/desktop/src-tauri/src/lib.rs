//! Entry desktop AmiRust (Tauri 2): menjalankan server loopback pada port acak
//! lalu membuka webview ke server tersebut. Data disimpan di direktori app data
//! (atau `AMIRUST_DATA_DIR`) dengan migrasi opsional dari `data/` lokal.

use ab_data::Store;
use std::path::{Path, PathBuf};
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::Manager;

fn resolve_web_dir(app: &tauri::AppHandle) -> PathBuf {
    if let Ok(v) = std::env::var("AMIRUST_WEB") {
        let p = PathBuf::from(v);
        if p.join("index.html").is_file() {
            return p;
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join("web"));
        candidates.push(res.join("dist"));
        candidates.push(res.join("apps/web/dist"));
        candidates.push(res.join("_up_").join("web").join("dist"));
    }
    candidates.push(PathBuf::from("apps/web/dist"));
    candidates.push(PathBuf::from("../web/dist"));
    candidates.push(PathBuf::from("web"));
    candidates.push(PathBuf::from("dist"));
    for c in &candidates {
        if c.join("index.html").is_file() {
            return c.clone();
        }
    }
    candidates.into_iter().next().unwrap_or_else(|| PathBuf::from("apps/web/dist"))
}

fn start_desktop() -> tauri::Result<()> {
    tauri::Builder::default()
        .setup(|app| {
            let app_data = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("amirust-data"));
            let data_dir = ab_server::desktop::resolve_data_dir(
                std::env::var("AMIRUST_DATA_DIR").ok(),
                app_data,
                PathBuf::from("data"),
            );
            let web_dir = resolve_web_dir(app.handle());
            let (std_listener, port) = ab_server::desktop::bind_loopback_ephemeral()
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            let store = Store::new(&data_dir);
            let _ = store.ensure();
            // Single-instance: keluar rapi bila instance lain sudah memegang lock.
            match ab_server::desktop::acquire_instance_lock(&data_dir) {
                Ok(lock) => {
                    app.manage(lock);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    std::process::exit(0);
                }
                Err(_) => {}
            }
            let web_clone = web_dir.clone();
            tauri::async_runtime::spawn(async move {
                match tokio::net::TcpListener::from_std(std_listener) {
                    Ok(listener) => {
                        if let Err(e) = ab_server::serve_listener(listener, store, web_clone).await {
                            eprintln!("server desktop berhenti: {e}");
                        }
                    }
                    Err(e) => eprintln!("gagal konversi listener: {e}"),
                }
            });

            // Menu File -> Import / Export / Quit.
            let import = MenuItemBuilder::with_id("import", "Import CSV...").build(app)?;
            let export = MenuItemBuilder::with_id("export", "Export PDF...").build(app)?;
            let quit = MenuItemBuilder::with_id("quit", "Quit").build(app)?;
            let file_menu = SubmenuBuilder::new(app, "File")
                .item(&import)
                .item(&export)
                .separator()
                .item(&quit)
                .build()?;
            let menu = MenuBuilder::new(app).item(&file_menu).build()?;
            app.set_menu(menu)?;

            let url = format!("http://127.0.0.1:{port}");
            let parsed = url
                .parse()
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::External(parsed),
            )
            .title("AmiRust - Backtest Saham IDX")
            .inner_size(1360.0, 900.0)
            .min_inner_size(960.0, 600.0)
            .build()?;
            Ok(())
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == "quit" {
                app.exit(0);
            }
            if id == "import" || id == "export" {
                if let Some(w) = app.get_webview_window("main") {
                    let js = if id == "import" {
                        "window.dispatchEvent(new CustomEvent('amirust-menu-import'))"
                    } else {
                        "window.dispatchEvent(new CustomEvent('amirust-menu-export'))"
                    };
                    let _ = w.eval(js);
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("gagal menjalankan AmiRust desktop");
    Ok(())
}

/// Entry library (dipanggil main.rs / test).
pub fn run() {
    let _ = start_desktop();
}

#[allow(dead_code)]
fn _is_dir(p: &Path) -> bool {
    p.is_dir()
}
