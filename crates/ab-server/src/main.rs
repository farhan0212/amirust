//! Binary tipis server AmiRust; logika router/serve ada di library `ab_server`.
use ab_data::{default_data_dir, Store};
use std::net::SocketAddr;
use std::path::PathBuf;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |flag: &str| -> Option<String> {
        args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
    };
    let port: u16 = arg("--port")
        .or_else(|| std::env::var("AMIRUST_PORT").ok())
        .and_then(|s| s.parse().ok())
        .unwrap_or(8787);
    let data_dir = arg("--data").map(PathBuf::from).unwrap_or_else(default_data_dir);
    let web_dir = arg("--web")
        .or_else(|| std::env::var("AMIRUST_WEB").ok())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("apps/web/dist"));

    let store = Store::new(&data_dir);
    if let Err(e) = store.ensure() {
        eprintln!("Gagal menyiapkan direktori data {}: {e}", data_dir.display());
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    println!("AmiRust server: http://{addr}");
    println!("Data dir: {}", data_dir.display());
    println!("Web dir : {}", web_dir.display());
    if let Err(e) = ab_server::serve(addr, store, web_dir).await {
        eprintln!("Server error: {e}");
        std::process::exit(1);
    }
}
