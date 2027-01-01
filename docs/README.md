# Dokumentasi AmiRust

Indeks dokumentasi. Untuk ringkasan fitur dan status proyek, lihat [`../README.md`](../README.md).

| Dokumen | Isi |
|---|---|
| [PANDUAN_PENGGUNAAN.md](PANDUAN_PENGGUNAAN.md) | Cara pakai aplikasi web/desktop: data, UI, single vs portofolio, stop, order, metrik, optimasi, WFA, Monte Carlo, laporan, scan/explore, custom backtester, keterbatasan |
| [BUILD_TAURI.md](BUILD_TAURI.md) | Langkah demi langkah build native desktop Tauri 2 (Linux/macOS/Windows), alur utak-atik UI, data desktop, CI, troubleshooting |
| [CLI.md](CLI.md) | Referensi semua perintah `amirust` + contoh |
| [API.md](API.md) | Referensi endpoint HTTP `/api/*` + contoh payload/curl |
| [FORMULA.md](FORMULA.md) | Referensi bahasa formula AFL-like: sintaks, indikator, direktif, stop, order, multi-simbol, Custom Backtester, contoh |
| [ARSITEKTUR.md](ARSITEKTUR.md) | Struktur workspace, crate, alur data, frontend, desktop, penyimpanan, tes |
| [KONTRIBUSI.md](KONTRIBUSI.md) | Alur kontribusi, aturan kode, dan checklist publikasi open source |

## Mulai cepat

```bash
# Web lokal
./run.sh                          # → http://127.0.0.1:8787

# CLI
cargo run -p ab-cli -- backtest --symbol BBCA --strategy sma_cross --params fast=10,slow=30

# Tes
cargo test --workspace

# Desktop (lihat BUILD_TAURI.md)
cd apps/web && npm run build
cd ../desktop/src-tauri && cargo tauri build
```
