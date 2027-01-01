# Arsitektur & Struktur Proyek

AmiRust adalah workspace Rust (9 crate) + frontend Svelte 5 + aplikasi desktop Tauri 2. Fokus utama: **engine backtest harian IDX yang akurat, reproducible, dan anti look-ahead**.

---

## 1. Diagram komponen

```
apps/web (Svelte 5 + Vite + Lightweight Charts)
   │  HTTP /api
   ▼
crates/ab-server (axum) ──► crates/ab-engine ──► crates/ab-strategy ──► crates/ab-indicators
   │                          │                        │
   │                          ├──► crates/ab-core ◄───┴──► crates/ab-data
   │                          └──► crates/ab-optimize
   └──► crates/ab-report (HTML/CSV/JSON/PDF)
apps/desktop/src-tauri (Tauri 2) ── menjalankan ab-server loopback + webview
crates/ab-cli (binary amirust) ── memakai crate yang sama tanpa GUI
```

Semua produk (web, desktop, CLI) memakai crate library yang sama sehingga hasil identik.

---

## 2. Crate

| Crate | Tanggung jawab | File kunci |
|---|---|---|
| `ab-core` | Tipe inti: `Bar`, `Instrument`, `BacktestConfig`, `CommissionModel`, `SlippageModel`, `SizingModel`, `ExecutionTiming`, `PortfolioConfig`, `OrderType/TimeInForce/OrderState`, `RunManifest`, util waktu & tick IDX | `src/lib.rs` |
| `ab-indicators` | SMA, EMA, RSI (Wilder), ATR, MACD, HHV, LLV, StdDev, Cross, Shift | `src/lib.rs` |
| `ab-strategy` | Strategi bawaan + interpreter formula AFL-like (lexer, parser, AST, eval, directives, builtins, state per-run, objek, multi-simbol) | `src/lib.rs`, `formula/*`, `backtester.rs` |
| `ab-engine` | Simulator single-symbol (`lib.rs`), loop portofolio (`portfolio.rs`), mesin eksekusi & order (`execution.rs`), Custom Backtester host (`custom.rs`), metrik (`metrics.rs`) | `src/*.rs`, `tests/*.rs` |
| `ab-optimize` | Grid/smart search, walk-forward, Monte Carlo, optimizer eksternal Rust (`engines.rs`), plugin C ABI (`plugin.rs`) | `src/lib.rs`, `engines.rs`, `plugin.rs`, `examples/plugin_simple/` |
| `ab-report` | Laporan HTML mandiri, `html_bundle`, CSV trade/ekuitas/order, JSON, PDF native (`pdf.rs`) | `src/lib.rs`, `src/pdf.rs` |
| `ab-data` | Store lokal CSV + meta, importer CSV/ASCII, adapter Yahoo Finance, run store | `src/lib.rs`, `src/store.rs` |
| `ab-cli` | Binary `amirust` — semua perintah headless | `src/main.rs` |
| `ab-server` | Library axum (`build_router`, `serve_listener`, `serve`) + helper desktop (`desktop.rs`) + binary tipis `amirust-server` | `src/lib.rs`, `main.rs`, `desktop.rs` |

### Crate eksternal kecil
- `crates/ab-optimize/optimizer_plugin.h` — ABI plugin optimizer (`OptimizerInit/SetOption/Run/Finalize`).
- `.github/workflows/desktop.yml` — CI build Tauri 3 OS.

---

## 3. Alur data

1. **Ingest**: CSV importer / Yahoo adapter → `data/<SYMBOL>.csv` + `data/<SYMBOL>.meta.json`.
2. **Konfigurasi**: `StrategySelection` (`builtin` atau `formula`) + `BacktestConfig` (+ `PortfolioConfig`, `OrderExecutionConfig` opsional).
3. **Sinyal**: `ab-strategy` mengevaluasi strategi per simbol. Formula multi-simbol memakai `SeriesContext` yang diselaraskan ke kalender base (forward-fill, NaN sebelum bar pertama, tanpa look-ahead). `StaticVar*`/`AddToComposite` disimpan di `RunState` per-run.
4. **Eksekusi**:
   - Single-symbol: `ab_engine::run_backtest_with_series` — event-driven per bar; timing; order pending; stop; komisi/slippage; sizing; force-close.
   - Portofolio: `ab_engine::portfolio::run_backtest_portfolio` — kalender gabungan, exit dulu, ranking `PositionScore`, slot long/short, `RawMulti`, `Rotational`, scaling multi-leg.
   - Custom Backtester: `ab_engine::custom` menjalankan script `actionPortfolio`/`actionBacktest` di atas lifecycle/mesin eksekusi yang sama.
5. **Hasil**: `BacktestResult` (metrik, equity curve + benchmark, trades, orders, custom_metrics, manifest). Disimpan di `data/runs/<id>.json`.
6. **Keluar**: UI (Svelte), CLI JSON, laporan HTML/PDF/CSV, optimizer/MC/WFA memakai hasil engine yang sama.

### Manifest & reproduktifitas
Setiap run menyimpan SHA-256 data bar + config + strategi + versi engine, sumber data (`data_source`), status `adjusted`, benchmark & hash-nya, nilai efektif `InitialEquity`/`RoundLotSize`, opsi eksekusi, engine optimizer, dll.

---

## 4. Frontend

```
apps/web/src/
├─ App.svelte                # layout 3 kolom + state global
├─ main.ts / app.css
├─ lib/
│  ├─ api.ts                 # wrapper fetch ke /api
│  └─ types.ts               # tipe respons
├─ modules/
│  ├─ ChartModule.svelte     # candlestick + overlay + marker trade
│  ├─ BacktestModule.svelte  # panel pengaturan + editor formula
│  ├─ ResultsModule.svelte   # tab hasil
│  ├─ WatchlistModule.svelte # data simbol
│  └─ HistoryModule.svelte   # riwayat run
└─ components/
   ├─ CandleChart.svelte, EquityChart.svelte, DrawdownChart.svelte
   ├─ ResultsPanel.svelte, RobustnessPanel.svelte
```
`vite.config.ts` mem-proxy `/api` ke `http://127.0.0.1:8787` saat dev. Build ke `apps/web/dist`.

---

## 5. Desktop (Tauri 2)

`apps/desktop/src-tauri/src/lib.rs`:
1. Tentukan direktori data (`AMIRUST_DATA_DIR` atau `app_data_dir`, migrasi dari `data/` lokal).
2. Bind loopback port acak (`127.0.0.1:0`), spawn `ab_server::serve_listener`.
3. Single-instance lock `.amirust.lock`.
4. Menu **File → Import CSV / Export PDF / Quit** (mengirim event JS ke webview).
5. Webview memuat `http://127.0.0.1:<port>` dengan CSP loopback + websocket.

Detail build: [`BUILD_TAURI.md`](BUILD_TAURI.md).

---

## 6. Data & penyimpanan

- `data/<SYMBOL>.csv` + `.meta.json` (909 simbol IDX, Yahoo adjusted 2020–2026).
- `data/runs/<id>.json` (di-ignore git; dibuat saat `--save`/POST backtest).
- `data/optimizers/` (plugin optimizer, opsional).
- `data/composites/` (bila ekspor composite dilakukan).

---

## 7. Tes

```bash
cargo test --workspace
```
Mencakup:
- `ab-core`: serde config, mode backtest, dll.
- `ab-data`: importer CSV, store.
- `ab-engine`: unit (eksekusi, stop, metrik, order, opsi akuntansi) + `tests/portfolio.rs` (loop portofolio, scaling, rotasi, benchmark, `symbol_stats`) + `tests/custom.rs` (G11 kesetaraan & API low-level).
- `ab-indicators`, `ab-optimize` (grid, WFA, MC, engine luar, plugin/jsonl), `ab-report` (HTML, escaping, CSV, JSON, PDF), `ab-server` (endpoint portofolio, desktop helper), `ab-strategy` (formula, multi-simbol G12, objek G11).

Frontend:
```bash
cd apps/web && npm run build
```
CI desktop: `.github/workflows/desktop.yml`.

---

## 8. Konvensi & keamanan

- Semua field config publik baru memakai `#[serde(default)]` agar run lama tetap terbaca.
- Fitur baru harus **opt-in**; baseline backtest default tidak berubah.
- Server bind loopback dan memeriksa `Origin`.
- Plugin optimizer adalah kode dipercaya yang dimuat in-process (tidak ada sandbox/timeout untuk plugin; timeout hanya untuk engine `jsonl`).
- Tidak ada akses internet di runtime/tes selain aksi fetch Yahoo yang dipicu pengguna.
