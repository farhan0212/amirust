# Panduan Pengguna AmiRust

AmiRust adalah aplikasi analisis & backtest teknikal saham **IDX** (harian, IDR) dengan engine Rust yang reproducible dan GUI web modern. Ada tiga cara memakai:

1. **Web lokal** (Rust server + browser) — cara termudah.
2. **Desktop** (Tauri 2) — lihat [`BUILD_TAURI.md`](BUILD_TAURI.md).
3. **CLI headless** — lihat [`CLI.md`](CLI.md).

---

## 1. Menjalankan aplikasi (mode web)

Dari root repo:
```bash
./run.sh
# atau
cargo run -p ab-server
```
Lalu buka **http://127.0.0.1:8787**.

Prasyarat: Rust stable, Node 20+ (hanya untuk build frontend), dan data saham di `data/`. `run.sh` membangun frontend jika `apps/web/dist` belum ada.

### Mode pengembangan (hot reload)
```bash
# terminal 1
cargo run -p ab-server            # API :8787
# terminal 2
cd apps/web && npm run dev        # Vite :5173, proxy /api ke :8787
```
Buka `http://127.0.0.1:5173`.

### Menjalankan tes
```bash
cargo test --workspace
```

---

## 2. Data saham

- Data tersimpan di `data/<SYMBOL>.csv` + `data/<SYMBOL>.meta.json`; riwayat run di `data/runs/<id>.json`.
- Repo ini membawa ±909 saham IDX (Yahoo Finance, mode **adjusted**, 2020-01-02 s.d. 2026-12-30).
- **Ambil dari Yahoo:** panel kiri → kolom kode → tombol ambil/fetch (input `BBCA` otomatis menjadi `BBCA.JK`; `IHSG` menjadi `^JKSE`). Mode adjusted (total return) atau raw.
- **Impor CSV:** tombol/tempel CSV. Format diterima: delimiter `,` `;` atau tab; header ID/EN (`Tanggal/Date`, `Open/Buka`, `High/Tertinggi`, `Low/Terendah`, `Close/Tutup`, `Volume`); tanggal `YYYY-MM-DD`, `DD/MM/YYYY`, `YYYYMMDD`; desimal koma dan pemisah ribuan didukung. Data di-dedupe, diurutkan, dan divalidasi OHLC.
- **Benchmark:** `IHSG` dipakai jika tersedia; bisa diganti di form pengaturan.
- **Hapus simbol:** lewat API `DELETE /api/symbols/:symbol` atau CLI `amirust delete <SYMBOL>`.

---

## 3. Antarmuka utama

Layout 3 kolom + panel hasil bawah:

| Area | Isi |
|---|---|
| Kiri | Watchlist simbol, daftar strategi, riwayat run |
| Tengah | Chart candlestick + volume, overlay indikator, marker entry/exit, kurva ekuitas & drawdown |
| Kanan | Pengaturan backtest (mode, strategi/formula, biaya, slippage, sizing, timing, periode, benchmark) |
| Bawah | Tab hasil: Ringkasan (KPI), Trade, Order, Per Simbol (portofolio), Optimasi, Walk-Fwd, Monte Carlo |

- Klik baris trade → chart melompat dan menyorot trade tersebut. Untuk trade portofolio simbol lain, chart simbol otomatis dimuat.
- Shortcut `Ctrl+Enter` menjalankan backtest.
- Bahasa Indonesia, format Rupiah/angka Indonesia.

---

## 4. Strategi & formula

### Strategi bawaan
`buy_hold`, `sma_cross`, `ema_cross`, `rsi_reversion`, `donchian_breakout`, `macd_cross`. Parameter diatur lewat slider/input; daftar lengkap juga ada di CLI `amirust strategies`.

### Formula AFL-like
Tulis di editor formula. Contoh:
```text
function TrendSignal() {
    fast = Optimize("fast", 10, 5, 25, 5);
    slow = Optimize("slow", 30, 20, 80, 10);
    return Cross(MA(C, fast), MA(C, slow));
}
Buy  = TrendSignal();
Sell = Cross(MA(C, slow), MA(C, fast));
ApplyStop(stopTypeLoss, stopModePercent, 8);
SetTradeDelays(1, 1, 1, 1);
BuyPrice = Open;
PositionSize = -100;   // negatif = % ekuitas, positif = nominal IDR
```
Referensi lengkap bahasa, indikator, direktif, multi-simbol, dan Custom Backtester ada di [`FORMULA.md`](FORMULA.md). Error sintaks/runtime tampil dengan `baris X, kolom Y` di bawah editor.

Template siap pakai tersedia di UI (SMA Cross + Optimize, RSI Reversion, Breakout + ATR trailing stop, Loop + fungsi + stop loss, RSI + Stochastic + ADX, Trade delay + BuyPrice, Scaling multi-leg, Custom backtester `actionPortfolio`/`actionBacktest`).

### Mengisi pengaturan backtest
- **Modal awal** (default Rp 100.000.000).
- **Komisi:** persen per sisi (preset IDX beli 0,15% / jual 0,25%), fixed per trade, per share, tiered (maks 5 tier + default), atau none; `min_fee`/`max_fee`.
- **Slippage:** persen, tick IDX, bps, atau none.
- **Sizing:** `% ekuitas`, nominal tetap IDR, atau jumlah lembar; lot IDX 100 lembar (dibulatkan ke bawah).
- **Timing eksekusi:** `next_open` (default, anti look-ahead), `next_close`, `same_close` (dilabeli berisiko bias).
- **Periode** awal/akhir dan **benchmark**.
- Opsi lanjutan (komisi tiered, margin/futures, opsi eksekusi T2.2, order limit/stop, dll.) dapat diaktifkan lewat formula `SetOption`/`SetTradeDelays`/direktif atau field `config` API.

---

## 5. Mode Single Simbol vs Portofolio

Toggle **Single Simbol / Portofolio** di panel Pengaturan.

### Single Simbol
Backtest satu simbol dengan sinyal vektor/series. Mendukung long & short, `ApplyStop`, order Limit/Stop/StopLimit + partial fill, force-close di bar terakhir.

### Portofolio
1. Pilih universe: centang simbol di watchlist atau ketik `BBCA, BBRI, BMRI`.
2. Atur:
   - **Mode**: `Regular`, `RawMulti` (pyramiding/leg dari sinyal entry searah; `Raw`/`Raw2`/`Raw2Multi` dipetakan ke `RawMulti`), `Rotational` (ganti posisi terburuk dengan kandidat ber-skor lebih baik).
   - `max_open_positions`, `max_open_long`, `max_open_short`, `max_ranked`, `worst_rank_held` (1 = terbaik).
   - `separate_long_short_rank` (ranking long/short terpisah) dan toggle rotasional.
   - **AllowPositionShrinking** (default false = tolak entry bila kas kurang).
3. Semantik loop per bar:
   - Kalender gabungan semua simbol; simbol tanpa bar di tanggal t tidak diproses.
   - Exit yang jatuh tempo diproses lebih dulu, lalu entry kandidat diurutkan berdasarkan `PositionScore` (turun; tie-break urutan universe).
   - Slot yang dibebaskan exit di bar yang sama boleh dipakai entry; entry tidak boleh dieksekusi pada bar yang sama dengan sinyal (delay default 1).
   - Ukuran posisi dari ekuitas portofolio saat itu (`PositionSize`/sizing).
4. **Scaling multi-leg:** isi `ScaleIn` / `ScaleOut` (boolean series) di formula. `ScaleIn` menambah leg searah tanpa memakai slot baru; `ScaleOut` menutup seluruh posisi simbol (alasan exit `scale_out`). Tiap leg dicatat sebagai trade saat posisi ditutup; PnL total = jumlah PnL leg.
5. Hasil: KPI & ekuitas gabungan + benchmark, tab **Per Simbol** (`bars`, `trades`, `wins`, `win_rate`, `net_pnl`, `profit_factor`, `commission`, `slippage`, `gross_profit`, `gross_loss`, `expectancy`, `avg_win/loss`, `largest_win/loss`, `avg_holding_bars`), kolom **Leg** (`1/2`, `2/2`) dan **Avg Entry**.

---

## 6. Order & eksekusi realistis

Lewat `config.order_execution` (API) atau direktif formula:
- Tipe order per sisi: `Market` (default), `Limit`, `Stop`, `StopLimit` — `BuyOrderType/SellOrderType/ShortOrderType/CoverOrderType` (0..3) dan `BuyLimitPrice`/`BuyStopPrice` dst.
- Masa berlaku: `Day` / `GTC` (`MaxPendingBars`).
- Partial fill berbasis partisipasi volume bar: `MaxVolumePercent`, `MinFillQty`, `AllowPartialFills`.
- Aturan harga: Buy Limit gap di bawah limit diisi di `open` (price improvement), selain itu di `limit`; Buy Stop gap di atas stop diisi di `open`; StopLimit konservatif (stop tersentuh lalu limit tersedia di bar yang sama).
- Semua order pending tercatat di `BacktestResult.orders` (state, qty terisi, fill, alasan expired/rejected) dan tampil di tab **Order** UI serta ekspor CSV order.

---

## 7. Stop lanjutan (`ApplyStop`)

```text
ApplyStop(stopType, stopMode, amount[, exitAtStop, volatile, reentryDelay, validFrom, validTo, activationFloor])
```
- `stopTypeLoss=0`, `stopTypeProfit=1`, `stopTypeTrailing=2`, `stopTypeNBar=3`.
- `stopModeDisable=0`, `stopModePercent=1`, `stopModePoint=2`, `stopModeBars=3`.
- `amount` skalar atau array per-bar (mis. `2 * ATR(14)`); NaN/0 = nonaktif di bar itu.
- `ExitAtStop`: `1` = cek High/Low, isi di level stop (gap → open); `0` = cek close vs level, isi di close; `2` = cek High/Low tapi isi di open bar berikutnya.
- `Volatile` (default true), `ReentryDelay` (blokir entry N bar), `ValidFrom/ValidTo` (offset bar dari entry, 0 = tak dibatasi), `ActivationFloor` (%/poin profit sebelum stop aktif).
- Trailing ratchet tanpa look-ahead.
- `SetStopPrecedence(loss, profit, trailing, nbar[, ruin])` — default ruin → loss → profit → trailing → N-bar.
- Kode alasan exit trade: `1` regular, `2` max loss, `3` profit target, `4` trailing, `5` N-bar, `6` ruin.

Opsi eksekusi T2.2 (via formula/`config`): `PriceBoundChecking`, `AllowSameBarExit`, `ReverseSignalForcesExit`, `HoldMinBars/Days`, `MaxTraded` (+`max_traded_hits`), `SettlementDelay`, `EarlyExitBars/Days/Fee`, `DisableRuinStop`.

---

## 8. Metrik yang dihasilkan

- Dasar: total return, CAGR, volatilitas, Sharpe, Sortino, Calmar, max drawdown + durasi + tanggal, exposure, turnover, jumlah trade, win rate, profit factor, expectancy, avg/largest win/loss, avg holding, total komisi, total slippage, realized PnL, benchmark return, alpha, beta, korelasi.
- AmiBroker: K-Ratio, Ulcer Index, UPI, Standard Error, Risk/Reward, Risk Adjusted Return, Net Risk Adjusted Return, Recovery Factor, Payoff Ratio, Expectancy %, Sharpe of Trades, Max Trade Drawdown, Max Consecutive Wins/Losses, Avg Win/Loss Ratio, Bars in Largest Win/Loss.
- `SplitMetrics` All/Long/Short; `custom_metrics` dari `AddCustomMetric`.
- Output: equity curve + benchmark, drawdown, daftar trade (leg/avg entry), return bulanan & tahunan, overlay sinyal, manifest run (SHA-256 data + config + strategi + versi engine) untuk reproduktifitas.

---

## 9. Optimasi, Walk-Forward, Monte Carlo

### Grid search / Optimize
- Tab **Optimasi**: pilih parameter & rentang, objektif (`sharpe` default, `cagr`, `total_return`, `sortino`, `calmar`, `profit_factor`, `expectancy`, `final_equity`, atau `custom:<nama>`), `min_trades`, batas kombinasi (default 2000).
- Formula dengan `Optimize("fast", 10, 5, 25, 5)` mendeteksi rentang otomatis; `Param()` alias.
- Hasil diurutkan, heatmap 2D bisa diklik untuk menerapkan parameter dan menjalankan ulang backtest.
- Opsi non-exhaustive `smart` deterministik (seed), `Optimize.csv` lewat CLI `--out-csv`.
- **Optimizer eksternal (T5.6):**
  ```text
  OptimizerSetEngine("spso");          // spso | trib | cmae | <nama plugin> | jsonl:<perintah>
  OptimizerSetOption("MaxEval", 200);
  OptimizerSetOption("Runs", 5);       // opsi tak dikenal → error saat optimasi
  ```
  - Engine bawaan Rust deterministik dengan seed: `spso` (SPSO 2007), `trib` (adaptive PSO), `cmae` (CMA-ES + restart). Kandidat kontinu dipetakan ke grid `Optimize()` (step).
  - Plugin shared library C ABI (`OptimizerInit/SetOption/Run/Finalize`, header `crates/ab-optimize/optimizer_plugin.h`, contoh `crates/ab-optimize/examples/plugin_simple/`) dimuat via `libloading` dari `data/optimizers/`, `AMIRUST_OPTIMIZER_PATH`, atau `$AMIRUST_DATA_DIR/optimizers`. **Plugin adalah kode dipercaya dan dimuat in-process.**
  - Proses eksternal `jsonl:<perintah>` memakai protokol JSON-lines stdin/stdout (`init` → `eval`/`score` → `done`) dengan timeout & `MaxEval`.
  - Default tanpa direktif = grid/`smart` lama, tidak berubah.

### Walk-Forward Analysis
- Window rolling/anchored: `in_sample_bars`, `out_sample_bars`, `step_bars` (step ≥ oos), `anchored`, objektif, `min_trades`, `max_combinations`.
- Optimasi ulang tiap in-sample, uji parameter terbaik out-of-sample, kurva OOS dirantai dengan modal berjalan, metrik OOS gabungan + efisiensi OOS/IS per window.
- Mendukung multi-simbol (`symbols` di API / `--symbols` di CLI) dan formula `Optimize()`.

### Monte Carlo
- Metode: `daily_returns` (bootstrap return harian), `trade_bootstrap` (urutan trade), `position_size` (acak ukuran posisi `pos_size_shares/value/pct_equity`), `equity_changes` (resample perubahan ekuitas), opsi `negative_drawdown`.
- Deterministik dengan seed; distribusi total return, max drawdown, ekuitas akhir (P5/P25/P50/P75/P95/mean), probabilitas profit, P(DD > 20%/30%), histogram; metrik `mc_car`, `mc_drawdown_pct`.

---

## 10. Ekspor laporan

Tombol di UI atau endpoint/CLI:
- **HTML mandiri** — inline CSS + SVG kurva ekuitas/benchmark & drawdown, KPI, trade, heatmap bulanan, return tahunan, manifest + JSON.
- **HTML bundle** (`html_bundle`) — direktori `index/stats/trades/formula/settings/symbols/montecarlo` + `manifest.json` (CSS inline, tanpa zip).
- **PDF native** (`printpdf`, tanpa browser) — halaman judul/manifest, KPI, metrik kustom, grafik ekuitas/drawdown vektor, heatmap bulanan, statistik per simbol, tabel trade berhalaman, formula & setelan, peringatan. Font Helvetica; karakter non-ASCII dinormalisasi.
- **CSV** — daftar trade (termasuk `symbol`, `leg` untuk portofolio), kurva ekuitas (+benchmark), order.
- **JSON** — hasil lengkap.

---

## 11. Scan & Explore

Formula khusus:
```text
Filter = Cross(MA(C,5), MA(C,20));
AddColumn(C, "Close", 1.2);
AddTextColumn("sinyal", "Keterangan", 1.0);
SetSortColumns(-3);          // urut kolom
```
- **Scan** memakai `Buy/Sell` atau `Filter`.
- **Explore** memakai `Filter`, `AddColumn`, `AddTextColumn`, `SetSortColumns`.
- Tersedia via API `POST /api/scan`, `POST /api/explore`, dan CLI `scan`/`explore`.

---

## 12. Custom Backtester Interface (G11)

Aktif hanya jika formula memuat cabang `Status("action") == actionPortfolio` atau `actionBacktest`. Tanpa itu engine default dipakai persis seperti sebelumnya.

```text
if (Status("action") == actionPortfolio) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        bo.HandleStops();
        bo.ProcessTradeSignals(i);
    }
    bo.PostProcess();
}
```
- Objek `Backtester`: properti read-only `Cash/Equity/InitialEquity/PositionCount/LongCount/ShortCount/Bars/Symbol/Symbols/Stats`; metode `PreProcess()`, `HandleStops()`, `ProcessTradeSignals(bar)` (idempoten per bar), `PostProcess()`, `GetFirstTrade/GetNextTrade`, `GetFirstOpenPos/GetNextOpenPos`, `GetFirstSignal/GetNextSignal`, `EnterTrade/ExitTrade/ScaleTrade/CancelPendingOrders`.
- Objek `Trade/OpenPos/Signal/Stats` read-only; menulis properti → error runtime.
- `AddCustomMetric(nama, nilai, combineSum|combineMax|combineMin|combineAvg|combineLast)` → `custom_metrics`, laporan HTML/PDF, `Optimize.csv`, dan objektif `custom:<nama>`.
- Script default identik dengan engine default single-symbol & portofolio (diuji kesetaraan).

---

## 13. Multi-simbol di formula (G12)

- `Foreign(symbol, field[, default])`, `SetForeign(symbol[, field, priceField])`, `SetForeign()` untuk restore — diselaraskan ke kalender base (forward-fill, NaN sebelum bar pertama, tanpa look-ahead). Simbol hilang → warning di manifest (`Foreign`) / error runtime (`SetForeign`).
- `StaticVarGet/Set/SetText/GetText/Remove/Add/GetAt/SetAt/Inc` — state per-run, dibagi lintas simbol, direset tiap backtest/scan/explore.
- `AddToComposite(array, "~Nama", field, flags)` — virtual symbol store per-run, dibaca via `Foreign("~Nama","C")`, tidak menulis ke `data/`.
- `Plot` / `PlotShapes` untuk overlay/marker; `Status("action")` + konstanta `actionBacktest/actionPortfolio/actionExplore/actionScan/actionIndicator`.

---

## 14. Riwayat run

- Setiap run yang disimpan tersimpan di `data/runs/<id>.json` beserta manifest.
- Panel kiri menampilkan riwayat run; `GET /api/runs`, `GET /api/runs/:id` (ID boleh prefiks 12 karakter pertama), CLI `amirust runs`, `amirust show-run <ID>`.

---

## 15. Keterbatasan yang diketahui

- Data bawaan berasal dari Yahoo Finance **adjusted** — hasil belum tentu identik dengan AmiBroker.
- Intraday, dividend/split events eksplisit, ARA/ARB, dan suspensi belum didukung (model waktu harian).
- `BacktestMode` `Raw`, `Raw2`, `Raw2Multi` dipetakan ke `RawMulti`.
- Replay bar-by-bar, run compare, dan stress test fee/slippage otomatis **belum ada**.
- Build desktop native harus dijalankan di mesin dengan dependensi WebKitGTK/Tauri; lihat [`BUILD_TAURI.md`](BUILD_TAURI.md).
- Plugin optimizer adalah kode dipercaya yang dimuat in-process (tidak di-sandbox).
