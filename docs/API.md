# Referensi API HTTP

Server: `ab-server` (axum) — library `ab_server` + binary `amirust-server`.

```bash
cargo run -p ab-server
# opsi: amirust-server --port 8787 --data data --web apps/web/dist
```
Base URL: `http://127.0.0.1:8787`. Server hanya bind loopback secara default dan memeriksa header `Origin` (hanya loopback/tauri yang diizinkan). Response error berbentuk `{ "error": "..." }` dengan status 4xx/5xx.

---

## Health & simbol

| Method | Path | Body / Query | Respons |
|---|---|---|---|
| GET | `/api/health` | — | `{status, version, ...}` |
| GET | `/api/symbols` | — | daftar simbol + meta |
| POST | `/api/symbols/fetch` | `{symbol, adjusted?, start?, end?}` | meta simbol hasil fetch Yahoo |
| POST | `/api/symbols/import` | `{symbol, csv, adjusted?}` | meta simbol |
| DELETE | `/api/symbols/:symbol` | — | status hapus |
| GET | `/api/bars/:symbol` | query `start?`, `end?` | `{instrument, bars, meta, ...}` |

## Indikator & strategi

| Method | Path | Body | Respons |
|---|---|---|---|
| POST | `/api/indicators` | `{symbol, indicators:[{name, period}]}` | garis overlay |
| GET | `/api/strategies` | — | `{strategies, formula_templates}` |
| POST | `/api/formula/params` | `{code}` | `{params:[{name, default, min, max, step}]}` |

## Backtest

`strategy` adalah objek bertag:
```json
{ "kind": "builtin", "name": "sma_cross", "params": { "fast": 10, "slow": 30 } }
```
atau
```json
{ "kind": "formula", "code": "Buy = ...; Sell = ...;", "params": {} }
```

### `POST /api/backtest`
Body:
```json
{
  "symbol": "BBCA",
  "strategy": { "kind": "builtin", "name": "sma_cross", "params": {"fast":10,"slow":30} },
  "config": {
    "initial_cash": 100000000,
    "commission": { "type": "percent", "buy_pct": 0.15, "sell_pct": 0.25, "min_fee": 0 },
    "slippage": { "type": "percent", "pct": 0.1 },
    "sizing": { "type": "percent_equity", "pct": 100 },
    "execution": "next_open",
    "close_at_end": true,
    "benchmark": "IHSG",
    "risk_free_rate": 0.0
  },
  "start_date": "2024-01-01",
  "end_date": "2026-12-30"
}
```
Mengembalikan `BacktestResult` lengkap (metrik, equity curve + benchmark, trades, orders, headline, manifest) dan menyimpan run.

### `POST /api/backtest-portfolio`
Body sama + `symbols` dan `portfolio`:
```json
{
  "symbols": ["BBCA", "BBRI", "BMRI"],
  "strategy": { "kind": "formula", "code": "Buy = Cross(MA(C,10),MA(C,30)); Sell = Cross(MA(C,30),MA(C,10)); PositionSize = -33;" },
  "portfolio": {
    "backtest_mode": "regular",
    "max_open_positions": 2,
    "max_open_long": 1,
    "max_open_short": 0,
    "max_ranked": 0,
    "worst_rank_held": 0,
    "separate_long_short_rank": false,
    "rotational": false,
    "allow_position_shrinking": false
  },
  "start_date": "2024-01-01",
  "end_date": "2026-12-30"
}
```
`backtest_mode`: `regular`, `raw_multi`, `raw2_multi`, `rotational` (alias lama `rawmulti`/`raw2multi` diterima). Minimal 2 simbol. Respons = `BacktestResult` + `symbol_stats` + `skipped_symbols`, tersimpan di run.

## Scan & Explore

### `POST /api/scan`
```json
{ "symbols": ["BBCA", "BBRI"], "strategy": { "kind": "formula", "code": "Filter = Cross(MA(C,5),MA(C,20)); AddColumn(C,\"Close\",1.2);" },
  "start_date": "2025-01-01", "end_date": "2025-12-31" }
```
Respons: `{rows:[{symbol,ts,date,bar,close,buy,sell,short,cover,filter}], skipped_symbols, warnings}`.

### `POST /api/explore`
Body sama. Respons: `{rows:[{symbol,ts,date,bar,close,columns,text_columns}], skipped_symbols, warnings}`.

## Optimasi & Walk-Forward

### `POST /api/optimize`
```json
{
  "symbol": "BBCA",
  "strategy": { "kind": "formula", "code": "fast = Optimize(\"fast\",10,5,25,5); slow = Optimize(\"slow\",30,20,80,10); Buy = Cross(MA(C,fast),MA(C,slow));" },
  "param_ranges": [],
  "objective": "sharpe",
  "min_trades": 5,
  "max_combinations": 2000,
  "smart": false,
  "seed": 1
}
```
`param_ranges` boleh `[]` untuk formula (rentang dari `Optimize()`) atau `[{name,start,end,step}]` untuk override/strategi bawaan. `objective`: `sharpe|cagr|total_return|sortino|calmar|profit_factor|expectancy|final_equity|custom:<nama>`. Respons berisi sel grid, best, heatmap, dan info engine (`engine`, `runs`, `max_eval`, `engine_options`).

### `POST /api/walkforward`
```json
{
  "symbol": "BBCA",
  "strategy": { "kind": "builtin", "name": "sma_cross", "params": {} },
  "param_ranges": [{ "name": "fast", "start": 5, "end": 20, "step": 5 },
                   { "name": "slow", "start": 30, "end": 60, "step": 10 }],
  "wf": { "in_sample_bars": 750, "out_sample_bars": 250, "step_bars": 250,
          "anchored": false, "objective": "cagr", "min_trades": 3, "max_combinations": 2000 },
  "symbols": ["BBCA", "BBRI"]
}
```
`symbols` opsional untuk WFA multi-simbol.

## Run & Monte Carlo

| Method | Path | Body | Respons |
|---|---|---|---|
| GET | `/api/runs` | — | daftar run |
| GET | `/api/runs/:id` | — | hasil run lengkap (ID prefiks didukung) |
| POST | `/api/runs/:id/montecarlo` | `{runs?, seed?, method?, horizon_days?, pos_size_shares?, pos_size_value?, pos_size_pct_equity?, negative_drawdown?}` | distribusi Monte Carlo |
| GET | `/api/runs/:id/export` | query `format=html\|html_bundle\|pdf\|csv\|equity_csv\|orders_csv\|json` | file laporan |

`method`: `daily_returns` (default), `trade_bootstrap`, `position_size`, `equity_changes`.
`pdf` mengembalikan `application/pdf` dengan `content-disposition: attachment`.

---

## Contoh curl

```bash
curl -s http://127.0.0.1:8787/api/health
curl -s http://127.0.0.1:8787/api/symbols | head -c 400

curl -s -X POST http://127.0.0.1:8787/api/backtest \
  -H 'content-type: application/json' \
  -d '{"symbol":"BBCA","strategy":{"kind":"builtin","name":"sma_cross","params":{"fast":10,"slow":30}},"start_date":"2020-01-01","end_date":"2026-12-30"}'

curl -s -X POST http://127.0.0.1:8787/api/optimize \
  -H 'content-type: application/json' \
  -d '{"symbol":"BBCA","strategy":{"kind":"builtin","name":"sma_cross"},"param_ranges":[{"name":"fast","start":5,"end":25,"step":5},{"name":"slow","start":30,"end":80,"step":10}],"objective":"sharpe","min_trades":5}'

curl -s -o laporan.pdf "http://127.0.0.1:8787/api/runs/<ID>/export?format=pdf"
```

## Menyajikan frontend

Jika `--web apps/web/dist` disediakan, server menyajikan SPA Svelte dan fallback ke `index.html` untuk rute non-API.
