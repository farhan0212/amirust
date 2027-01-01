//! Server HTTP/JSON lokal untuk AmiRust: menyajikan API dan (opsional) frontend hasil build.
//! Mode pengembangan: `cargo run -p ab-server` lalu frontend Vite mem-proxy `/api` ke sini.

pub mod desktop;

use ab_core::{
    time, BacktestConfig, BarSeries, Instrument, PortfolioConfig, StrategySelection,
};
use ab_data::{fetch_yahoo, parse_csv, DataError, Store, SymbolInfo, SymbolMeta};
use ab_engine::portfolio::run_backtest_portfolio;
use ab_engine::{run_backtest_with_series, BacktestResult};
use ab_indicators as ta;
use ab_optimize::{
    monte_carlo, walk_forward, MonteCarloConfig, MonteCarloMethod, Objective,
    OptimizeError, ParamRange, WalkForwardConfig,
};
use ab_report::{equity_csv, orders_csv, report_html, report_json, report_pdf, trades_csv};
use ab_strategy::{
    generate_symbol_signals_with_run, generate_with_ctx, list_strategies, selection_needs_foreign,
    RunState, StrategyError,
};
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
                "name": "Custom backtester (actionPortfolio)",
                "code": r#"fast = MA(C, 5);
slow = MA(C, 20);
Buy = Cross(fast, slow);
Sell = Cross(slow, fast);
PositionSize = -40;
if (Status("action") == actionPortfolio) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        bo.HandleStops();
        bo.ProcessTradeSignals(i);
    }
    bo.PostProcess();
    AddCustomMetric("trades", bo.Stats.NumTrades, combineLast);
}"#
            },
            {
                "name": "Custom backtester (actionBacktest)",
                "code": r#"fast = MA(C, 5);
slow = MA(C, 20);
Buy = Cross(fast, slow);
Sell = Cross(slow, fast);
PositionSize = -100;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        bo.HandleStops();
        bo.ProcessTradeSignals(i);
    }
    bo.PostProcess();
    AddCustomMetric("final equity", bo.Equity, combineLast);
}"#
            },
            {
                "name": "Multi-simbol Foreign + StaticVar (formula)",
                "code": r#"bench = Foreign("BBCA", "C");
rel = C / bench;
StaticVarSet("lastClose", LastValue(C));
Buy = Cross(MA(C, 10), MA(C, 30)) AND rel > 0.5;
Sell = Cross(MA(C, 30), MA(C, 10));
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
        let extras = if selection_needs_foreign(&req.strategy) {
            store.load_all_series().unwrap_or_default()
        } else {
            Vec::new()
        };
        let res = run_backtest_with_series(
            &meta.instrument.symbol,
            &inst,
            &filtered.bars,
            &req.strategy,
            &cfg,
            Some(meta.source),
            meta.adjusted,
            benchmark.as_ref(),
            &extras,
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
    let mut run_state = RunState::default();
    let mut all_series = series_list.clone();
    if selection_needs_foreign(&req.strategy) {
        for s in store.load_all_series().unwrap_or_default() {
            if !all_series.iter().any(|x| x.symbol.eq_ignore_ascii_case(&s.symbol)) {
                all_series.push(s);
            }
        }
    }
    let candidates = generate_symbol_signals_with_run(&valid, &req.strategy, &all_series, &mut run_state)
        .map_err(ApiError::from)?;
    let instrument = metas[0].instrument.clone();
    let data_source = metas.first().map(|m| m.source.clone());
    let adjusted = !metas.is_empty() && metas.iter().all(|m| m.adjusted);
    let benchmark = cfg
        .benchmark
        .as_ref()
        .and_then(|b| store.load_series(b).ok())
        .map(|(_, s, _)| s);
    let mut res = run_backtest_portfolio(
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
    res.manifest.warnings = run_state.warnings.clone();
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

#[derive(Deserialize)]
struct ScanReq {
    #[serde(default)]
    symbols: Vec<String>,
    strategy: StrategySelection,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    end_date: Option<String>,
}

fn run_scan_or_explore(store: &Store, req: &ScanReq, explore: bool) -> Result<Value, ApiError> {
    let mut symbols: Vec<String> = Vec::new();
    for s in &req.symbols {
        let k = Store::key(s);
        if !k.is_empty() && !symbols.contains(&k) {
            symbols.push(k);
        }
    }
    if symbols.is_empty() {
        return Err(ApiError::bad("symbols minimal berisi 1 simbol"));
    }
    let start = req.start_date.as_deref().and_then(time::parse_date_ms);
    let end = req.end_date.as_deref().and_then(time::parse_date_ms);
    let all_series = if selection_needs_foreign(&req.strategy) {
        store.load_all_series().unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut meta_series: std::collections::HashMap<String, BarSeries> = std::collections::HashMap::new();
    for s in &all_series {
        meta_series.insert(s.symbol.to_ascii_uppercase(), s.clone());
    }
    let mut skipped = Vec::new();
    let mut rows: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut sort_spec: Vec<(String, bool)> = Vec::new();
    for sym in &symbols {
        let Ok((_inst, series, _meta)) = store.load_series(sym) else {
            skipped.push(sym.clone());
            continue;
        };
        let filtered = series.filter_range(start, end);
        if filtered.bars.is_empty() {
            skipped.push(sym.clone());
            continue;
        }
        let mut fmap = meta_series.clone();
        fmap.insert(sym.to_ascii_uppercase(), filtered.clone());
        let mut run = RunState::default();
        run.action = if explore { 4.0 } else { 3.0 };
        let sig = generate_with_ctx(&req.strategy, sym, &filtered.bars, Some(&fmap), &mut run)
            .map_err(ApiError::from)?;
        for w in &run.warnings {
            if !warnings.contains(w) {
                warnings.push(w.clone());
            }
        }
        if sig.sort_columns.len() > 0 && sort_spec.is_empty() {
            sort_spec = sig.sort_columns.clone();
        }
        for i in 0..filtered.bars.len() {
            let pass = if explore {
                sig.filter.as_ref().map(|f| f.get(i).copied().unwrap_or(false)).unwrap_or(false)
            } else if sig.filter.is_some() {
                sig.filter.as_ref().map(|f| f.get(i).copied().unwrap_or(false)).unwrap_or(false)
            } else {
                sig.entry_long.get(i).copied().unwrap_or(false)
                    || sig.exit_long.get(i).copied().unwrap_or(false)
                    || sig.entry_short.get(i).copied().unwrap_or(false)
                    || sig.exit_short.get(i).copied().unwrap_or(false)
            };
            if !pass {
                continue;
            }
            let b = &filtered.bars[i];
            if explore {
                let mut cols = serde_json::Map::new();
                for c in &sig.columns {
                    cols.insert(c.name.clone(), json!(c.values.get(i).copied().unwrap_or(f64::NAN)));
                }
                let mut tcols = serde_json::Map::new();
                for c in &sig.text_columns {
                    tcols.insert(c.name.clone(), json!(c.values.get(i).cloned().unwrap_or_default()));
                }
                rows.push(json!({
                    "symbol": sym,
                    "ts": b.ts,
                    "date": time::format_date(b.ts),
                    "bar": i,
                    "close": b.close,
                    "columns": cols,
                    "text_columns": tcols,
                }));
            } else {
                rows.push(json!({
                    "symbol": sym,
                    "ts": b.ts,
                    "date": time::format_date(b.ts),
                    "bar": i,
                    "close": b.close,
                    "buy": sig.entry_long.get(i).copied().unwrap_or(false),
                    "sell": sig.exit_long.get(i).copied().unwrap_or(false),
                    "short": sig.entry_short.get(i).copied().unwrap_or(false),
                    "cover": sig.exit_short.get(i).copied().unwrap_or(false),
                    "filter": sig.filter.as_ref().and_then(|f| f.get(i).copied()).unwrap_or(false),
                }));
            }
        }
    }
    if explore && !sort_spec.is_empty() {
        let key_of = |row: &Value, name: &str| -> f64 {
            if let Some(v) = row.get("columns").and_then(|c| c.get(name)).and_then(|v| v.as_f64()) {
                return v;
            }
            if let Some(v) = row.get("text_columns").and_then(|c| c.get(name)).and_then(|v| v.as_str()) {
                return v.parse::<f64>().unwrap_or(f64::NAN);
            }
            row.get(name).and_then(|v| v.as_f64()).unwrap_or(f64::NAN)
        };
        rows.sort_by(|a, b| {
            for (name, asc) in &sort_spec {
                let va = key_of(a, name);
                let vb = key_of(b, name);
                let ord = match (va.is_finite(), vb.is_finite()) {
                    (true, true) => va.partial_cmp(&vb).unwrap_or(std::cmp::Ordering::Equal),
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    _ => std::cmp::Ordering::Equal,
                };
                let ord = if *asc { ord } else { ord.reverse() };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            let sa = a.get("symbol").and_then(|v| v.as_str()).unwrap_or("");
            let sb = b.get("symbol").and_then(|v| v.as_str()).unwrap_or("");
            sa.cmp(sb).then_with(|| {
                a.get("bar").and_then(|v| v.as_u64()).cmp(&b.get("bar").and_then(|v| v.as_u64()))
            })
        });
    }
    Ok(json!({
        "rows": rows,
        "skipped_symbols": skipped,
        "warnings": warnings,
    }))
}

async fn scan(
    State(st): State<AppState>,
    Json(req): Json<ScanReq>,
) -> Result<Json<Value>, ApiError> {
    let store = st.store.clone();
    let out = tokio::task::spawn_blocking(move || run_scan_or_explore(&store, &req, false))
        .await
        .map_err(|e| ApiError::internal(format!("task scan gagal: {e}")))??;
    Ok(Json(out))
}

async fn explore(
    State(st): State<AppState>,
    Json(req): Json<ScanReq>,
) -> Result<Json<Value>, ApiError> {
    let store = st.store.clone();
    let out = tokio::task::spawn_blocking(move || run_scan_or_explore(&store, &req, true))
        .await
        .map_err(|e| ApiError::internal(format!("task explore gagal: {e}")))??;
    Ok(Json(out))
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
    #[serde(default)]
    smart: bool,
    #[serde(default)]
    seed: Option<u64>,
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
        let res = ab_optimize::grid_search_opts(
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
            req.smart,
            req.seed.unwrap_or(42),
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
    #[serde(default)]
    symbols: Option<Vec<String>>,
}

async fn walk_forward_handler(
    State(st): State<AppState>,
    Json(req): Json<WalkForwardReq>,
) -> Result<Json<ab_optimize::WalkForwardResult>, ApiError> {
    let store = st.store.clone();
    let out = tokio::task::spawn_blocking(move || -> Result<ab_optimize::WalkForwardResult, ApiError> {
        let (inst, filtered, meta, cfg, benchmark) =
            prepare_backtest(&store, &req.symbol, req.config, req.start_date.as_deref(), req.end_date.as_deref())?;
        let res = if let Some(symbols) = req.symbols.clone() {
            let mut series = Vec::new();
            let mut inst2 = inst.clone();
            for sym in &symbols {
                let (i, s, _m) = store.load_series(sym)?;
                inst2 = i;
                series.push(s.filter_range(cfg.start, cfg.end));
            }
            let mut cfg2 = cfg.clone();
            if cfg2.portfolio.is_none() {
                cfg2.portfolio = Some(ab_core::PortfolioConfig {
                    max_open_positions: symbols.len().max(1),
                    ..Default::default()
                });
            }
            ab_optimize::walk_forward_portfolio(
                &symbols.join(","),
                &symbols,
                &series,
                &inst2,
                benchmark.as_ref(),
                Some(meta.source.clone()),
                meta.adjusted,
                &req.strategy,
                &cfg2,
                &req.param_ranges,
                &req.wf,
            )?
        } else {
            walk_forward(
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
            )?
        };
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
    #[serde(default)]
    pos_size_shares: Option<f64>,
    #[serde(default)]
    pos_size_value: Option<f64>,
    #[serde(default)]
    pos_size_pct_equity: Option<f64>,
    #[serde(default)]
    negative_drawdown: Option<bool>,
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
            pos_size_shares: req.pos_size_shares,
            pos_size_value: req.pos_size_value,
            pos_size_pct_equity: req.pos_size_pct_equity,
            negative_drawdown: req.negative_drawdown.unwrap_or(false),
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
    let (body, content_type, ext): (Vec<u8>, &str, &str) = match fmt.as_str() {
        "html" | "htm" => (report_html(&res).into_bytes(), "text/html; charset=utf-8", "html"),
        "html_bundle" => {
            let files = ab_report::report_html_bundle(&res);
            let index = files
                .into_iter()
                .find(|(n, _)| n == "index.html")
                .map(|(_, b)| b)
                .unwrap_or_default();
            (index.into_bytes(), "text/html; charset=utf-8", "html")
        }
        "pdf" => (report_pdf(&res), "application/pdf", "pdf"),
        "csv" | "trades" | "trades_csv" => (trades_csv(&res).into_bytes(), "text/csv; charset=utf-8", "csv"),
        "equity_csv" | "equity" => (equity_csv(&res).into_bytes(), "text/csv; charset=utf-8", "csv"),
        "orders_csv" | "orders" => (orders_csv(&res).into_bytes(), "text/csv; charset=utf-8", "csv"),
        "json" => (report_json(&res).into_bytes(), "application/json; charset=utf-8", "json"),
        other => {
            return Err(ApiError::bad(format!(
                "format ekspor tidak dikenal: {other} (gunakan html, html_bundle, pdf, csv, equity_csv, orders_csv, json)"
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


async fn origin_guard(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if let Some(origin) = req.headers().get("origin").and_then(|v| v.to_str().ok()) {
        let ok = origin.starts_with("http://127.0.0.1")
            || origin.starts_with("http://localhost")
            || origin == "tauri://localhost"
            || origin.starts_with("https://tauri.localhost")
            || origin.starts_with("http://tauri.localhost");
        if !ok {
            return (StatusCode::FORBIDDEN, "origin tidak diizinkan").into_response();
        }
    }
    next.run(req).await
}

/// Bangun router API + static frontend (dipakai server CLI dan desktop Tauri).
pub fn build_router(store: Store, web_dir: PathBuf) -> Router {
    let index = web_dir.join("index.html");
    let static_service = ServeDir::new(&web_dir).fallback(ServeFile::new(index));
    let state = AppState { store };
    Router::new()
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
        .route("/api/scan", post(scan))
        .route("/api/explore", post(explore))
        .route("/api/optimize", post(optimize))
        .route("/api/walkforward", post(walk_forward_handler))
        .route("/api/runs", get(list_runs))
        .route("/api/runs/:id", get(get_run))
        .route("/api/runs/:id/montecarlo", post(monte_carlo_run))
        .route("/api/runs/:id/export", get(export_run))
        .with_state(state)
        .layer(axum::middleware::from_fn(origin_guard))
        .fallback_service(static_service)
}

/// Jalankan server pada listener yang sudah dibuat (mis. port acak untuk Tauri).
pub async fn serve_listener(
    listener: tokio::net::TcpListener,
    store: Store,
    web_dir: PathBuf,
) -> std::io::Result<()> {
    if let Err(e) = store.ensure() {
        eprintln!("Gagal menyiapkan direktori data {}: {e}", store.dir.display());
    }
    let app = build_router(store, web_dir);
    axum::serve(listener, app).await.map_err(|e| std::io::Error::other(e.to_string()))
}

/// Jalankan server di alamat tertentu.
pub async fn serve(
    addr: SocketAddr,
    store: Store,
    web_dir: PathBuf,
) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    serve_listener(listener, store, web_dir).await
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

    #[test]
    fn scan_and_explore_endpoints_return_exact_rows_and_columns() {
        let store = temp_store("scan");
        seed(&store, "SYM_A", &[100.0, 110.0, 105.0, 120.0]);
        seed(&store, "SYM_B", &[50.0, 45.0, 55.0, 40.0]);
        let strat = StrategySelection::Formula {
            code: "Filter = C > 108; AddColumn(C, \"Close\", 1.2); AddTextColumn(\"up\", \"Note\", 1.0); SetSortColumns(\"-Close\");".into(),
            params: Default::default(),
        };
        let rq = ScanReq { symbols: vec!["SYM_A".into(), "SYM_B".into(), "NOPE".into()], strategy: strat.clone(), start_date: None, end_date: None };
        let ex = run_scan_or_explore(&store, &rq, true).unwrap();
        let rows = ex["rows"].as_array().unwrap();
        // Hanya SYM_A bar 110 dan 120 yang >108; diurutkan -Close.
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["symbol"], "SYM_A");
        assert_eq!(rows[0]["close"], 120.0);
        assert_eq!(rows[0]["columns"]["Close"], 120.0);
        assert_eq!(rows[0]["text_columns"]["Note"], "up");
        assert_eq!(rows[1]["close"], 110.0);
        assert_eq!(ex["skipped_symbols"], serde_json::json!(["NOPE"]));
        let scan_strat = StrategySelection::Formula {
            code: "Buy = C > 108; Sell = C < 45;".into(),
            params: Default::default(),
        };
        let rq2 = ScanReq { symbols: vec!["SYM_A".into(), "SYM_B".into()], strategy: scan_strat, start_date: None, end_date: None };
        let sc = run_scan_or_explore(&store, &rq2, false).unwrap();
        let srows = sc["rows"].as_array().unwrap();
        // SYM_A: 110 buy, 120 buy; SYM_B: 40 sell
        assert_eq!(srows.len(), 3);
        assert!(srows.iter().any(|r| r["symbol"] == "SYM_A" && r["buy"] == true));
        assert!(srows.iter().any(|r| r["symbol"] == "SYM_B" && r["sell"] == true));
        let _ = std::fs::remove_dir_all(&store.dir);
    }

}
