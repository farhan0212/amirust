# AmiRust — Backtest Saham IDX (Rust + GUI Interaktif)

Aplikasi analisis & backtest teknikal untuk saham **IDX (Bursa Efek Indonesia)**, harian, mata uang **IDR**, dengan fokus utama pada **backtest engine yang akurat dan reproducible**. Terinspirasi AmiBroker, dibangun dari nol dengan Rust + GUI web modern (Svelte 5 + Lightweight Charts).

Status: **v0.1.0 — M3, M4, sebagian M5, Fase 1 (portofolio T1.1–T1.9), Fase 2 (T2.1–T2.2), Fase 3 (T3.1–T3.2), Fase 4 (T4.1–T4.2), Fase 5 (T5.1–T5.5), T5.6 optimizer eksternal, G12 AFL multi-simbol, G11 Custom Backtester Interface, ekspor PDF native, dan kode/konfigurasi/CI packaging Tauri 2 selesai. 174 test lulus (`cargo test --workspace`).** Build native Tauri di sandbox ini tertahan dependensi sistem WebKitGTK (lihat bagian Packaging Desktop). Lihat bagian Roadmap untuk yang belum.

## Dokumentasi

- [`docs/README.md`](docs/README.md) — indeks dokumentasi lengkap.
- [`docs/PANDUAN_PENGGUNAAN.md`](docs/PANDUAN_PENGGUNAAN.md) — cara pakai UI/web, portofolio, stop, order, optimasi, laporan, scan/explore, custom backtester.
- [`docs/BUILD_TAURI.md`](docs/BUILD_TAURI.md) — langkah build native desktop Tauri 2 (Linux/macOS/Windows) + alur mengubah UI.
- [`docs/CLI.md`](docs/CLI.md) — referensi perintah `amirust`.
- [`docs/API.md`](docs/API.md) — referensi endpoint HTTP.
- [`docs/FORMULA.md`](docs/FORMULA.md) — referensi bahasa formula AFL-like.
- [`docs/ARSITEKTUR.md`](docs/ARSITEKTUR.md) — struktur crate, alur data, frontend, desktop, tes.
- [`docs/KONTRIBUSI.md`](docs/KONTRIBUSI.md) — panduan kontribusi dan checklist publikasi open source.

---

## 1. Fitur yang sudah berjalan

### Backtest engine (`crates/ab-engine`)
- Simulasi event-driven per bar harian, single-symbol, dengan sinyal vektor (jalur default; loop portofolio multi-simulasi tersedia via `config.portfolio = Some(...)`, lihat konfigurasi di bawah).
- **Timing eksekusi**: `next_open` (default, anti look-ahead), `next_close`, `same_close` (dilabeli berisiko bias di UI).
- **Order**: `Market` (default, perilaku lama), `Limit`, `Stop`, `StopLimit` per sisi lewat config `order_execution` atau formula (`BuyOrderType` dst., `BuyLimitPrice`/`BuyStopPrice` dst.). Masa berlaku `Day`/`GTC` (`MaxPendingBars`), partial fill berbasis partisipasi volume bar (`MaxVolumePercent`, `MinFillQty`, `AllowPartialFills`), order pending dicatat di `BacktestResult.orders` (state, qty terisi, fill, alasan expired/rejected) untuk single-symbol dan portofolio. Aturan: Buy Limit gap di bawah limit diisi di `open` (price improvement) selain itu di `limit`; Buy Stop gap di atas stop diisi di `open`; StopLimit konservatif (stop tersentuh lalu limit tersedia di bar yang sama). Partial fill didukung untuk entry (single-symbol & portofolio) dan exit parsial di single-symbol; exit yang terpicu di portofolio menutup seluruh posisi (perpindahan/rotasi tetap penuh). Force-close di bar terakhir tetap ada.
- **Biaya**: komisi persen per sisi (`buy_pct`, `sell_pct`, `min_fee`), fixed per trade, per-share, none; slippage persen/ticks/bps/none.
- **Sizing**: `% ekuitas`, nominal tetap IDR, jumlah lembar; lot IDX 100 lembar (dibulatkan ke bawah).
- **Preset IDX**: modal Rp 100.000.000, fee beli 0,15% / jual 0,25%, tick size IDX, kalender dari data.
- **Metrik**: total return, CAGR, volatilitas, Sharpe, Sortino, Calmar, max drawdown + durasi + tanggal, exposure, turnover, jumlah trade, win rate, profit factor, expectancy, avg win/loss, largest win/loss, avg holding, total komisi, total slippage, realized PnL, benchmark return, alpha, beta, korelasi.
- **Output**: equity curve + benchmark align, drawdown, daftar trade lengkap, return bulanan & tahunan, overlay sinyal.
- **Run Manifest** (SHA-256 data bar + config + strategi + versi engine) → reproducible; setiap run tersimpan di `data/runs/<id>.json`.
- **Konfigurasi portofolio + loop per bar (T1.1–T1.3, `crates/ab-core`, `crates/ab-strategy`, `crates/ab-engine`)**: `BacktestConfig` memakai field opsional `portfolio: Option<PortfolioConfig>` (None = jalur single-symbol, tidak berubah). `PortfolioConfig` berisi `max_open_positions` (default 1), `max_open_long`, `max_open_short`, `worst_rank_held`, `max_ranked`, `separate_long_short_rank`, `rotational`, dan `backtest_mode`. Enum `BacktestMode` (`Regular`, `Raw`, `RawMulti`, `Raw2`, `Raw2Multi`, `Rotational`); hanya `Regular`, `RawMulti`, dan `Rotational` wajib berfungsi, sisanya diperlakukan sama dengan `RawMulti` (belum diimplementasikan). Semua field memakai `#[serde(default)]` sehingga config lama (tanpa `portfolio`) tetap terbaca. Helper di `ab-strategy`: `generate_symbol_signals(symbols, selection, series)` mengevaluasi strategi per simbol (tiap simbol memakai hanya bar simbol itu, tanpa `Foreign`) dan `SignalSet::position_score()` mengembalikan skor kandidat. Loop portofolio (`ab_engine::portfolio::run_backtest_portfolio`) tersedia via `config.portfolio = Some(...)`: per bar pada kalender gabungan (timestamp semua simbol, sorted & dedup), simbol tanpa bar di t tidak diproses; exit yang jatuh tempo diproses dulu (order due, stop/N-bar via `evaluate_stops`, exit signal → target index = sinyal index + delay), lalu entry kandidat diurutkan (score turun, tie-break urutan universe; `separate_long_short_rank` memisah long/short; `max_ranked` membatasi jumlah; slot `max_open_positions`/`max_open_long`/`max_open_short`), dan entry boleh memakai slot yang dibebaskan exit di bar yang sama; entry tidak boleh dieksekusi pada bar yang sama dengan sinyal (delay default 1). Ukuran posisi dari ekuitas portofolio saat itu (hint `PositionSize`/`position_pct`/`position_amount`, else sizing model) dengan cek kas untuk buy. Indeks exit/stop/N-bar dihitung pada seri simbol masing-masing. `Raw`, `Raw2`, `Raw2Multi` diperlakukan seperti `RawMulti` (pyramiding). `Rotational`/`rotational` mengganti posisi terburuk dengan kandidat ber-skor lebih baik (exit+entry di bar yang sama, alasan exit `rotation`); `worst_rank_held` membatasi peringkat global (1=terbaik) kandidat yang boleh masuk/mengganti. Trade portofolio membawa field `symbol` (trade single-symbol lama tetap terbaca tanpa field itu).
- **Scaling multi-leg (T1.4)**: formula dapat mengisi variabel boolean series `ScaleIn` dan `ScaleOut` (mode portofolio). `ScaleIn` menambah leg posisi searah pada simbol yang sudah punya posisi — ukuran leg memakai `PositionSize`/sizing model, cek kas sama seperti entry, dan **tidak** memakai slot `max_open_positions` baru. `ScaleOut` menutup seluruh leg posisi simbol pada bar eksekusi (alasan exit `scale_out`). Setiap leg dicatat sebagai satu trade saat posisi ditutup; total PnL = jumlah PnL leg (setara harga entry rata-rata tertimbang). Tanpa `ScaleIn/ScaleOut` perilaku identik dengan sebelumnya.
- **Integrasi & kelengkapan portofolio (T1.5–T1.9)**: CLI `amirust backtest-universe --symbols BBCA,BBRI,BMRI [--max-pos N --max-long N --max-short N --max-ranked N --separate-rank]` (atau `--universe file.csv`); API `POST /api/backtest-portfolio` mengembalikan hasil backtest portofolio + `symbol_stats` per simbol + `skipped_symbols`; UI punya mode **Single Simbol / Portofolio** dengan kontrol `Regular`/`RawMulti`/`Rotational`, `max_open_positions`, `max_open_long`, `max_open_short`, `max_ranked`, `worst_rank_held`, ranking long/short terpisah, toggle rotasional, dan **AllowPositionShrinking** (default false = tolak entry bila kas kurang). Mode yang didukung: `Regular`, `RawMulti` (pyramiding/leg dari sinyal entry searah; `Raw`/`Raw2`/`Raw2Multi` dipetakan ke RawMulti), `Rotational` (ganti posisi terburuk, `worst_rank_held` membatasi rank global kandidat); nilai API `backtest_mode` memakai snake_case (`regular`, `raw_multi`, `raw2_multi`, `rotational`) dan menerima alias lama (`rawmulti`, `raw2multi`).
  - **Benchmark & manifest (T1.8)**: benchmark `IHSG` ikut dihitung pada jalur portofolio (`equity_curve.benchmark`, `benchmark_return`, `alpha`, `beta`, `correlation`); `manifest.data_source`/`adjusted` diisi dari meta simbol (bukan hardcode); `manifest.benchmark_symbol`/`benchmark_hash` terisi.
  - **Statistik per simbol**: `symbol_stats` dihitung engine (`ab_engine::SymbolStat`) dan disimpan bersama run (`GET /api/runs/:id`), berisi `bars`, rentang tanggal, `trades`, `wins`, `win_rate`, `net_pnl`, `profit_factor`, `commission`, `slippage`, `gross_profit`, `gross_loss`, `expectancy`, `avg_win`, `avg_loss`, `largest_win`, `largest_loss`, `avg_holding_bars` (termasuk simbol tanpa trade).
  - **Ekspor portofolio**: laporan HTML menampilkan tabel **Statistik per Simbol** dan kolom Simbol/Leg/Harga Entry Avg di daftar trade; CSV trade menambah kolom `symbol` dan `leg`.
  - **Trade multi-leg (T1.9)**: tiap leg trade portofolio membawa `leg_index`, `leg_count`, dan `avg_entry_price` (rata-rata tertimbang qty semua leg); UI menampilkan kolom **Leg** (`1/2`, `2/2`, badge `multi-leg`) dan **Avg Entry** di tab Trade, plus bantuan formula `ScaleIn`/`ScaleOut` dan template **Scaling multi-leg (portofolio)**.
- **Pilihan PositionScore (dokumen desain)**: formula boleh mengisi variabel `PositionScore` (tampil di overlay/deret `PositionScore`). Jika formula tidak mengisi `PositionScore`, semua kandidat menerima skor `1.0` dan urutan simbol di universe menjadi tie-break.

### Data layer (`crates/ab-data`, `crates/ab-cli`)
- **CSV/ASCII importer** generik: deteksi delimiter `, ; tab`, header ID/EN (`Tanggal/Date`, `Open/Buka`, `High/Tertinggi`, `Low/Terendah`, `Close/Tutup`, `Volume`), format tanggal `YYYY-MM-DD`, `DD/MM/YYYY`, `YYYYMMDD`, angka desimal koma & pemisah ribuan, dedupe, sorting, validasi OHLC.
- **Yahoo Finance adapter**: ticker IDX otomatis `.JK` (input `BBCA` → `BBCA.JK`), benchmark `IHSG` → `^JKSE`, mode adjusted (total return) / raw.
- Penyimpanan lokal `data/<SYMBOL>.csv` + `.meta.json` + `data/runs/`.
- **Data tersimpan**: **909 saham IDX** (dari 1.334 simbol database lokal AmiBroker) di-scrape dari Yahoo Finance, mode adjusted, periode **2020-01-02 s.d. 2026-12-30**, ±97 MB di `data/`. 603 simbol punya histori penuh sejak hari bursa pertama 2020; sisanya IPO setelah 2020 (mis. AADI mulai Des 2024). Dari 1.334 kandidat: 366 gagal/tidak tersedia di Yahoo (199 warrant `-W`, delisted/rename/DRC) dan 52 kode indeks/sektor dilewati. Catatan: WSKT hanya 4 bar (dari Yahoo).

### Strategi (`crates/ab-strategy`)
- Bawaan: `buy_hold`, `sma_cross`, `ema_cross`, `rsi_reversion`, `donchian_breakout`, `macd_cross` (parameter via UI slider/input).
- **Formula AFL-like (diperluas)**:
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
  - **Bahasa**: variabel skalar/seri, indexing `arr[i]` dan assignment elemen `arr[i] = x`, `if/else`, `for`, `while`, `break`, `continue` (kondisi skalar; untuk kondisi array gunakan `IIf()` atau `?:`), operator `+ - * / % ^`, perbandingan `== != < <= > >=`, logika `&& || !` (alias `AND OR NOT`), ternary `?:`, compound assignment `+= -= *= /=`, `++`/`--`, blok komentar `/* ... */`, dan **fungsi pengguna** `function Nama(a, b) { ... return expr; }` dengan scope lokal (maks. rekursi 64).
  - **Seri & waktu**: `C/Close`, `O/Open`, `H/High`, `L/Low`, `V/Volume`, `BarCount`, `BarIndex()`, `LastValue(x)`, `Year()`, `Month()`, `Day()`, `DayOfWeek()` (0=Minggu), `DateNum()`, `TimeNum()`.
  - **Indikator & utilitas**: `MA/SMA`, `EMA`, `WMA`, `DEMA`, `TEMA`, `Wilders/SMMA`, `RSI`, `ATR`, `HHV`, `LLV`, `Ref`, `Cross/CrossUp/CrossDown`, `IIf`, `StdDev`, `MACD`, `MACDSignal`, `MACDHist`, `Sum`, `Cum`, `ROC`, `MOM`, `CCI`, `StochK`, `StochD`, `ADX`, `PlusDI`, `MinusDI`, `MFI`, `OBV`, `TRIX`, `WilliamsPercentR/WillR`, `BBandTop/BBandBot/BBandMid`, `DonchianTop/DonchianBot`, `ValueWhen`, `BarsSince`, `HighestSince`, `LowestSince`, `ExRem`, `Flip`; matematika `Abs`, `Max`, `Min`, `Log`, `Log10`, `Exp`, `Sqrt`, `Pow`, `Floor`, `Ceil`, `Round`, `Sign`, `Sin`, `Cos`, `Tan`, `Between`, `IsNaN`.
  - **Output**: `Buy`, `Sell`, `Short`, `Cover`, `PositionSize`; harga eksekusi per sisi `BuyPrice`, `SellPrice`, `ShortPrice`, `CoverPrice` (array harga; fallback ke timing engine bila kosong/NaN); variabel lain (termasuk `PositionScore` untuk skor kandidat) otomatis digambar sebagai overlay chart.
  - **Direktif backtest**:
    - `ApplyStop(stopType, stopMode, amount[, exitAtStop, volatile, reentryDelay, validFrom, validTo, activationFloor])` dengan konstanta `stopTypeLoss=0`, `stopTypeProfit=1`, `stopTypeTrailing=2`, `stopTypeNBar=3`; `stopModeDisable=0`, `stopModePercent=1`, `stopModePoint=2`, `stopModeBars=3`. `amount` boleh skalar atau array per-bar (mis. `2 * ATR(14)`; NaN/0 = nonaktif di bar itu). `ExitAtStop`: `1` (default) = cek High/Low, isi di level stop (gap → open); `0` = cek close vs level, isi di close; `2` = cek High/Low tapi isi di open bar berikutnya. `Volatile`: `true` (default) = amount dievaluasi per bar; `false` = amount dikunci pada bar entry. `ReentryDelay`: blokir entry baru N bar setelah stop kena. `ValidFrom`/`ValidTo`: offset bar dari entry (inklusif, 0 = tidak dibatasi). `ActivationFloor`: persen/poin profit sebelum stop aktif (berlaku untuk stop fixed dan trailing; 0 = aktif sejak awal). Trailing bersifat **ratchet**: stop awal di-seed dari `entry ± amount` (sebelum bar entry) dan hanya menguat — long `max(prev, extreme − d)`, short `min(prev, extreme + d)` — memakai harga ekstrem s.d. bar sebelumnya dan `amount` bar sebelumnya (tanpa look-ahead, hormati `Volatile`). `amount` NaN/0 membekukan level.
    - `SetStopPrecedence(...)`: urutan evaluasi stop saat beberapa kena di bar yang sama. Argumen 4 (loss,profit,trailing,nbar) atau 5 (+ruin). Terima kode tipe 0..4 atau kode alasan 2..6. Default: ruin → loss → profit → trailing → N-bar.
    - Trade mencatat `exit_reason_code` (1 regular, 2 max loss, 3 profit target, 4 trailing, 5 N-bar, 6 ruin) selain `exit_reason` string.
    - `SetTradeDelays(buy, sell, short, cover)` — jumlah bar delay sinyal (0 = eksekusi di close bar sinyal; ≥1 = open/close bar target sesuai timing engine). Default mengikuti timing engine (`next_open`/`next_close` = 1 bar, `same_close` = 0).
    - `SetOption(...)` whitelist: `"InitialEquity"`, `"RoundLotSize"`, `"MaxOpenPositions"` (hanya 1), `"AllowPositionShrinking"`, `"ActivateStopsImmediately"` (harus True), `"OrderType"` (0=Market,1=Limit,2=Stop,3=StopLimit), `"TimeInForce"` (0=Day,1=GTC), `"MaxVolumePercent"`, `"MinFillQty"`, `"AllowPartialFills"`, `"MaxPendingBars"`. Opsi lain ditolak dengan pesan jelas. Nilai efektif (`InitialEquity`, `RoundLotSize`) disimpan di manifest run.
  - **Optimasi**: `fast = Optimize("fast", 10, 5, 25, 5);` (alias `Param`) juga terdeteksi di dalam `function`, `if`, dan loop.
  - **Diagnostik**: error sintaks/runtime menyertakan `baris X, kolom Y`; UI menampilkan validasi langsung di bawah editor formula.
  - **Multi-simbol & state per-run (G12)**: `Foreign(symbol, field[, default])` dan `SetForeign(symbol[, field, priceField])` dengan penyelarasan kalender base (forward-fill, NaN sebelum bar pertama, tanpa look-ahead), simbol hilang → NaN + peringatan di manifest, `SetForeign` simbol hilang → error runtime. `StaticVarGet/Set/SetText/GetText/Remove/Add/GetAt/SetAt/Inc` bersifat per-run (direset tiap backtest/scan/explore, dibagi lintas simbol dalam urutan universe). `AddToComposite(array, "~Nama", field, flags)` menulis ke virtual symbol store per-run (dibaca `Foreign("~Nama","C")`, tidak menulis ke `data/`). `Filter`, `AddColumn`, `AddTextColumn`, `SetSortColumns` untuk Scan/Explore; `Plot`/`PlotShapes` (overlay/marker); `Status("action")` + konstanta `actionBacktest/actionPortfolio/actionExplore/actionScan/actionIndicator`; string literal dan perbandingan string; objek lokal (`o.x = 1`, properti/method) sebagai fondasi G11. Batasan: masih bukan AFL penuh (tanpa intraday, `SetOption` di luar whitelist, dsb.).
  - **Custom Backtester Interface (G11)**: `GetBacktesterObject()` di cabang `Status("action") == actionPortfolio` (satu run portofolio) dan `actionBacktest` (single-symbol). Properti `Cash/Equity/InitialEquity/PositionCount/LongCount/ShortCount/Bars/Symbol/Symbols/Stats` (read-only; tulis properti → error runtime). Metode `PreProcess()`, `HandleStops()`, `ProcessTradeSignals(bar)` (idempoten per bar), `PostProcess()`, `GetFirstTrade/GetNextTrade`, `GetFirstOpenPos/GetNextOpenPos`, `GetFirstSignal/GetNextSignal`, `EnterTrade/ExitTrade/ScaleTrade/CancelPendingOrders`. Objek `Trade/OpenPos/Signal/Stats` read-only. `AddCustomMetric(name, value, combineSum|combineMax|combineMin|combineAvg|combineLast)` → `BacktestResult.custom_metrics`, laporan HTML/PDF, `Optimize.csv`, dan objektif optimasi `objective: "custom:<nama>"` (CLI `--objective custom:<nama>`). Script default identik dengan engine default (single-symbol dan portofolio) diuji kesetaraannya; `ProcessTradeSignals` yang dilewati mencegah eksekusi bar tersebut.

### Optimasi & uji robustness (`crates/ab-optimize`)
- **Grid search** parameter strategi bawaan dan **formula AFL-like dengan `Optimize()`/`Param()`**: rentang `start..end` + step (untuk formula boleh otomatis dari deklarasi `Optimize`, atau override lewat `param_ranges`/`--grid`), objektif `sharpe` (default), `cagr`, `total_return`, `sortino`, `calmar`, `profit_factor`, `expectancy`, `final_equity`, filter `min_trades`, batas kombinasi (default 2000). Kombinasi invalid (mis. `slow <= fast`) dilewati dan dicatat. Hasil diurutkan, heatmap 2D, klik sel untuk menerapkan parameter & menjalankan backtest.
- **Walk-forward analysis (WFA)**: window rolling atau anchored (`in_sample_bars`, `out_sample_bars`, `step_bars`, `step >= oos`), optimasi ulang tiap in-sample (strategi bawaan maupun formula `Optimize()`), uji parameter terbaik out-of-sample, kurva OOS dirantai dengan modal berjalan, metrik OOS gabungan + efisiensi OOS/IS per window.
- **Monte Carlo**: 1000 simulasi (default, deterministik dengan seed) — bootstrap return harian dari kurva ekuitas atau bootstrap urutan trade; distribusi total return, max drawdown, ekuitas akhir (P5/P25/P50/P75/P95/mean), probabilitas profit, P(DD > 20%/30%), histogram.
- **Optimizer eksternal ala AmiBroker (T5.6)**: direktif formula `OptimizerSetEngine("spso"|"trib"|"cmae"|<plugin>|"jsonl:<perintah>")` dan `OptimizerSetOption("Runs", N)`/`("MaxEval", N)` (opsi tak dikenal → error saat optimasi; `"TimeoutMs"` untuk jsonl). Engine bawaan Rust deterministik dengan seed: `spso` (SPSO 2007), `trib` (adaptive PSO), `cmae` (CMA-ES + restart); kandidat kontinu dipetakan ke grid `Optimize()` (step) dan dibatasi keras `Runs`/`MaxEval` serta `max_combinations`; default tanpa direktif = grid/`smart` lama tidak berubah. Plugin shared library C ABI (`OptimizerInit/SetOption/Run/Finalize`, header `crates/ab-optimize/optimizer_plugin.h`, contoh `examples/plugin_simple/`) dimuat via `libloading` dari `data/optimizers/`, `AMIRUST_OPTIMIZER_PATH`, atau `$AMIRUST_DATA_DIR/optimizers`; plugin adalah kode dipercaya, dimuat in-process. Engine proses eksternal `jsonl:<perintah>` memakai protokol JSON-lines stdin/stdout (`init` → `eval`/`score` → `done`) dengan timeout & batas `MaxEval`. `GridResult` mencatat `engine`, `runs`, `max_eval`, `engine_options`; UI tab Optimasi menampilkannya.

### Laporan (`crates/ab-report`)
- **Ekspor HTML mandiri** (inline CSS + SVG kurva ekuitas vs benchmark & drawdown, KPI lengkap, tabel trade, heatmap bulanan, return tahunan, manifest lengkap + JSON) — tanpa aset eksternal, siap cetak/simpan.
- **CSV daftar trade**, **CSV kurva ekuitas (+benchmark)**, **CSV order**, dan **JSON lengkap**.
- **Ekspor PDF native (`printpdf`)**: modul `pdf.rs` merender langsung dari `BacktestResult` + manifest tanpa browser/Chromium — halaman judul/manifest, KPI, metrik kustom, grafik ekuitas/benchmark & drawdown polyline vektor, heatmap return bulanan, tabel statistik per simbol, tabel trade dengan paginasi, formula & setelan, peringatan. Font bawaan Helvetica; karakter non-ASCII dinormalisasi ke padanan ASCII. CLI `export <ID> --format pdf --out laporan.pdf`; API `GET /api/runs/:id/export?format=pdf` (`application/pdf`); tombol **PDF** di UI.

### Indikator (`crates/ab-indicators`)
`SMA`, `EMA`, `RSI` (Wilder), `ATR` (Wilder), `MACD`, `HHV`, `LLV`, `StdDev`, `CrossUp/Down`, `Shift`. Tersedia sebagai overlay chart: SMA, EMA, Bollinger Bands.

### GUI (`apps/web`, Svelte 5 + Vite + TypeScript + Lightweight Charts)
- Dark theme, layout 3 kolom: watchlist & strategi & riwayat run (kiri), chart + equity + drawdown (tengah), pengaturan backtest (kanan), panel hasil di bawah.
- Candlestick + volume, zoom/pan, crosshair, overlay MA/EMA/Bollinger, marker entry/exit trade dengan label PnL.
- Klik baris trade → chart melompat & menyorot trade tersebut.
- KPI cards, tabel trade, heatmap return bulanan, manifest run.
- Tab **Optimasi** (grid parameter + heatmap 2D yang bisa diklik), **Walk-Fwd** (tabel window + kurva OOS gabungan), dan **Monte Carlo** (persentil + histogram).
- **Mode backtest**: toggle **Single Simbol** / **Portofolio** di panel Pengaturan. Mode portofolio: pilih universe dengan mencentang simbol di watchlist (atau tambah kode `BBCA, BBRI`), atur mode (`Regular`/`RawMulti`/`Rotational`), `max_open_positions`, `max_open_long`, `max_open_short`, `max_ranked`, `worst_rank_held`, `allow_position_shrinking`, ranking long/short terpisah, dan toggle rotasional. Editor formula menampilkan bantuan `ScaleIn`/`ScaleOut` + template scaling.
- **Hasil portofolio**: KPI & kurva ekuitas gabungan (termasuk benchmark IHSG), tab **Per Simbol** (trade, menang, win rate, net PnL, profit factor, expectancy, avg win/loss, avg holding, komisi), tabel trade dengan kolom & filter simbol, kolom **Leg** (`1/2`, `2/2`) dan **Avg Entry** untuk posisi multi-leg; klik trade simbol lain otomatis memuat chart simbol tersebut.
- Tombol ekspor hasil run: **HTML**, **CSV Trade**, **CSV Equity**, **JSON**.
- Formula editor + template, parameter slider, form biaya/slippage/sizing/timing/periode/benchmark.
- Import CSV (paste/upload file), ambil data Yahoo, toast notifikasi, shortcut `Ctrl+Enter` untuk run.
- Bahasa Indonesia, format Rupiah/angka Indonesia.

### Server & CLI
- `ab-server` library (`build_router`, `serve_listener`, `serve`, `desktop::*`) + `amirust-server` binary tipis (axum) — API JSON + menyajikan frontend hasil build di `http://127.0.0.1:8787`; cek header `Origin` (hanya loopback/tauri yang diizinkan).
- `amirust` CLI headless untuk fetch/import/backtest/scan/explore/optimasi/walk-forward/Monte Carlo/ekspor laporan (HTML/PDF/CSV/JSON) (cocok untuk CI & reproducible research).

### Packaging desktop Tauri 2 (kode + konfigurasi + CI)
- `apps/desktop/src-tauri`: aplikasi Tauri 2 (`com.amirust.desktop`) yang memilih direktori data via `AMIRUST_DATA_DIR` atau `app_data_dir()` (migrasi otomatis dari `data/` lokal bila ada), menyalin data, membuka server axum di `127.0.0.1:0` (port acak) via `ab_server::serve_listener`, single-instance lock file, menu **File → Import CSV / Export PDF / Quit**, dan memuat URL loopback di webview dengan CSP yang mengizinkan `http://127.0.0.1:*` + websocket.
- `tauri.conf.json` target bundle Linux (`deb`, `appimage`), macOS (`dmg`), Windows (`nsis`, `msi`); ikon tersedia; kapabilitas `capabilities/default.json`; workflow CI `.github/workflows/desktop.yml` matriks `ubuntu-latest`/`macos-latest`/`windows-latest` membangun frontend + `cargo tauri build` dan mengunggah artefak.
- Catatan sandbox: `cargo check` Tauri di sini berhenti di `gdk-3.0`/WebKitGTK yang belum terpasang (butuh sudo); kode/konfigurasi/CI disiapkan, build native harus dijalankan di mesin/CI dengan dependensi sistem (`libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev librsvg2-dev libayatana-appindicator3-dev patchelf`).

---

## 2. Cara Menjalankan

### Prasyarat
- Rust (stable) — terpasang via rustup di `~/.cargo/bin` (sudah diinstall di environment ini).
- Node.js + npm (untuk build frontend).
- Data 909 saham (2020-01-02 s.d. 2026-12-30, Yahoo adjusted) sudah ada di `amirust/data/`; tidak perlu internet untuk menjalankan backtest.

### Buka aplikasi (mode web yang disajikan server Rust)
Server sudah berjalan di latar belakang di `http://127.0.0.1:8787`. Kalau belum:
```bash
cd /home/farhan/Documents/development/amibroker/amirust
./run.sh                 # build release server + serve frontend → http://127.0.0.1:8787
# atau tanpa build ulang frontend:
cargo run -p ab-server
```
Buka **http://127.0.0.1:8787** di browser (Chrome/Firefox).

### Mode pengembangan frontend (hot reload)
```bash
# terminal 1
cd amirust && cargo run -p ab-server          # API :8787
# terminal 2
cd amirust/apps/web && npm run dev            # Vite :5173, proxy /api → :8787
```
Buka `http://127.0.0.1:5173`.

### CLI
```bash
cd amirust
BIN=./target/debug/amirust     # atau ./target/release/amirust setelah cargo build --release
$BIN list
$BIN fetch BBCA                # ambil/refresh dari Yahoo (.JK)
$BIN import MYSTOCK data.csv   # impor CSV lokal
$BIN backtest --symbol BBCA --strategy sma_cross --params fast=10,slow=30 --save
$BIN backtest --symbol BBRI --code "fast = MA(C,20); slow = MA(C,50); Buy = Cross(fast,slow); Sell = Cross(slow,fast); PositionSize = -100;"
$BIN backtest --symbol BBCA --start 2015-01-01 --end 2025-12-31 --buy-fee 0.15 --sell-fee 0.25 --slippage 0.1 --json > hasil.json
$BIN backtest-universe --symbols BBCA,BBRI,BMRI --strategy sma_cross --params fast=10,slow=30 --max-pos 2 --max-long 1 --start 2024-01-01 --end 2026-12-30 --save
$BIN optimize --symbol BBCA --strategy sma_cross --grid fast=5:25:5,slow=30:80:10 --objective sharpe --min-trades 5
$BIN optimize --symbol BBCA --code 'fast = Optimize("fast", 10, 5, 25, 5); slow = Optimize("slow", 30, 20, 80, 20); Buy = Cross(MA(C, fast), MA(C, slow)); Sell = Cross(MA(C, slow), MA(C, fast)); PositionSize = -100;' --objective sharpe --min-trades 5
$BIN walkforward --symbol BBCA --strategy sma_cross --grid fast=5:20:5,slow=30:60:10 --is-bars 750 --oos-bars 250 --step-bars 250 --objective cagr --min-trades 3
$BIN montecarlo --run <RUN_ID> --runs 1000 --seed 42 --method daily_returns
$BIN scan --symbols BBCA,BBRI --code 'Filter = Cross(MA(C,5),MA(C,20)); AddColumn(C,"Close",1.2);'
$BIN explore --symbols BBCA,BBRI --code-file scan.afl [--start 2025-01-01 --end 2025-12-31] [--json]
$BIN optimize --symbol BBCA --code 'OptimizerSetEngine("spso"); OptimizerSetOption("MaxEval", 200); fast = Optimize("fast",10,5,25,5); Buy = Cross(MA(C,fast),MA(C,30));' --json
$BIN export <RUN_ID> --format pdf --out laporan.pdf    # format: html|html_bundle|pdf|csv|orders_csv|equity_csv|json
$BIN runs
$BIN show-run <RUN_ID>       # ID boleh prefiks (mis. 12 karakter pertama)
```

### Tes & build
```bash
cd amirust
cargo test --workspace          # 174 test: ab-core, ab-data, ab-engine (unit + loop portofolio + scaling), ab-indicators, ab-optimize, ab-report, ab-server (7 test termasuk endpoint scan/explore + helper desktop), ab-strategy
cd apps/web && npm run build    # build frontend ke apps/web/dist
```

---

## 3. Struktur Proyek

```
amirust/
├─ Cargo.toml                 # workspace Rust
├─ run.sh                     # build + jalankan server & UI
├─ crates/
│  ├─ ab-core/                # tipe inti: Bar, Instrument, config, manifest, waktu, IDX tick
│  ├─ ab-indicators/          # SMA, EMA, RSI, ATR, MACD, HHV, LLV, StdDev, Cross, Ref
│  ├─ ab-strategy/            # strategi bawaan + DSL formula AFL-like
│  ├─ ab-engine/              # simulator, portfolio, metrik, manifest
│  ├─ ab-optimize/            # grid search, walk-forward, Monte Carlo
│  ├─ ab-report/              # ekspor laporan HTML mandiri, CSV, JSON
│  ├─ ab-data/                # store lokal, CSV importer, adapter Yahoo
│  ├─ ab-cli/                 # binary `amirust`
│  └─ ab-server/              # binary `amirust-server` (API + static frontend)
├─ apps/web/                  # Svelte 5 + Vite + TS + lightweight-charts
├─ data/                      # 909 CSV + meta saham IDX (2020–2026) + runs/
└─ /home/farhan/.opencode/plan/rencana-aplikasi-backtest-rust.md   # rencana lengkap
```

### API Server
| Method | Path | Fungsi |
|---|---|---|
| GET | `/api/health` | health check |
| GET | `/api/symbols` | daftar simbol tersimpan |
| POST | `/api/symbols/fetch` | `{symbol, adjusted?, start?, end?}` ambil dari Yahoo |
| POST | `/api/symbols/import` | `{symbol, csv, adjusted?}` impor CSV |
| DELETE | `/api/symbols/:symbol` | hapus data simbol |
| GET | `/api/bars/:symbol` | bar + instrumen |
| POST | `/api/indicators` | `{symbol, indicators:[{name, period}]}` garis overlay |
| GET | `/api/strategies` | daftar strategi + template formula |
| POST | `/api/formula/params` | `{code}` → daftar parameter `Optimize()`/`Param()` (nama, default, min, max, step) untuk UI grid |
| POST | `/api/backtest` | `{symbol, strategy, config, start_date?, end_date?}` → hasil + simpan run; formula menerima `params` opsional |
| POST | `/api/backtest-portfolio` | `{symbols:[...], strategy, config, portfolio, start_date?, end_date?}` → hasil portofolio (bentuk `BacktestResult`) + `symbol_stats` (tersimpan di run) + `skipped_symbols`; mode `regular`/`raw_multi`/`rotational`, minimal 2 simbol |
| POST | `/api/scan` | `{symbols, strategy, start_date?, end_date?}` → `{rows:[{symbol,ts,date,bar,close,buy,sell,short,cover,filter}], skipped_symbols, warnings}`; Scan memakai `Buy/Sell` atau `Filter` bila diisi |
| POST | `/api/explore` | `{symbols, strategy, start_date?, end_date?}` → `{rows:[{symbol,ts,date,bar,close,columns,text_columns}], skipped_symbols, warnings}` dari `Filter`, `AddColumn`, `AddTextColumn`, `SetSortColumns` |
| POST | `/api/optimize` | `{symbol, strategy, config, start_date?, end_date?, param_ranges:[{name,start,end,step}], objective?, min_trades?, max_combinations?}` → hasil grid search + heatmap; untuk formula `param_ranges` boleh `[]` (rentang dari `Optimize()`) atau berisi subset/override |
| POST | `/api/walkforward` | `{symbol, strategy, config, start_date?, end_date?, param_ranges, wf:{in_sample_bars, out_sample_bars, step_bars?, anchored?, objective?, min_trades?, max_combinations?}}` → window WFA + kurva OOS gabungan |
| GET | `/api/runs` | riwayat run |
| GET | `/api/runs/:id` | hasil run lengkap (ID prefiks didukung) |
| POST | `/api/runs/:id/montecarlo` | `{runs?, seed?, method?: "daily_returns"|"trade_bootstrap", horizon_days?}` → distribusi Monte Carlo |
| GET | `/api/runs/:id/export?format=html\|html_bundle\|pdf\|csv\|equity_csv\|orders_csv\|json` | unduh laporan HTML/PDF/trade/ekuitas/order/JSON (`pdf` → `application/pdf`) |

---

## 4. Verifikasi yang sudah dijalankan

> Catatan: sebagian angka di bawah (backtest/optimasi/WFA/BBRI) dihasilkan saat store masih berisi seed lama 2004–2026; store sekarang berisi 909 saham 2020–2026.

- Scrape batch Yahoo 2020-01-02 s.d. 2026-12-30: 1.334 simbol dicoba → 909 diimpor ke `data/` (909 CSV + 909 meta), `amirust list` dan `/api/symbols` membaca 909 simbol; backtest BBCA 2020–2026 berjalan (27 trade, return +11,14%, CAGR 1,52%, max DD 31,66%, Sharpe 0,18).
- Formula `Optimize()`/`Param()`: `cargo test --workspace` **68 test lulus** (termasuk 3 tes grid/WFA formula + 2 tes DSL Optimize). CLI `amirust optimize --symbol BBCA --code '...Optimize("fast",10,5,25,5)...'`: 20 kombinasi dari deklarasi `Optimize`, terbaik `fast=15, slow=40` Sharpe 0,4225. API `/api/formula/params` mendeteksi parameter, `/api/optimize` dengan `param_ranges: []` memakai rentang `Optimize()`, `/api/walkforward` formula menghasilkan 3 window, `/api/backtest` dengan `params` hasil optimasi tersimpan di manifest.
- `cargo test --workspace`: **81 test lulus** — ab-core (6, termasuk serde `BacktestMode` snake_case + alias lama), ab-data (3), ab-engine (13 unit + 9 loop portofolio/scaling: akuntansi buy & hold, komisi/slippage, short profit, **no-lookahead future mutation**, loop portofolio acceptance, scaling + metadata leg/avg entry, RawMulti pyramiding, rotasi ganti posisi terburuk, worst_rank_held, benchmark IHSG + manifest meta + `symbol_stats`), ab-indicators (13), ab-optimize (10), ab-report (5: HTML mandiri, escaping `<script>`, CSV, JSON, laporan portofolio dengan simbol/leg/statistik per simbol), ab-server (3: endpoint portofolio — `symbol_stats` & simbol trade, skip simbol tanpa data & terima mode RawMulti/Rotational/worst_rank_held, benchmark IHSG + manifest + `symbol_stats` tersimpan), ab-strategy (19).
- Portfolio end-to-end (T1.8/T1.9): `POST /api/backtest-portfolio` BBCA,BBRI,BMRI SMA 10/30 (2024-01-01..2026-12-30, `max_open_positions=2`, `max_open_long=1`, benchmark `IHSG`) → 9 trade, `benchmark_return` -29,6589% (identik dengan hitungan manual IHSG 7323,59 → 5151,49), beta 0,3808, manifest `adjusted=true`/`data_source=yahoo:BBCA.JK`/`benchmark_symbol=IHSG`, `symbol_stats` BBCA 6 / BBRI 3 / BMRI 0 (tersimpan; `GET /api/runs/:id` mengembalikan 3 stats), ekspor HTML memuat **Statistik per Simbol** + kolom Avg Entry, CSV memuat kolom `symbol,leg`. CLI dengan template formula `ScaleIn`/`ScaleOut`: 56 trade, 4 trade multi-leg (BMRI 1/2–2/2, BBRI 1/2–2/2, Avg Entry sama untuk tiap leg), 3 `symbol_stats`. Uji browser headless Chrome/CDP: mode Portofolio → universe 3 simbol → jalankan → tab Per Simbol (Expectancy, Avg Holding) → tab Trade (kolom Leg, Avg Entry, filter simbol) → bantuan formula `ScaleIn`/`ScaleOut` + template tampil; **0 error console**.
- `npm run build` (frontend): sukses.
- Uji API end-to-end via curl: health, symbols, indicators, backtest, optimize (BBCA 9 kombinasi → best `fast=15, slow=30`), walkforward (10 window), montecarlo, export HTML/CSV (header `content-disposition` & isi benar).
- Uji browser headless (Chrome/CDP): load → Jalankan Backtest → tab **Optimasi** (49 kombinasi, 49 sel heatmap, 1 sel terbaik) → klik sel terbaik menerapkan `fast=9, slow=33` dan menjalankan ulang backtest (98 trade, return +1892,86%) → tab **Walk-Fwd** (19 window, efisiensi OOS/IS 0,09) → tab **Monte Carlo** (1000 simulasi, histogram tampil); tombol ekspor HTML/CSV Trade/CSV Equity/JSON muncul; **0 error console**.
- Backtest CLI BBCA SMA cross 10/30 (2004–2026): total return +1108,9%, CAGR 11,68%, max DD 37,93%, Sharpe 0,63, 104 trade, win rate 54,81%, profit factor 1,75, benchmark IHSG +632,21%, alpha +8,68%/tahun, beta 0,45.
- Optimasi CLI BBCA `sma_cross` grid `fast=5:25:5,slow=30:80:10` objektif Sharpe: 30 kombinasi dievaluasi, terbaik `fast=15, slow=30` Sharpe 0,6349, return +1109,70%, max DD 33,23%, 99 trade, win rate 57,58%, PF 2,03.
- Walk-forward CLI BBCA grid `fast=5:20:5,slow=30:60:10` (IS 750 / OOS 250 / step 250, objektif CAGR): 19 window, kurva OOS gabungan return +68,45%, CAGR 2,73%, max DD 43,48%, Sharpe 0,26, 61 trade, efisiensi OOS/IS 0,06.
- Ekspor laporan: `amirust export <RUN_ID> --format html --out laporan.html` menghasilkan laporan mandiri ±379 KB berisi KPI, SVG ekuitas/drawdown, trade, heatmap bulanan, manifest.
- Formula BBRI 20/50: 54 trade, return +551,68% (dibandingkan benchmark +730,82%).

- **Fase 4–8 (lanjutan)**: `cargo test --workspace` **174 test lulus** (ab-core 10, ab-data 3, ab-engine 58 unit + 6 custom + 12 portofolio, ab-indicators 13, ab-optimize 23, ab-report 12, ab-server 7, ab-strategy 23 + 6 multi + 1 objek). Baseline BBCA `sma_cross 10/30 2020-01-01..2026-12-30` tetap **27 trade, ekuitas akhir Rp 111.140.668,72** (trade & kurva ekuitas identik dengan baseline sebelum fase).
  - Optimizer eksternal: formula `OptimizerSetEngine("spso"); OptimizerSetOption("MaxEval",12)` pada BBCA 2024–2026 → hasil JSON `engine="spso"`, `max_eval=12`; test unit `spso` deterministik, `trib`/`cmae` menemukan optimum, plugin C ABI dikompilasi `cc` & dipanggil (opsi `MaxEval` diteruskan), engine `jsonl` python diuji protokol/timeout/MaxEval.
  - G12: test eksak penyelarasan `Foreign` (forward-fill, NaN sebelum bar pertama, tanpa look-ahead, ganti base tidak mempengaruhi foreign, `SetForeign` restore/field override, simbol hilang + warning manifest), `StaticVar*` lintas simbol & reset antar-run, `AddToComposite` + `Foreign("~Nama")`, `Filter`/`AddColumn`/`AddTextColumn`/`SetSortColumns`, `Plot`/`PlotShapes`; API `POST /api/explore` (BBCA 2025-01-02..06 → 3 baris, kolom `Close`) dan CLI `amirust scan`/`explore`.
  - G11: test kesetaraan single-symbol (termasuk `ApplyStop`/komisi/slippage) dan portofolio 3 simbol antara script default `GetBacktesterObject()` dan engine default; skip `ProcessTradeSignals` mencegah entry; `EnterTrade/ExitTrade` manual hitungan tangan; `GetFirstTrade/GetNextTrade` tanpa duplikat; properti read-only & method acak error berbaris/kolom; `AddCustomMetric` combine Sum/Max/Avg/Last; objektif `custom:myscore` memilih `fast=5`; HTML report memuat **Metrik Kustom**.
  - PDF: `amirust export <RUN_ID> --format pdf --out laporan.pdf` → 166 KB, diawali `%PDF-`, memuat `%%EOF`; API `GET /api/runs/:id/export?format=pdf` → `HTTP 200`, `content-type: application/pdf`, `content-disposition` attachment; test PDF single-symbol & 180 trade (paginasi > halaman awal) + statistik simbol + metrik kustom.
  - Tauri: `npm run build` sukses; `cargo test -p ab-server` lulus 7 test termasuk helper desktop (pemilihan data dir/migrasi/hash, listener loopback port acak, instance lock); `cd apps/desktop/src-tauri && cargo check` berhenti di `gdk-3.0`/WebKitGTK belum terpasang (lihat catatan packaging).


---

## 5. Keterbatasan & Roadmap

Sudah (M0–M4 + sebagian M5):
- [x] Data layer IDX: CSV + Yahoo + cache lokal
- [x] Indikator + strategi bawaan + DSL AFL-like subset
- [x] Backtest engine + metrik + manifest + run history
- [x] GUI interaktif: chart + marker trade + equity/drawdown + KPI + trade + heatmap + manifest
- [x] CLI headless + test + anti look-ahead
- [x] Grid search / parameter optimization + heatmap + klik terapkan (M4)
- [x] Walk-forward analysis (rolling & anchored) + kurva OOS gabungan (M5)
- [x] Monte Carlo (bootstrap return harian / trade) + persentil & histogram (M5)
- [x] Ekspor laporan HTML mandiri (siap cetak / Save as PDF), CSV trade, CSV ekuitas, JSON (M5)
- [x] Opsi eksekusi T2.2: `PriceBoundChecking`, `AllowSameBarExit`, `ReverseSignalForcesExit`, `HoldMinBars/Days`, `MaxTraded` (+`max_traded_hits`), `SettlementDelay`, `EarlyExitBars/Days/Fee`, `DisableRuinStop`, ruin stop alasan 6.
- [x] Komisi bertingkat `CommissionModel::Tiered` (maks 5 tier + default, `min`/`max` nominal rupiah), `CommissionMode` 0–3, `FuturesMode`, `AccountMargin`, `MarginDeposit`, `PointValue`, `TickSize`, `MinShares`, `MinPosValue`, `InterestRate` (bunga kas & pinjaman margin).
- [x] Metrik AmiBroker: K-Ratio, Ulcer Index, UPI, Standard Error, Risk/Reward, Risk Adjusted Return, Net Risk Adjusted Return, Recovery Factor, Payoff Ratio, Expectancy %, Sharpe of Trades, Max Trade Drawdown, Max Consecutive Wins/Losses, Avg Win/Loss Ratio, Bars in Largest Win/Loss; `SplitMetrics` All/Long/Short; 4 KPI baru di UI.
- [x] Laporan `html_bundle` (index/stats/trades/formula/settings/symbols/montecarlo + manifest.json; CSS inline, tanpa zip): CLI `export --format html_bundle --out <DIR>`, API `GET /api/runs/:id/export?format=html_bundle` (mengirim index.html).
- [x] Optimasi: grid N parameter (1–10), `--smart true --seed N` deterministik, `--out-csv` (`Optimize.csv`), WFA multi-simbol (`--symbols A,B,C` / field `symbols` di `/api/walkforward`), Monte Carlo metode `position_size` & `equity_changes` + `negative_drawdown`, `mc_car`, `mc_drawdown_pct`.

Belum / berikutnya:
- [~] **Packaging desktop Tauri 2**: kode `apps/desktop/src-tauri` (Tauri 2, server loopback port acak, single-instance, menu File Import/Export), `tauri.conf.json` target Linux/macOS/Windows, ikon, kapabilitas, dan CI matrix `.github/workflows/desktop.yml` selesai. Build native di sandbox ini belum bisa diverifikasi karena dependensi sistem (`webkit2gtk-4.1`, `libgtk-3-dev`, `libsoup-3.0`, dll.) belum terpasang dan tidak bisa diinstal tanpa sudo; jalankan `cargo tauri build` di mesin/CI dengan dependensi tersebut. Sementara aplikasi berjalan sebagai server lokal Rust + browser (cross-platform: Linux/Windows/macOS).
- [x] Loop portofolio lanjutan (T1.7–T1.9): `AllowPositionShrinking` (engine/config/API/UI), benchmark IHSG, manifest meta, `symbol_stats` lengkap tersimpan, ekspor HTML/CSV portofolio, kontrol UI + bantuan formula `ScaleIn`/`ScaleOut`, tampilan Leg/Avg Entry.
- [x] Order limit/stop/stop-limit & partial fill: config `order_execution` + direktif formula (`OrderType`/`TimeInForce`/`MaxVolumePercent`/`MinFillQty`/`AllowPartialFills`/`MaxPendingBars` dan variabel `BuyOrderType`/`BuyLimitPrice`/`BuyStopPrice` dst.); jejak audit `orders` di hasil + tab **Order** UI + `orders_csv` HTML/PDF report; default tetap Market tanpa perubahan baseline.
- [ ] Stress test fee/slippage terotomatis (saat ini bisa dijalankan manual dengan mengubah biaya lalu menjalankan backtest/optimasi).
- [ ] Run compare (pilih 2 run → overlay ekuitas + diff metrik).
- [x] Export PDF native langsung dari CLI/server/UI (`printpdf`, tanpa browser/Chromium; laporan HTML tetap tersedia).
- [ ] Replay bar-by-bar.
- [ ] Intraday, dividend/split events eksplisit (kini via adjusted close), ARA/ARB, suspensi.
- [x] Formula AFL lebih lengkap: indexing, loop, `if/else`, fungsi pengguna, 30+ indikator/fungsi, `ApplyStop`, `SetTradeDelays`, `SetOption` whitelist, `BuyPrice/SellPrice`, error berbaris/kolom.
- [x] Loop portofolio per bar (T1.1–T1.3, T1.5): `PortfolioConfig` + `ab_engine::portfolio::run_backtest_portfolio` — kalender gabungan, exit dulu, ranking `PositionScore`, slot `MaxOpenPositions/Long/Short`, `MaxRanked`, `SeparateLongShortRank`, endpoint `/api/backtest-portfolio`, CLI `backtest-universe`, mode Portofolio di UI + statistik per simbol.
- [x] Scaling multi-leg (T1.4): `ScaleIn`/`ScaleOut` (boolean series formula) — tambah leg searah tanpa slot baru, tiap leg jadi trade saat exit, PnL rata-rata tertimbang; `ScaleOut` menutup seluruh posisi simbol.
- [x] Kelengkapan portofolio (T1.8–T1.9): benchmark IHSG, manifest `data_source`/`adjusted`, `symbol_stats` trade-level tersimpan, ekspor HTML/CSV portofolio, kontrol UI lengkap, bantuan formula scaling, tampilan Leg/Avg Entry.
- [x] Strategi lintas-simbol G12: `Foreign`/`SetForeign`, `StaticVar*`, `AddToComposite`, `Scan/Explore` (`/api/scan`, `/api/explore`, CLI `scan`/`explore`), `Plot`/`PlotShapes`, `Status("action")`; state per-run + penyelarasan kalender tanpa look-ahead.
- [x] Custom Backtester Interface (G11) — `actionPortfolio` + `actionBacktest`, objek Backtester/Trade/OpenPos/Signal/Stats, API low-level, `AddCustomMetric`, objektif `custom:<nama>`, template UI, test kesetaraan engine default.
- [x] Optimizer eksternal `OptimizerSetEngine/Option` (T5.6): engine bawaan `spso`/`trib`/`cmae`, plugin C ABI (`libloading`, contoh `plugin_simple`), engine proses JSON-lines `jsonl:<perintah>` dengan timeout & MaxEval; default grid/`smart` tidak berubah.
- Catatan: data Yahoo adjusted ≠ hasil AmiBroker meski semua gap di atas ditutup.

### Status G1–G12

| Kapabilitas | Status |
|---|---|
| G1 Backtester portofolio multi-simulasi, loop per bar, kas/ekuitas bersama, ranking `PositionScore`, `MaxOpenPositions/Long/Short`, `MaxRanked`, `SeparateLongShortRank` (mode rotasi) | Sebagian (Fase 1 T1.1–T1.9 selesai: loop per bar, exit sebelum entry, ranking & slot, `RawMulti`, `Rotational`+`worst_rank_held`, `AllowPositionShrinking` engine/config/API/UI, benchmark, `symbol_stats`, ekspor, UI Leg/Avg Entry; kombinasi long/short tingkat lanjut di luar Fase 1 belum) |
| G2 Mode backtest Regular/RawMulti/Rotational + sigScaleIn/sigScaleOut | Sebagian (`Regular`, `RawMulti`/Raw/Raw2/Raw2Multi→pyramiding, `Rotational`+`worst_rank_held`, scaling `ScaleIn`/`ScaleOut`, `AllowPositionShrinking` engine/config/API/UI selesai) |
| G3 ApplyStop lanjutan, precedence, kode exit 1–6 | Selesai (T2.1: ExitAtStop 0/1/2, Volatile, ValidFrom/To, ActivationFloor, ReentryDelay, SetStopPrecedence, exit_reason_code) |
| G4 Opsi eksekusi (PriceBoundChecking, HoldMinBars/Days, MaxTraded, SettlementDelay, dll.) | Selesai (T2.2) |
| G5 Komisi 5 tier, margin, bunga, futures | Selesai (T3.1–T3.2) |
| G6 Metrik AmiBroker (K-Ratio, Ulcer, UPI, dll.) + All/Long/Short | Selesai (T4.1) |
| G7 Raporan multi-halaman `html_bundle` | Selesai (T4.2) |
| G8 Optimasi non-exhaustive, Optimize.csv, 1–10 parameter, optimizer eksternal | Selesai (T5.1–T5.3 + T5.6 `spso`/`trib`/`cmae`/plugin/jsonl, `Runs`/`MaxEval`) |
| G9 Walk-Forward multi-simulasi, composite equity | Selesai (T5.4) |
| G10 Opsi Monte Carlo baru | Selesai (T5.5) |
| G11 Custom Backtester Interface | Selesai (`actionPortfolio` + `actionBacktest`, objek Backtester/Trade/OpenPos/Signal/Stats, API low-level, `AddCustomMetric`, objektif `custom:<nama>`, template UI, test kesetaraan) |
| G12 AFL multi-simulasi | Selesai (`Foreign`/`SetForeign`, `StaticVar*`, `AddToComposite`, `Scan`/`Explore`, `Plot`/`PlotShapes`; intraday di luar lingkup) |

Catatan data: data tersimpan saat ini adalah hasil batch Yahoo Finance **adjusted** (2020-01-02 s.d. 2026-12-30) untuk 909 saham, bukan harga mentah database AmiBroker — jadi hasil backtest belum akan identik dengan AmiBroker. Yahoo `.JK` tidak selalu lengkap (delisted, warrant, suspensi, histori pendek; WSKT hanya 4 bar) → gunakan CSV importer dan cek kolom `adjusted`/sumber di badge chart & manifest. Fixed income/rights issue mengandalkan adjusted close Yahoo; tanpa data adjusted, hasil dapat bias.