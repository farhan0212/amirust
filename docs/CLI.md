# Referensi CLI `amirust`

Binary: `amirust` (crate `ab-cli`). Semua perintah memakai direktori data default `data/` (atau `AMIRUST_DATA_DIR` bila diset di environment; cek `ab_data::default_data_dir`).

Build:
```bash
cargo build -p ab-cli --release
./target/release/amirust help
```

Contoh di bawah memakai `BIN=./target/release/amirust`.

---

## Data

```bash
$BIN list                               # daftar simbol tersimpan
$BIN fetch BBCA [--raw]                 # ambil dari Yahoo (.JK), default adjusted
$BIN import MYSTOCK data.csv [--raw]    # impor CSV lokal
$BIN delete BBCA                        # hapus data simbol
$BIN strategies                         # daftar strategi bawaan
```

## Backtest single-symbol

```bash
$BIN backtest --symbol BBCA --strategy sma_cross --params fast=10,slow=30 --save
$BIN backtest --symbol BBRI --code "fast = MA(C,20); slow = MA(C,50); Buy = Cross(fast,slow); Sell = Cross(slow,fast); PositionSize = -100;"
$BIN backtest --symbol BBCA --start 2020-01-01 --end 2026-12-30 \
  --buy-fee 0.15 --sell-fee 0.25 --slippage 0.1 --json > hasil.json
```
Opsi utama: `--strategy`, `--params`, `--code`, `--code-file`, `--cash`, `--buy-fee`, `--sell-fee`, `--fee-type percent|fixed|none`, `--slippage`, `--sizing equity|capital|shares`, `--size-value`, `--execution next_open|next_close|same_close`, `--start`, `--end`, `--benchmark`, `--no-close-at-end`, `--save`, `--json`.

## Backtest portofolio (universe)

```bash
$BIN backtest-universe --symbols BBCA,BBRI,BMRI --strategy sma_cross \
  --params fast=10,slow=30 --max-pos 2 --max-long 1 \
  --start 2024-01-01 --end 2026-12-30 --save
```
- `--universe file.csv` (satu simbol per baris / kolom pertama).
- `--max-pos N --max-long N --max-short N --max-ranked N --separate-rank`.
- Mode `Regular` (opsi portofolio lain via API/formula).

## Optimasi

```bash
$BIN optimize --symbol BBCA --strategy sma_cross \
  --grid fast=5:25:5,slow=30:80:10 --objective sharpe --min-trades 5

# Formula dengan Optimize()
$BIN optimize --symbol BBCA --code-file strat.afl --objective sharpe --min-trades 5

# Smart (deterministik dengan seed), 1–10 parameter, ekspor CSV
$BIN optimize --symbol BBCA --strategy sma_cross --grid fast=5:25:5,slow=30:60:10 \
  --smart true --seed 42 --out-csv Optimize.csv --json

# Optimizer eksternal (spso/trib/cmae/plugin/jsonl)
$BIN optimize --symbol BBCA --code \
  'OptimizerSetEngine("spso"); OptimizerSetOption("MaxEval", 200); fast = Optimize("fast",10,5,25,5); Buy = Cross(MA(C,fast),MA(C,30));' --json
```
Objektif: `sharpe`, `cagr`, `total_return`, `sortino`, `calmar`, `profit_factor`, `expectancy`, `final_equity`, `custom:<nama>`. Opsi: `--min-trades`, `--max-combinations` (default 2000), `--json`.

## Walk-Forward

```bash
$BIN walkforward --symbol BBCA --strategy sma_cross \
  --grid fast=5:20:5,slow=30:60:10 --is-bars 750 --oos-bars 250 --step-bars 250 \
  --objective cagr --min-trades 3
```
Opsi: `--anchored`, `--objective`, `--min-trades`, `--max-combinations`, `--json`; multi-simbol dengan `--symbols A,B,C`. Formula `Optimize()` boleh memakai `--code-file` tanpa `--grid`.

## Monte Carlo (dari run tersimpan)

```bash
$BIN montecarlo --run <RUN_ID> --runs 1000 --seed 42 \
  --method daily_returns --horizon 250 --json
```
Metode: `daily_returns`, `trade_bootstrap`, `position_size`, `equity_changes`; opsi `--negative-drawdown`.

## Scan & Explore

```bash
$BIN scan --symbols BBCA,BBRI \
  --code 'Filter = Cross(MA(C,5),MA(C,20)); AddColumn(C,"Close",1.2);'

$BIN explore --symbols BBCA,BBRI --code-file scan.afl \
  --start 2025-01-01 --end 2025-12-31 --json
```

## Ekspor laporan

```bash
$BIN export <RUN_ID> --format html --out laporan.html
$BIN export <RUN_ID> --format pdf --out laporan.pdf
$BIN export <RUN_ID> --format html_bundle --out laporan_dir
$BIN export <RUN_ID> --format csv --out trades.csv
```
Format: `html`, `html_bundle`, `pdf`, `csv`, `equity_csv`, `orders_csv`, `json`.

## Riwayat run

```bash
$BIN runs
$BIN show-run <RUN_ID>       # ID boleh prefiks (mis. 12 karakter pertama)
```

## Environment

| Variabel | Fungsi |
|---|---|
| `AMIRUST_DATA_DIR` | Direktori data (default `data/`) |
| `AMIRUST_OPTIMIZER_PATH` | Lokasi plugin optimizer (selain `data/optimizers/`) |
| `AMIRUST_WEB` | (desktop) direktori frontend hasil build |
