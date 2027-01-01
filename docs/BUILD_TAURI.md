# Panduan Build Native Tauri 2 (Desktop)

Dokumen ini menjelaskan langkah demi langkah membangun aplikasi desktop **AmiRust** (Tauri 2) di Linux, macOS, dan Windows, termasuk alur paling nyaman untuk **utak-atik UI** (Svelte) lalu melihat hasilnya di jendela desktop.

- Kode desktop: `apps/desktop/src-tauri`
- Frontend: `apps/web` (Svelte 5 + Vite + TypeScript)
- Konfigurasi: `apps/desktop/src-tauri/tauri.conf.json`
- CI: `.github/workflows/desktop.yml`

> **Penting:** `cargo tauri build` **tidak** membangun frontend otomatis (`beforeBuildCommand` sengaja kosong). Selalu jalankan `npm run build` di `apps/web` terlebih dahulu agar `apps/web/dist` yang di-embed ke aplikasi adalah versi terbaru.

---

## 1. Prasyarat

### Semua OS
- **Rust** stable (`rustup`): `rustup default stable`
- **Node.js 20+** dan npm
- **Tauri CLI v2**:
  ```bash
  cargo install tauri-cli --version "^2" --locked
  # verifikasi
  cargo tauri --version
  ```
- Repo sudah di-clone dan data saham tersedia di `data/` (atau akan diambil lewat UI).

### Linux (Ubuntu/Debian)
```bash
sudo apt-get update
sudo apt-get install -y \
  libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
  librsvg2-dev libayatana-appindicator3-dev patchelf \
  build-essential curl wget file libssl-dev
```
- Fedora: `sudo dnf install webkit2gtk4.1-devel gtk3-devel libsoup3-devel librsvg2-devel libappindicator-gtk3-devel patchelf openssl-devel`
- Arch: `sudo pacman -S webkit2gtk-4.1 gtk3 libsoup3 librsvg appindicator-gtk3 patchelf`

### macOS
```bash
xcode-select --install
```
Tidak ada dependensi sistem tambahan. Bundle `.dmg` dibuat untuk arsitektur mesin saat ini (Apple Silicon atau Intel). Untuk universal:
```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo tauri build --target universal-apple-darwin
```
(Penandatanganan/notarization opsional; tanpa itu aplikasi tetap bisa dibuka dengan klik kanan → Open.)

### Windows
- Install **Visual Studio Build Tools** (workload "Desktop development with C++") + Windows SDK.
- Rust toolchain `stable-x86_64-pc-windows-msvc`.
- WebView2 Runtime (sudah ada di Windows 10/11; konfigurasi memakai `downloadBootstrapper`).
- NSIS dan WiX Toolset biasanya diunduh otomatis oleh Tauri saat build. Pastikan PowerShell tersedia.

---

## 2. Build cepat (semua OS)

Jalankan dari root repo:

```bash
# 1) Build frontend → apps/web/dist
cd apps/web
npm ci --no-audit --no-fund
npm run build
cd ../..

# 2) Build & bundle desktop
cd apps/desktop/src-tauri
cargo tauri build
```

Hasil bundle ada di **`apps/desktop/src-tauri/target/release/bundle/`** (folder `target` terpisah karena crate desktop punya workspace sendiri):

| OS | Output |
|---|---|
| Linux | `bundle/deb/*.deb`, `bundle/appimage/*.AppImage` |
| macOS | `bundle/dmg/*.dmg`, `bundle/macos/AmiRust.app` |
| Windows | `bundle/nsis/*.exe`, `bundle/msi/*.msi` |

Binary mentah (tanpa installer): `apps/desktop/src-tauri/target/release/amirust-desktop` (di Windows `.exe`).

Untuk build debug yang lebih cepat (tanpa bundling):
```bash
cd apps/desktop/src-tauri
cargo tauri dev
```
`cargo tauri dev` tetap membutuhkan `apps/web/dist` yang sudah ada.

---

## 3. Alur mengembangkan / mengubah UI (direkomendasikan)

Ada dua mode yang bisa dipakai bergantian:

### Mode A — Hot reload di browser (paling cepat, untuk iterasi tampilan)
Terminal 1 (API + data):
```bash
cd amirust
cargo run -p ab-server            # http://127.0.0.1:8787
```
Terminal 2 (Vite dev server, proxy `/api` → `127.0.0.1:8787`):
```bash
cd amirust/apps/web
npm run dev                       # http://127.0.0.1:5173
```
Buka `http://127.0.0.1:5173`. Setiap simpan file `.svelte/.ts` langsung ter-reload. Semua fitur UI (chart, backtest, optimasi, ekspor, dll.) berjalan sama seperti di desktop karena memakai API server yang sama.

### Mode B — Verifikasi di jendela Tauri
Setelah UI terasa benar di Mode A:
```bash
cd apps/web && npm run build
cd ../desktop/src-tauri && cargo tauri dev
```
Jendela desktop akan menjalankan server loopback di port acak dan memuat `apps/web/dist`. Untuk melihat perubahan UI berikutnya di jendela ini, ulangi `npm run build` lalu reload jendela (tutup-buka jendela / `Ctrl+R` bila devtools aktif).

> Opsional: bila ingin hot reload langsung di dalam jendela Tauri, ubah sementara `apps/desktop/src-tauri/tauri.conf.json`:
> ```json
> "build": {
>   "frontendDist": "../../web/dist",
>   "devUrl": "http://127.0.0.1:5173",
>   "beforeDevCommand": "",
>   "beforeBuildCommand": ""
> }
> ```
> Jalankan server `cargo run -p ab-server` dan `npm run dev` di dua terminal, lalu `cargo tauri dev`. Kembalikan `devUrl` ke `null` sebelum build rilis.

### Di mana mengubah UI
- Halaman/komponen: `apps/web/src/App.svelte`, `apps/web/src/modules/*.svelte`, `apps/web/src/components/*.svelte`
- API client & tipe: `apps/web/src/lib/api.ts`, `apps/web/src/lib/types.ts`
- Gaya: `<style>` di masing-masing komponen (tema gelap)
- Build output: `apps/web/dist` (di-ignore git)

### Mengubah identitas / jendela desktop
- Nama produk, identifier, ukuran bundle, dependensi Linux, CSP: `apps/desktop/src-tauri/tauri.conf.json`
- Ukuran jendela & judul: `apps/desktop/src-tauri/src/lib.rs` (`WebviewWindowBuilder::new(...).title(...).inner_size(...)`)
- Ikon: ganti `apps/desktop/src-tauri/icons/icon.png` (1024×1024) lalu:
  ```bash
  cd apps/desktop/src-tauri
  cargo tauri icon icons/icon.png
  ```
- Menu **File → Import CSV / Export PDF / Quit**: `src/lib.rs` (`MenuBuilder`, event `amirust-menu-import` / `amirust-menu-export`)

---

## 4. Data pada aplikasi desktop

Saat start, desktop menentukan direktori data (`crates/ab-server/src/desktop.rs`):

1. Jika env **`AMIRUST_DATA_DIR`** diisi → pakai itu.
2. Selain itu → `app_data_dir()` milik OS (mis. Linux `~/.local/share/com.amirust.desktop`, macOS `~/Library/Application Support/com.amirust.desktop`, Windows `%APPDATA%\com.amirust.desktop`).
3. Jika app data belum berisi CSV/meta dan folder `data/` relatif terhadap direktori kerja ada → data lokal **disalin otomatis** (migrasi sekali; data yang sudah ada di app data tidak ditimpa).

Untuk pengembangan, arahkan ke data repo agar selalu sinkron:
```bash
# Linux/macOS
AMIRUST_DATA_DIR="$PWD/data" cargo tauri dev
# PowerShell
$env:AMIRUST_DATA_DIR="C:\path\ke\amirust\data"; cargo tauri dev
```
Untuk membawa data ke mesin pengguna tanpa env, taruh data di app data dir atau jalankan installer dari folder yang memuat `data/`.

Lokasi build frontend yang dipakai desktop dapat dioverride dengan env **`AMIRUST_WEB`** (harus berisi `index.html`).

Fitur lain: **single-instance** (lock `.amirust.lock` di direktori data; instance kedua langsung keluar) dan server bind hanya ke loopback port acak.

---

## 5. Build rilis lewat GitHub Actions

Workflow `.github/workflows/desktop.yml` berjalan pada `workflow_dispatch` dan push tag `v*`:

1. Matrix `ubuntu-latest`, `macos-latest`, `windows-latest`.
2. Install dependensi WebKitGTK di Linux, Rust, Node 20.
3. `npm ci && npm run build` di `apps/web`.
4. `cargo install tauri-cli --version "^2" --locked`.
5. `cargo tauri build` di `apps/desktop/src-tauri`.
6. Unggah artefak `amirust-desktop-<os>`.

Cara merilis:
```bash
git tag v0.1.0
git push origin v0.1.0
```
Lalu unduh artefak dari tab **Actions**. Contoh build lokal sama persis dengan langkah 2 di atas.

Catatan: build di CI **tidak ditandatangani**. Untuk distribusi publik sungguhan, tambahkan code signing macOS (Developer ID + notarization) dan Windows (sertifikat Authenticode) — keduanya butuh secret di repo.

---

## 6. Troubleshooting

| Gejala | Penyebab & solusi |
|---|---|
| `gdk-3.0 not found`, `webkit2gtk-4.1` missing | Dependensi Linux belum terpasang → jalankan perintah apt/dnf/pacman di §1. |
| Aplikasi menampilkan layar putih / 404 | `apps/web/dist` belum dibangun atau kosong → `cd apps/web && npm run build`, lalu build ulang. Cek juga `AMIRUST_WEB`. |
| `cargo tauri: no such command` | Tauri CLI belum terpasang di `~/.cargo/bin` → `cargo install tauri-cli --version "^2" --locked` dan pastikan `~/.cargo/bin` ada di `PATH`. |
| Error `failed to find a valid icon` | Jalankan `cargo tauri icon icons/icon.png` di `apps/desktop/src-tauri`. |
| Build gagal di Windows terkait linker | Visual Studio C++ Build Tools belum lengkap; pasang workload Desktop development with C++. |
| Aplikasi langsung tertutup | Instance lain masih berjalan (single-instance lock) atau hapus `data/.amirust.lock` jika proses lama sudah mati. |
| Data tidak muncul di desktop tetapi ada di web | Desktop memakai `app_data_dir`, bukan `data/` repo. Set `AMIRUST_DATA_DIR` atau salin data ke app data dir. |
| `npm ci` gagal | Pastikan Node 20+ dan `apps/web/package-lock.json` ada. |
| Perubahan UI tidak muncul di desktop | Lupa `npm run build` di `apps/web` sebelum `cargo tauri build/dev`. |

---

## 7. Verifikasi tanpa GUI

Build native tidak selalu bisa dilakukan di sandbox/CI tanpa dependensi sistem, tetapi bagian non-GUI bisa diuji:

```bash
cargo test --workspace                 # termasuk helper desktop (data dir, lock, listener)
cd apps/web && npm run build
```
Jika toolchain Tauri lengkap:
```bash
cd apps/desktop/src-tauri && cargo check
```
