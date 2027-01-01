//! Server HTTP/JSON lokal untuk AmiRust: menyajikan API dan (opsional) frontend hasil build.
//! Mode pengembangan: `cargo run -p ab-server` lalu frontend Vite mem-proxy `/api` ke sini.

use ab_core::{
    time, BacktestConfig, BarSeries, Instrument, PortfolioConfig, StrategySelection,
};
use ab_data::{default_data_dir, fetch_yahoo, parse_csv, DataError, Store, SymbolInfo, SymbolMeta};
use ab_engine::portfolio::run_backtest_portfolio;
use ab_engine::{run_backtest, BacktestResult};
use ab_indicators as ta;
use ab_optimize::{
    grid_search, monte_carlo, walk_forward, MonteCarloConfig, MonteCarloMethod, Objective,
    OptimizeError, ParamRange, WalkForwardConfig,
};
use ab_report::{equity_csv, report_html, report_json, trades_csv};
use ab_strategy::{generate_symbol_signals, list_strategies, StrategyError};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct AppState {
    store: Store,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: msg.into(),
        }
    }
    fn internal(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: msg.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

impl From<DataError> for ApiError {
    fn from(e: DataError) -> Self {
        match e {
            DataError::NotFound(_) => Self {
                status: StatusCode::NOT_FOUND,
                message: e.to_string(),
            },
            _ => Self {
                status: StatusCode::BAD_REQUEST,
                message: e.to_string(),
            },
        }
    }
}

impl From<StrategyError> for ApiError {
    fn from(e: StrategyError) -> Self {
        Self::bad(e.to_string())
    }
}

impl From<OptimizeError> for ApiError {
    fn from(e: OptimizeError) -> Self {
        Self::bad(e.to_string())
    }
}

/// Muat data simbol + benchmark, terapkan filter tanggal, dan kembalikan input siap backtest.
fn prepare_backtest(
    store: &Store,
    symbol: &str,
    mut cfg: BacktestConfig,
    start_date: Option<&str>,
    end_date: Option<&str>,
) -> Result<(Instrument, BarSeries, SymbolMeta, BacktestConfig, Option<BarSeries>), ApiError> {
    let (inst, series, meta) = store.load_series(symbol)?;
    if let Some(d) = start_date.and_then(time::parse_date_ms) {
        cfg.start = Some(d);
    }
    if let Some(d) = end_date.and_then(time::parse_date_ms) {
        cfg.end = Some(d);
    }
    let filtered = series.filter_range(cfg.start, cfg.end);
    if filtered.bars.is_empty() {
        return Err(ApiError::bad("rentang tanggal tidak berisi data"));
    }
    let benchmark = cfg
        .benchmark
        .as_ref()
        .and_then(|b| store.load_series(b).ok())
        .map(|(_, s, _)| s);
    Ok((inst, filtered, meta, cfg, benchmark))
}

fn default_true() -> bool {
    true
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "name": "AmiRust", "version": env!("CARGO_PKG_VERSION") }))
}

async fn symbols(State(st): State<AppState>) -> Result<Json<Vec<SymbolInfo>>, ApiError> {
    Ok(Json(st.store.list_series()?))
}

#[derive(Deserialize)]
struct FetchReq {
    symbol: String,
    #[serde(default = "default_true")]
    adjusted: bool,
    start: Option<String>,
    end: Option<String>,
}

async fn fetch_symbol(
    State(st): State<AppState>,
    Json(req): Json<FetchReq>,
) -> Result<Json<Value>, ApiError> {
    let start = req.start.as_deref().and_then(time::parse_date_ms);
    let end = req.end.as_deref().and_then(time::parse_date_ms);
    let adjusted = req.adjusted;
    let symbol = req.symbol.clone();
    let store = st.store.clone();
    // fetch jaringan di thread blocking
    let meta = tokio::task::spawn_blocking(move || -> Result<ab_data::SymbolMeta, DataError> {
        let (inst, series, source) = fetch_yahoo(&symbol, start, end, adjusted)?;
        store.save_series(&inst, &series, &source, time::now_ms())
    })
    .await
    .map_err(|e| ApiError::internal(format!("task fetch gagal: {e}")))??;
    Ok(Json(json!({ "ok": true, "symbol": meta.instrument.symbol, "meta": meta.info(), "instrument": meta.instrument })))
}

#[derive(Deserialize)]
struct ImportReq {
    symbol: String,
    csv: String,
    #[serde(default = "default_true")]
    adjusted: bool,
}

async fn import_symbol(
    State(st): State<AppState>,
    Json(req): Json<ImportReq>,
) -> Result<Json<Value>, ApiError> {
    let symbol = req.symbol.trim().to_string();
    if symbol.is_empty() {
        return Err(ApiError::bad("symbol wajib diisi"));
    }
    let parsed = parse_csv(&req.csv, &symbol, req.adjusted)?;
    let inst = Instrument::idx(Store::key(&symbol));
    let meta = st.store.save_series(&inst, &parsed.series, "csv", time::now_ms())?;
    Ok(Json(json!({
        "ok": true,
        "symbol": meta.instrument.symbol,
        "bars": meta.bars,
        "skipped": parsed.skipped,
        "warnings": parsed.warnings,
        "meta": meta.info(),
    })))
}

async fn delete_symbol(
    State(st): State<AppState>,
    Path(symbol): Path<String>,
) -> Result<Json<Value>, ApiError> {
    st.store.delete_series(&symbol)?;
    Ok(Json(json!({ "ok": true, "symbol": Store::key(&symbol) })))
}

async fn bars(
    State(st): State<AppState>,
    Path(symbol): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (inst, series, meta) = st.store.load_series(&symbol)?;
    Ok(Json(json!({
        "symbol": inst.symbol,
        "instrument": inst,
        "adjusted": series.adjusted,
        "source": meta.source,
        "bars": series.bars,
    })))
}

#[derive(Deserialize)]
struct IndicatorSpec {
    name: String,
    #[serde(default)]
    period: Option<usize>,
    #[serde(default)]
    period2: Option<usize>,
}

#[derive(Deserialize)]
struct IndicatorReq {
    symbol: String,
    indicators: Vec<IndicatorSpec>,
}

fn opt_vec(v: &[f64]) -> Vec<Option<f64>> {
    v.iter().map(|x| if x.is_finite() { Some(*x) } else { None }).collect()
}

async fn indicators(
    State(st): State<AppState>,
    Json(req): Json<IndicatorReq>,
) -> Result<Json<Value>, ApiError> {
    let (_inst, series, _meta) = st.store.load_series(&req.symbol)?;
    let closes: Vec<f64> = series.bars.iter().map(|b| b.close).collect();
    let highs: Vec<f64> = series.bars.iter().map(|b| b.high).collect();
    let lows: Vec<f64> = series.bars.iter().map(|b| b.low).collect();
    let mut lines: Vec<Value> = Vec::new();
    for spec in &req.indicators {
        let name = spec.name.to_ascii_lowercase();
        let p = spec.period.unwrap_or(20).max(1);
        let p2 = spec.period2.unwrap_or(9).max(1);
        match name.as_str() {
            "sma" | "ma" => {
                let v = ta::sma(&closes, p);
                lines.push(json!({ "key": format!("sma_{p}"), "label": format!("SMA {p}"), "kind": "sma", "period": p, "values": opt_vec(&v) }));
            }
            "ema" => {
                let v = ta::ema(&closes, p);
                lines.push(json!({ "key": format!("ema_{p}"), "label": format!("EMA {p}"), "kind": "ema", "period": p, "values": opt_vec(&v) }));
            }
            "rsi" => {
                let v = ta::rsi(&closes, p);
                lines.push(json!({ "key": format!("rsi_{p}"), "label": format!("RSI {p}"), "kind": "rsi", "period": p, "values": opt_vec(&v) }));
            }
            "atr" => {
                let v = ta::atr(&highs, &lows, &closes, p);
                lines.push(json!({ "key": format!("atr_{p}"), "label": format!("ATR {p}"), "kind": "atr", "period": p, "values": opt_vec(&v) }));
            }
            "bollinger" | "bb" => {
                let mid = ta::sma(&closes, p);
                let sd = ta::stddev(&closes, p);
                let mult = p2 as f64 / 10.0 * 2.0; // default p2=9 -> mult 1.8? gunakan 2.0 standar
                let mult = if spec.period2.is_some() { mult } else { 2.0 };
                let upper: Vec<f64> = (0..closes.len()).map(|i| mid[i] + mult * sd[i]).collect();
                let lower: Vec<f64> = (0..closes.len()).map(|i| mid[i] - mult * sd[i]).collect();
                lines.push(json!({ "key": format!("bb_upper_{p}"), "label": format!("BB Upper {p}"), "kind": "bollinger", "period": p, "values": opt_vec(&upper) }));
                lines.push(json!({ "key": format!("bb_mid_{p}"), "label": format!("BB Mid {p}"), "kind": "bollinger", "period": p, "values": opt_vec(&mid) }));
                lines.push(json!({ "key": format!("bb_lower_{p}"), "label": format!("BB Lower {p}"), "kind": "bollinger", "period": p, "values": opt_vec(&lower) }));
            }
            other => {
                return Err(ApiError::bad(format!("indikator tidak dikenal: {other}")));
            }
        }
    }
    Ok(Json(json!({ "symbol": req.symbol, "lines": lines })))
}

#[derive(Deserialize)]
struct FormulaParamsReq {
    code: String,
}

/// Deteksi parameter `Optimize()`/`Param()` di formula AFL-like (untuk UI grid).
async fn formula_params_handler(
    Json(req): Json<FormulaParamsReq>,
) -> Result<Json<Value>, ApiError> {
    let params = ab_strategy::formula_params(&req.code).map_err(|e| ApiError::bad(e.to_string()))?;
    Ok(Json(json!({ "params": params })))
}

async fn strategies() -> Json<Value> {
    let list = list_strategies();
    Json(json!({
        "strategies": list,
        "formula_templates": [
            {
                "name": "SMA Cross + Optimize (formula)",
                "code": "fast = Optimize(\"fast\", 10, 5, 25, 5);\nslow = Optimize(\"slow\", 30, 20, 80, 10);\nBuy = Cross(MA(C, fast), MA(C, slow));\nSell = Cross(MA(C, slow), MA(C, fast));\nPositionSize = -100;"
            },
            {
                "name": "SMA Cross (formula)",
                "code": "fast = MA(C, 10);\nslow = MA(C, 30);\nBuy = Cross(fast, slow);\nSell = Cross(slow, fast);\nPositionSize = -100;"
            },
            {
                "name": "RSI Reversion (formula)",
                "code": "r = RSI(C, 14);\nBuy = Cross(30, r);\nSell = Cross(r, 70);\nPositionSize = -100;"
            },
            {
                "name": "Breakout + ATR trailing stop (formula)",
                "code": r#"upper = Ref(HHV(H, 20), 1);
lower = Ref(LLV(L, 10), 1);
Buy = Cross(C, upper);
Sell = Cross(lower, C);
ApplyStop(stopTypeTrailing, stopModePoint, 2 * ATR(14));
ApplyStop(stopTypeProfit, stopModePercent, 25);
PositionSize = -100;"#
            },
            {
                "name": "Loop + fungsi + stop loss (formula)",
                "code": r#"function BreakLevel(n) {
    hh = HHV(H, n);
    level = 0;
    for (i = 0; i < BarCount; i++) {
        if (i >= n) { level[i] = hh[i]; } else { level[i] = H[i]; }
    }
    return Ref(level, 1);
}
upper = BreakLevel(20);
Buy = Cross(C, upper);
Sell = BarsSince(Buy) >= 20 OR Cross(Ref(LLV(L, 10), 1), C);
ApplyStop(stopTypeLoss, stopModePercent, 8);
SetOption("InitialEquity", 100000000);
PositionSize = -100;"#
            },
            {
                "name": "RSI + Stochastic + ADX (formula)",
                "code": r#"r = RSI(C, 14);
k = StochK(14, 3);
d = StochD(14, 3, 3);
adxLine = ADX(14);
Buy = Cross(k, d) AND k < 30 AND adxLine > 20;
Sell = Cross(d, k) OR r > 70;
ApplyStop(stopTypeProfit, stopModePercent, 15);
PositionSize = -100;"#
            },
            {
                "name": "Trade delay + BuyPrice (formula)",
                "code": r#"fast = EMA(C, 10);
slow = EMA(C, 30);
Buy = Cross(fast, slow);
Sell = Cross(slow, fast);
SetTradeDelays(1, 1, 1, 1);
BuyPrice = Open;
SellPrice = Open;
PositionSize = -100;"#
            },
            {
                "name": "Scaling multi-leg (portofolio)",
                "code": r#"fast = MA(C, 5);
slow = MA(C, 20);
mid = MA(C, 10);
Buy = Cross(fast, slow);
Sell = Cross(slow, fast);
ScaleIn = Cross(C, mid) AND BarsSince(Buy) > 3;
ScaleOut = Cross(mid, C);
PositionSize = -30;"#
            }
        ]
    }))
}

#[derive(Deserialize)]
struct BacktestReq {
    symbol: String,
    strategy: StrategySelection,
    #[serde(default)]
    config: BacktestConfig,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    end_date: Option<String>,
}

async fn backtest(
    State(st): State<AppState>,
    Json(req): Json<BacktestReq>,
) -> Result<Json<BacktestResult>, ApiError> {
    let store = st.store.clone();
    let result = tokio::task::spawn_blocking(move || -> Result<BacktestResult, ApiError> {
        let (inst, series, meta) = store.load_series(&req.symbol)?;
        let mut cfg = req.config;
        if let Some(d) = req.start_date.as_deref().and_then(time::parse_date_ms) {
            cfg.start = Some(d);
        }
        if let Some(d) = req.end_date.as_deref().and_then(time::parse_date_ms) {
            cfg.end = Some(d);
        }
        let filtered = series.filter_range(cfg.start, cfg.end);
        if filtered.bars.is_empty() {
            return Err(ApiError::bad("rentang tanggal tidak berisi data"));
        }
        let benchmark = cfg
            .benchmark
            .as_ref()
            .and_then(|b| store.load_series(b).ok())
            .map(|(_, s, _)| s);
        let res = run_backtest(
            &meta.instrument.symbol,
            &inst,
            &filtered.bars,
            &req.strategy,
            &cfg,
            Some(meta.source),
            meta.adjusted,
            benchmark.as_ref(),
        )
        .map_err(|e| ApiError::bad(e.to_string()))?;
        store.save_run(&res).map_err(ApiError::from)?;
        Ok(res)
    })
    .await
    .map_err(|e| ApiError::internal(format!("task backtest gagal: {e}")))??;
    Ok(Json(result))
}

#[derive(Deserialize)]
struct PortfolioBacktestReq {
    symbols: Vec<String>,
    strategy: StrategySelection,
    #[serde(default)]
    config: BacktestConfig,
    portfolio: PortfolioConfig,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    end_date: Option<String>,
}

#[derive(serde::Serialize)]
struct PortfolioBacktestResponse {
    #[serde(flatten)]
    result: BacktestResult,
    skipped_symbols: Vec<String>,
}

fn run_portfolio_request(
    store: &Store,
    req: &PortfolioBacktestReq,
) -> Result<PortfolioBacktestResponse, ApiError> {
    let p = &req.portfolio;
    // Raw/Raw2/Raw2Multi diperlakukan sama dengan RawMulti oleh engine.
    let _ = p;
    let mut symbols: Vec<String> = Vec::new();
    for s in &req.symbols {
        let k = Store::key(s);
        if !k.is_empty() && !symbols.contains(&k) {
            symbols.push(k);
        }
    }
    if symbols.len() < 2 {
        return Err(ApiError::bad("backtest portofolio butuh minimal 2 simbol"));
    }
    let mut cfg = req.config.clone();
    if let Some(d) = req.start_date.as_deref().and_then(time::parse_date_ms) {
        cfg.start = Some(d);
    }
    if let Some(d) = req.end_date.as_deref().and_then(time::parse_date_ms) {
        cfg.end = Some(d);
    }
    cfg.portfolio = Some(req.portfolio.clone());

    let mut valid: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut series_list: Vec<BarSeries> = Vec::new();
    let mut metas: Vec<SymbolMeta> = Vec::new();
    for sym in &symbols {
        match store.load_series(sym) {
            Ok((_inst, series, meta)) => {
                let filtered = series.filter_range(cfg.start, cfg.end);
                if filtered.bars.is_empty() {
                    skipped.push(sym.clone());
                    continue;
                }
                valid.push(sym.clone());
                series_list.push(filtered);
                metas.push(meta);
            }
            Err(_) => skipped.push(sym.clone()),
        }
    }
    if valid.len() < 2 {
        return Err(ApiError::bad(
            "kurang dari 2 simbol yang punya data pada periode ini",
        ));
    }
    let candidates = generate_symbol_signals(&valid, &req.strategy, &series_list)
        .map_err(ApiError::from)?;
    let instrument = metas[0].instrument.clone();
    let data_source = metas.first().map(|m| m.source.clone());
    let adjusted = !metas.is_empty() && metas.iter().all(|m| m.adjusted);
    let benchmark = cfg
        .benchmark
        .as_ref()
        .and_then(|b| store.load_series(b).ok())
        .map(|(_, s, _)| s);
    let res = run_backtest_portfolio(
        candidates,
        &series_list,
        &instrument,
        &req.strategy,
        &cfg,
        data_source,
        adjusted,
        benchmark.as_ref(),
    )
    .map_err(|e| ApiError::bad(e.to_string()))?;
    store.save_run(&res).map_err(ApiError::from)?;
    Ok(PortfolioBacktestResponse {
        result: res,
        skipped_symbols: skipped,
    })
}

async fn backtest_portfolio(
    State(st): State<AppState>,
    Json(req): Json<PortfolioBacktestReq>,
) -> Result<Json<PortfolioBacktestResponse>, ApiError> {
    let store = st.store.clone();
    let resp = tokio::task::spawn_blocking(move || run_portfolio_request(&store, &req))
        .await
        .map_err(|e| ApiError::internal(format!("task backtest portofolio gagal: {e}")))??;
    Ok(Json(resp))
}

async fn list_runs(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let runs = st.store.list_runs()?;
    Ok(Json(json!({ "runs": runs })))
}

async fn get_run(
    State(st): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<BacktestResult>, ApiError> {
    let res = st.store.load_run(&id)?;
    Ok(Json(res))
}

#[derive(Deserialize)]
struct OptimizeReq {
    symbol: String,
    strategy: StrategySelection,
    #[serde(default)]
    config: BacktestConfig,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    end_date: Option<String>,
    param_ranges: Vec<ParamRange>,
    #[serde(default)]
    objective: Objective,
    #[serde(default)]
    min_trades: Option<usize>,
    #[serde(default)]
    max_combinations: Option<usize>,
}

async fn optimize(
    State(st): State<AppState>,
    Json(req): Json<OptimizeReq>,
) -> Result<Json<ab_optimize::GridResult>, ApiError> {
    let store = st.store.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<ab_optimize::GridResult, ApiError> {
        let (inst, filtered, meta, cfg, benchmark) =
            prepare_backtest(&store, &req.symbol, req.config, req.start_date.as_deref(), req.end_date.as_deref())?;
        let min_trades = req.min_trades.unwrap_or(0);
        let max_combinations = req.max_combinations.unwrap_or(2000);
        let res = grid_search(
            &meta.instrument.symbol,
            &inst,
            &filtered.bars,
            benchmark.as_ref(),
            Some(meta.source.clone()),
            meta.adjusted,
            &req.strategy,
            &cfg,
            &req.param_ranges,
            req.objective,
            min_trades,
            max_combinations,
        )?;
        Ok(res)
    })
    .await
    .map_err(|e| ApiError::internal(format!("task optimasi gagal: {e}")))??;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct WalkForwardReq {
    symbol: String,
    strategy: StrategySelection,
    #[serde(default)]
    config: BacktestConfig,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    end_date: Option<String>,
    param_ranges: Vec<ParamRange>,
    #[serde(default)]
    wf: WalkForwardConfig,
}

async fn walk_forward_handler(
    State(st): State<AppState>,
    Json(req): Json<WalkForwardReq>,
) -> Result<Json<ab_optimize::WalkForwardResult>, ApiError> {
    let store = st.store.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<ab_optimize::WalkForwardResult, ApiError> {
        let (inst, filtered, meta, cfg, benchmark) =
            prepare_backtest(&store, &req.symbol, req.config, req.start_date.as_deref(), req.end_date.as_deref())?;
        let res = walk_forward(
            &meta.instrument.symbol,
            &inst,
            &filtered.bars,
            benchmark.as_ref(),
            Some(meta.source.clone()),
            meta.adjusted,
            &req.strategy,
            &cfg,
            &req.param_ranges,
            &req.wf,
        )?;
        Ok(res)
    })
    .await
    .map_err(|e| ApiError::internal(format!("task walk-forward gagal: {e}")))??;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct MonteCarloReq {
    #[serde(default)]
    runs: Option<usize>,
    #[serde(default)]
    seed: Option<u64>,
    #[serde(default)]
    method: Option<MonteCarloMethod>,
    #[serde(default)]
    horizon_days: Option<usize>,
}

async fn monte_carlo_run(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<MonteCarloReq>,
) -> Result<Json<ab_optimize::MonteCarloResult>, ApiError> {
    let store = st.store.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<ab_optimize::MonteCarloResult, ApiError> {
        let res = store.load_run(&id)?;
        let def = MonteCarloConfig::default();
        let cfg = MonteCarloConfig {
            runs: req.runs.unwrap_or(def.runs),
            seed: req.seed.unwrap_or(def.seed),
            method: req.method.unwrap_or(def.method),
            horizon_days: req.horizon_days,
        };
        let out = monte_carlo(&res, &cfg)?;
        Ok(out)
    })
    .await
    .map_err(|e| ApiError::internal(format!("task monte carlo gagal: {e}")))??;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct ExportQuery {
    #[serde(default)]
    format: Option<String>,
}

async fn export_run(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let res = st.store.load_run(&id)?;
    let fmt = q
        .format
        .unwrap_or_else(|| "html".into())
        .to_ascii_lowercase();
    let (body, content_type, ext) = match fmt.as_str() {
        "html" | "htm" => (report_html(&res), "text/html; charset=utf-8", "html"),
        "csv" | "trades" | "trades_csv" => (trades_csv(&res), "text/csv; charset=utf-8", "csv"),
        "equity_csv" | "equity" => (equity_csv(&res), "text/csv; charset=utf-8", "csv"),
        "json" => (report_json(&res), "application/json; charset=utf-8", "json"),
        other => {
            return Err(ApiError::bad(format!(
                "format ekspor tidak dikenal: {other} (gunakan html, csv, equity_csv, json)"
            )));
        }
    };
    let safe_symbol: String = res
        .manifest
        .symbol
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let prefix: String = res.manifest.id.chars().take(10).collect();
    let filename = format!("amirust-{safe_symbol}-{prefix}.{ext}");
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok((headers, body).into_response())
}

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
    let state = AppState { store };

    let index = web_dir.join("index.html");
    let static_service = ServeDir::new(&web_dir).fallback(ServeFile::new(index));

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/symbols", get(symbols))
        .route("/api/symbols/fetch", post(fetch_symbol))
        .route("/api/symbols/import", post(import_symbol))
        .route("/api/symbols/:symbol", delete(delete_symbol))
        .route("/api/bars/:symbol", get(bars))
        .route("/api/indicators", post(indicators))
        .route("/api/strategies", get(strategies))
        .route("/api/formula/params", post(formula_params_handler))
        .route("/api/backtest", post(backtest))
        .route("/api/backtest-portfolio", post(backtest_portfolio))
        .route("/api/optimize", post(optimize))
        .route("/api/walkforward", post(walk_forward_handler))
        .route("/api/runs", get(list_runs))
        .route("/api/runs/:id", get(get_run))
        .route("/api/runs/:id/montecarlo", post(monte_carlo_run))
        .route("/api/runs/:id/export", get(export_run))
        .with_state(state)
        .fallback_service(static_service);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    println!("AmiRust server: http://{addr}");
    println!("Data dir: {}", data_dir.display());
    println!("Web dir : {}", web_dir.display());
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Gagal bind {addr}: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("Server error: {e}");
        std::process::exit(1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ab_core::{BacktestMode, Bar, CommissionModel, SizingModel, SlippageModel};

    fn bar(day: i64, close: f64) -> Bar {
        let ts = time::parse_date_ms("2020-01-01").unwrap() + day * 86_400_000;
        Bar {
            ts,
            open: close,
            high: close + 5.0,
            low: close - 5.0,
            close,
            volume: 1_000.0,
        }
    }

    fn temp_store(tag: &str) -> Store {
        let dir = std::env::temp_dir().join(format!(
            "amirust-server-test-{tag}-{}-{}",
            std::process::id(),
            time::now_ms()
        ));
        let store = Store::new(dir);
        store.ensure().unwrap();
        store
    }

    fn seed_with_meta(store: &Store, sym: &str, closes: &[f64], adjusted: bool, source: &str) {
        let bars = closes
            .iter()
            .enumerate()
            .map(|(i, &c)| bar(i as i64, c))
            .collect();
        let series = BarSeries {
            symbol: sym.into(),
            timeframe: "1D".into(),
            adjusted,
            bars,
        };
        store
            .save_series(&Instrument::idx(sym), &series, source, 1)
            .unwrap();
    }

    fn seed(store: &Store, sym: &str, closes: &[f64]) {
        seed_with_meta(store, sym, closes, false, "test");
    }

    fn req(symbols: &[&str], portfolio: PortfolioConfig) -> PortfolioBacktestReq {
        PortfolioBacktestReq {
            symbols: symbols.iter().map(|s| s.to_string()).collect(),
            strategy: StrategySelection::Builtin {
                name: "buy_hold".into(),
                params: serde_json::json!({}),
            },
            config: BacktestConfig {
                initial_cash: 1_500_000.0,
                commission: CommissionModel::None,
                slippage: SlippageModel::None,
                sizing: SizingModel::FixedShares { shares: 100.0 },
                portfolio: None,
                ..Default::default()
            },
            portfolio,
            start_date: None,
            end_date: None,
        }
    }

    #[test]
    fn portfolio_endpoint_returns_per_symbol_stats_and_trade_symbols() {
        let store = temp_store("ok");
        seed(&store, "SYM_A", &[100.0, 110.0, 105.0, 120.0]);
        seed(&store, "SYM_B", &[200.0, 190.0, 210.0, 205.0]);
        seed(&store, "SYM_C", &[50.0, 45.0, 55.0, 40.0]);
        let r = run_portfolio_request(
            &store,
            &req(
                &["SYM_A", "SYM_B", "SYM_C"],
                PortfolioConfig {
                    max_open_positions: 2,
                    ..Default::default()
                },
            ),
        )
        .unwrap();
        assert_eq!(r.skipped_symbols.len(), 0);
        assert_eq!(r.result.symbol_stats.len(), 3);
        // ties skor 1.0 -> urutan universe: A dan B yang entry, C tidak.
        let a = r.result.symbol_stats.iter().find(|s| s.symbol == "SYM_A").unwrap();
        let b = r.result.symbol_stats.iter().find(|s| s.symbol == "SYM_B").unwrap();
        let c = r.result.symbol_stats.iter().find(|s| s.symbol == "SYM_C").unwrap();
        assert_eq!(a.trades, 1);
        assert_eq!(b.trades, 1);
        assert_eq!(c.trades, 0);
        assert_eq!(r.result.trades.len(), 2);
        assert!(r.result.trades.iter().all(|t| t.symbol.is_some()));
        let net: f64 = r.result.symbol_stats.iter().map(|s| s.net_pnl).sum();
        let trades_pnl: f64 = r.result.trades.iter().map(|t| t.pnl).sum();
        assert!((net - trades_pnl).abs() < 1e-6);
        // A beli 100 @110 (open bar1), tutup 100 @120 (open bar terakhir) = +1000
        assert!((a.net_pnl - 1000.0).abs() < 1e-6, "net A={}", a.net_pnl);
        assert_eq!(a.wins, 1);
        assert!((a.win_rate - 1.0).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&store.dir);
    }

    #[test]
    fn portfolio_endpoint_skips_missing_symbols_and_accepts_modes() {
        let store = temp_store("skip");
        seed(&store, "SYM_A", &[100.0, 110.0, 105.0, 120.0]);
        seed(&store, "SYM_B", &[200.0, 190.0, 210.0, 205.0]);
        let r = run_portfolio_request(
            &store,
            &req(
                &["SYM_A", "SYM_B", "TIDAK_ADA"],
                PortfolioConfig {
                    max_open_positions: 2,
                    ..Default::default()
                },
            ),
        )
        .unwrap();
        assert_eq!(r.skipped_symbols, vec!["TIDAK_ADA".to_string()]);
        assert_eq!(r.result.symbol_stats.len(), 2);

        let r = run_portfolio_request(
            &store,
            &req(
                &["SYM_A", "SYM_B"],
                PortfolioConfig {
                    backtest_mode: BacktestMode::Rotational,
                    rotational: true,
                    max_open_positions: 2,
                    ..Default::default()
                },
            ),
        );
        assert!(r.is_ok(), "Rotational harus diterima: {:?}", r.err().map(|e| e.message));

        let r = run_portfolio_request(
            &store,
            &req(
                &["SYM_A", "SYM_B"],
                PortfolioConfig {
                    backtest_mode: BacktestMode::RawMulti,
                    max_open_positions: 2,
                    worst_rank_held: Some(2),
                    ..Default::default()
                },
            ),
        );
        assert!(r.is_ok(), "RawMulti+worst_rank_held harus diterima: {:?}", r.err().map(|e| e.message));

        let err = run_portfolio_request(&store, &req(&["SYM_A"], PortfolioConfig::default()))
            .err()
            .unwrap();
        assert!(err.message.contains("minimal 2 simbol"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&store.dir);
    }

    #[test]
    fn portfolio_endpoint_hits_benchmark_and_persists_manifest_and_symbol_stats() {
        let store = temp_store("bench");
        seed_with_meta(&store, "SYM_A", &[100.0, 110.0, 105.0, 120.0], true, "yahoo:SYM_A.JK");
        seed_with_meta(&store, "SYM_B", &[200.0, 190.0, 210.0, 205.0], true, "yahoo:SYM_B.JK");
        seed_with_meta(&store, "IHSG", &[100.0, 120.0, 140.0, 170.0], true, "yahoo:^JKSE");
        let mut rq = req(
            &["SYM_A", "SYM_B"],
            PortfolioConfig {
                max_open_positions: 2,
                ..Default::default()
            },
        );
        rq.config.benchmark = Some("IHSG".into());
        let r = run_portfolio_request(&store, &rq).unwrap();

        // Benchmark 100 -> 170 = 70%.
        let br = r.result.metrics.benchmark_return.expect("benchmark_return harus terisi");
        assert!((br - 0.7).abs() < 1e-9, "benchmark_return={br}");
        assert!(r.result.metrics.beta.is_some());
        assert!(r.result.equity_curve.iter().any(|p| p.benchmark.is_some()));
        // Manifest memakai meta simbol (bukan hardcode).
        assert!(r.result.manifest.adjusted);
        assert_eq!(r.result.manifest.data_source.as_deref(), Some("yahoo:SYM_A.JK"));
        assert_eq!(r.result.manifest.benchmark_symbol.as_deref(), Some("IHSG"));
        assert!(r.result.manifest.benchmark_hash.is_some());
        // symbol_stats tersimpan bersama run (dibaca lagi lewat /api/runs/:id).
        assert_eq!(r.result.symbol_stats.len(), 2);
        let saved = store.load_run(&r.result.manifest.id).unwrap();
        assert_eq!(saved.symbol_stats.len(), 2);
        let a = saved.symbol_stats.iter().find(|s| s.symbol == "SYM_A").unwrap();
        assert_eq!(a.trades, 1);
        assert!((a.expectancy - a.net_pnl).abs() < 1e-9);
        assert!(a.gross_profit > 0.0);
        let _ = std::fs::remove_dir_all(&store.dir);
    }
}
