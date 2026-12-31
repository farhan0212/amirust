//! Optimasi parameter & uji robustness: grid search, walk-forward analysis,
//! dan simulasi Monte Carlo. Semua fungsi deterministik (seed eksplisit).

use ab_core::{time, BacktestConfig, Bar, BarSeries, Instrument, StrategySelection};
use ab_engine::metrics::Metrics;
use ab_engine::{run_backtest, BacktestResult, EquityPoint, Trade};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

#[derive(Debug, thiserror::Error)]
pub enum OptimizeError {
    #[error("optimasi hanya mendukung strategi bawaan (bukan formula)")]
    UnsupportedStrategy,
    #[error("rentang parameter tidak valid: {0}")]
    InvalidRange(String),
    #[error("terlalu banyak kombinasi ({0}); batas {1}")]
    TooManyCombinations(usize, usize),
    #[error("tidak ada kombinasi parameter yang valid")]
    NoValidCombination,
    #[error("data kosong")]
    NoData,
    #[error("tidak ada trade / data ekuitas tidak cukup untuk simulasi Monte Carlo")]
    NoTrades,
    #[error("konfigurasi tidak valid: {0}")]
    InvalidConfig(String),
    #[error("engine: {0}")]
    Engine(#[from] ab_engine::EngineError),
}

/// Objektif optimasi. Semua diarahkan ke nilai lebih besar = lebih baik.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    TotalReturn,
    Cagr,
    Sharpe,
    Sortino,
    Calmar,
    ProfitFactor,
    Expectancy,
    FinalEquity,
}

impl Default for Objective {
    fn default() -> Self {
        Self::Sharpe
    }
}

impl Objective {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "total_return" | "return" | "totalreturn" => Some(Self::TotalReturn),
            "cagr" => Some(Self::Cagr),
            "sharpe" => Some(Self::Sharpe),
            "sortino" => Some(Self::Sortino),
            "calmar" => Some(Self::Calmar),
            "profit_factor" | "pf" | "profitfactor" => Some(Self::ProfitFactor),
            "expectancy" => Some(Self::Expectancy),
            "final_equity" | "equity" | "finalequity" => Some(Self::FinalEquity),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::TotalReturn => "Total Return",
            Self::Cagr => "CAGR",
            Self::Sharpe => "Sharpe",
            Self::Sortino => "Sortino",
            Self::Calmar => "Calmar",
            Self::ProfitFactor => "Profit Factor",
            Self::Expectancy => "Expectancy",
            Self::FinalEquity => "Ekuitas Akhir",
        }
    }

    pub fn score(&self, m: &Metrics) -> Option<f64> {
        let v = match self {
            Self::TotalReturn => Some(m.total_return),
            Self::Cagr => Some(m.cagr),
            Self::Sharpe => m.sharpe,
            Self::Sortino => m.sortino,
            Self::Calmar => m.calmar,
            Self::ProfitFactor => m.profit_factor,
            Self::Expectancy => Some(m.expectancy),
            Self::FinalEquity => Some(m.final_equity),
        }?;
        if v.is_finite() {
            Some(v)
        } else {
            None
        }
    }
}

/// Rentang parameter inklusif: `start`, `start+step`, ..., `end`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParamRange {
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub step: f64,
}

fn range_values(r: &ParamRange) -> Result<Vec<f64>, OptimizeError> {
    if !r.start.is_finite() || !r.end.is_finite() || !r.step.is_finite() {
        return Err(OptimizeError::InvalidRange(format!(
            "{}: nilai tidak hingga",
            r.name
        )));
    }
    if r.step <= 0.0 {
        return Err(OptimizeError::InvalidRange(format!(
            "{}: step harus > 0",
            r.name
        )));
    }
    if r.end < r.start {
        return Err(OptimizeError::InvalidRange(format!(
            "{}: end harus >= start",
            r.name
        )));
    }
    let count = ((r.end - r.start) / r.step + 1e-9).floor() as usize + 1;
    if count > 5_000 {
        return Err(OptimizeError::InvalidRange(format!(
            "{}: terlalu banyak nilai ({count})",
            r.name
        )));
    }
    let vals: Vec<f64> = (0..count)
        .map(|i| {
            let v = r.start + i as f64 * r.step;
            // rapikan noise floating point
            (v * 1e9).round() / 1e9
        })
        .collect();
    Ok(vals)
}

fn combo_count(ranges: &[ParamRange]) -> Result<usize, OptimizeError> {
    let mut total: usize = 1;
    for r in ranges {
        let n = range_values(r)?.len();
        total = total
            .checked_mul(n)
            .ok_or_else(|| OptimizeError::TooManyCombinations(usize::MAX, 0))?;
    }
    Ok(total)
}

fn expand_combos(
    ranges: &[ParamRange],
    max_combinations: usize,
) -> Result<Vec<BTreeMap<String, f64>>, OptimizeError> {
    if ranges.is_empty() {
        return Err(OptimizeError::InvalidRange(
            "minimal satu parameter harus di-grid".into(),
        ));
    }
    let seen: BTreeSet<&str> = ranges.iter().map(|r| r.name.as_str()).collect();
    if seen.len() != ranges.len() {
        return Err(OptimizeError::InvalidRange(
            "nama parameter duplikat dalam grid".into(),
        ));
    }
    let total = combo_count(ranges)?;
    if total > max_combinations {
        return Err(OptimizeError::TooManyCombinations(total, max_combinations));
    }
    let mut combos: Vec<BTreeMap<String, f64>> = vec![BTreeMap::new()];
    for r in ranges {
        let vals = range_values(r)?;
        let mut next = Vec::with_capacity(combos.len() * vals.len());
        for c in &combos {
            for v in &vals {
                let mut m = c.clone();
                m.insert(r.name.clone(), *v);
                next.push(m);
            }
        }
        combos = next;
    }
    Ok(combos)
}

fn params_json(base: &serde_json::Value, combo: &BTreeMap<String, f64>) -> serde_json::Value {
    let mut m = match base {
        serde_json::Value::Object(o) => o.clone(),
        _ => serde_json::Map::new(),
    };
    for (k, v) in combo {
        m.insert(k.clone(), serde_json::json!(v));
    }
    serde_json::Value::Object(m)
}

/// Ringkasan metrik yang ringan untuk hasil grid / window.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SummaryMetrics {
    pub total_return: f64,
    pub cagr: f64,
    pub sharpe: Option<f64>,
    pub sortino: Option<f64>,
    pub calmar: Option<f64>,
    pub max_drawdown: f64,
    pub trades: usize,
    pub win_rate: f64,
    pub profit_factor: Option<f64>,
    pub expectancy: f64,
    pub final_equity: f64,
    pub volatility: f64,
    pub exposure: f64,
}

impl From<&Metrics> for SummaryMetrics {
    fn from(m: &Metrics) -> Self {
        Self {
            total_return: m.total_return,
            cagr: m.cagr,
            sharpe: m.sharpe,
            sortino: m.sortino,
            calmar: m.calmar,
            max_drawdown: m.max_drawdown,
            trades: m.trades,
            win_rate: m.win_rate,
            profit_factor: m.profit_factor,
            expectancy: m.expectancy,
            final_equity: m.final_equity,
            volatility: m.volatility,
            exposure: m.exposure,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GridCell {
    pub params: BTreeMap<String, f64>,
    pub score: Option<f64>,
    pub eligible: bool,
    pub metrics: SummaryMetrics,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GridResult {
    pub symbol: String,
    pub strategy: String,
    pub objective: Objective,
    pub param_names: Vec<String>,
    pub cells: Vec<GridCell>,
    pub best: Option<GridCell>,
    pub total_combinations: usize,
    pub evaluated: usize,
    pub skipped: usize,
    pub notes: Vec<String>,
    pub elapsed_ms: u64,
    pub bars_count: usize,
    pub start_ts: i64,
    pub end_ts: i64,
    pub min_trades: usize,
}

fn cmp_opt_desc(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => y.partial_cmp(&x).unwrap_or(Ordering::Equal),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Rencana optimasi: strategi bawaan (parameter JSON) atau formula
/// (`Optimize()`/`Param()` di dalam kode AFL-like).
enum StrategyPlan<'a> {
    Builtin {
        name: &'a str,
        base_params: &'a serde_json::Value,
    },
    Formula {
        code: &'a str,
        base_params: &'a BTreeMap<String, f64>,
        declared: Vec<ab_strategy::FormulaParam>,
    },
}

impl<'a> StrategyPlan<'a> {
    fn from_selection(strat: &'a StrategySelection) -> Result<Self, OptimizeError> {
        match strat {
            StrategySelection::Builtin { name, params } => Ok(Self::Builtin {
                name: name.as_str(),
                base_params: params,
            }),
            StrategySelection::Formula { code, params } => {
                let declared = ab_strategy::formula_params(code)
                    .map_err(|e| OptimizeError::InvalidConfig(e.to_string()))?;
                for k in params.keys() {
                    if !declared.iter().any(|d| &d.name == k) {
                        return Err(OptimizeError::InvalidRange(format!(
                            "parameter formula tidak dikenal: '{k}'"
                        )));
                    }
                }
                Ok(Self::Formula {
                    code: code.as_str(),
                    base_params: params,
                    declared,
                })
            }
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Builtin { name, .. } => (*name).to_string(),
            Self::Formula { .. } => "formula".to_string(),
        }
    }

    /// Rentang efektif: untuk formula, `ranges` kosong berarti pakai rentang
    /// dari deklarasi `Optimize(nama, default, min, max, step)`.
    fn resolve_ranges(&self, ranges: &[ParamRange]) -> Result<Vec<ParamRange>, OptimizeError> {
        match self {
            Self::Builtin { .. } => {
                if ranges.is_empty() {
                    return Err(OptimizeError::InvalidRange(
                        "minimal satu parameter harus di-grid".into(),
                    ));
                }
                Ok(ranges.to_vec())
            }
            Self::Formula { declared, .. } => {
                if ranges.is_empty() {
                    if declared.is_empty() {
                        return Err(OptimizeError::InvalidRange(
                            "formula tidak mendeklarasikan Optimize()/Param(); sertakan rentang grid manual".into(),
                        ));
                    }
                    return Ok(declared
                        .iter()
                        .map(|p| ParamRange {
                            name: p.name.clone(),
                            start: p.min,
                            end: p.max,
                            step: p.step,
                        })
                        .collect());
                }
                for r in ranges {
                    if !declared.iter().any(|d| d.name == r.name) {
                        let names: Vec<&str> = declared.iter().map(|d| d.name.as_str()).collect();
                        return Err(OptimizeError::InvalidRange(format!(
                            "parameter '{}' tidak dideklarasikan Optimize() di formula (tersedia: [{}])",
                            r.name,
                            names.join(", ")
                        )));
                    }
                }
                Ok(ranges.to_vec())
            }
        }
    }

    fn make_strategy(
        &self,
        combo: &BTreeMap<String, f64>,
    ) -> Result<StrategySelection, OptimizeError> {
        match self {
            Self::Builtin { name, base_params } => Ok(StrategySelection::Builtin {
                name: (*name).to_string(),
                params: params_json(base_params, combo),
            }),
            Self::Formula {
                code, base_params, ..
            } => {
                let mut merged = (*base_params).clone();
                for (k, v) in combo {
                    merged.insert(k.clone(), *v);
                }
                Ok(StrategySelection::Formula {
                    code: (*code).to_string(),
                    params: merged,
                })
            }
        }
    }
}

/// Grid search parameter strategi (bawaan atau formula AFL-like) pada deret bar.
#[allow(clippy::too_many_arguments)]
pub fn grid_search(
    symbol: &str,
    instrument: &Instrument,
    bars: &[Bar],
    benchmark: Option<&BarSeries>,
    data_source: Option<String>,
    adjusted: bool,
    base_strategy: &StrategySelection,
    config: &BacktestConfig,
    ranges: &[ParamRange],
    objective: Objective,
    min_trades: usize,
    max_combinations: usize,
) -> Result<GridResult, OptimizeError> {
    let started = Instant::now();
    let plan = StrategyPlan::from_selection(base_strategy)?;
    if bars.is_empty() {
        return Err(OptimizeError::NoData);
    }
    let effective_ranges = plan.resolve_ranges(ranges)?;
    let combos = expand_combos(&effective_ranges, max_combinations)?;
    let total_combinations = combos.len();
    let mut cells: Vec<GridCell> = Vec::with_capacity(total_combinations);
    let mut skipped = 0usize;
    let mut notes: Vec<String> = Vec::new();

    for combo in &combos {
        let strat = plan.make_strategy(combo)?;
        match run_backtest(
            symbol,
            instrument,
            bars,
            &strat,
            config,
            data_source.clone(),
            adjusted,
            benchmark,
        ) {
            Ok(res) => {
                let score = objective.score(&res.metrics);
                let eligible = res.metrics.trades >= min_trades && score.is_some();
                cells.push(GridCell {
                    params: combo.clone(),
                    score,
                    eligible,
                    metrics: SummaryMetrics::from(&res.metrics),
                });
            }
            Err(e) => {
                skipped += 1;
                if notes.len() < 5 {
                    let msg = format!("{}: {}", format_params(combo), e);
                    if !notes.contains(&msg) {
                        notes.push(msg);
                    }
                }
            }
        }
    }

    if cells.is_empty() {
        return Err(if notes.is_empty() {
            OptimizeError::NoValidCombination
        } else {
            OptimizeError::InvalidConfig(format!(
                "semua kombinasi gagal dievaluasi ({})",
                notes.join("; ")
            ))
        });
    }

    cells.sort_by(|a, b| {
        b.eligible
            .cmp(&a.eligible)
            .then_with(|| cmp_opt_desc(a.score, b.score))
            .then_with(|| {
                b.metrics
                    .total_return
                    .partial_cmp(&a.metrics.total_return)
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| format_params(&a.params).cmp(&format_params(&b.params)))
    });

    let best = cells.iter().find(|c| c.eligible).cloned();
    let evaluated = cells.len();
    Ok(GridResult {
        symbol: symbol.to_string(),
        strategy: plan.label(),
        objective,
        param_names: effective_ranges.iter().map(|r| r.name.clone()).collect(),
        cells,
        best,
        total_combinations,
        evaluated,
        skipped,
        notes,
        elapsed_ms: started.elapsed().as_millis() as u64,
        bars_count: bars.len(),
        start_ts: bars[0].ts,
        end_ts: bars[bars.len() - 1].ts,
        min_trades,
    })
}

pub fn format_params(p: &BTreeMap<String, f64>) -> String {
    p.iter()
        .map(|(k, v)| {
            if (v - v.round()).abs() < 1e-9 {
                format!("{k}={}", v.round() as i64)
            } else {
                format!("{k}={v:.4}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

// ---------------------------------------------------------------------------
// Walk-forward analysis
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WalkForwardConfig {
    #[serde(default = "default_is_bars")]
    pub in_sample_bars: usize,
    #[serde(default = "default_oos_bars")]
    pub out_sample_bars: usize,
    #[serde(default)]
    pub step_bars: Option<usize>,
    #[serde(default)]
    pub anchored: bool,
    #[serde(default)]
    pub objective: Objective,
    #[serde(default)]
    pub min_trades: usize,
    #[serde(default = "default_max_combinations")]
    pub max_combinations: usize,
}

fn default_is_bars() -> usize {
    750
}
fn default_oos_bars() -> usize {
    250
}
fn default_max_combinations() -> usize {
    2000
}

impl Default for WalkForwardConfig {
    fn default() -> Self {
        Self {
            in_sample_bars: default_is_bars(),
            out_sample_bars: default_oos_bars(),
            step_bars: None,
            anchored: false,
            objective: Objective::Sharpe,
            min_trades: 0,
            max_combinations: default_max_combinations(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WalkForwardWindow {
    pub index: usize,
    pub is_start_ts: i64,
    pub is_end_ts: i64,
    pub oos_start_ts: i64,
    pub oos_end_ts: i64,
    pub is_bars: usize,
    pub oos_bars: usize,
    pub best_params: BTreeMap<String, f64>,
    pub is_score: Option<f64>,
    pub is_metrics: SummaryMetrics,
    pub oos_metrics: SummaryMetrics,
    pub oos_efficiency: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WalkForwardResult {
    pub symbol: String,
    pub strategy: String,
    pub objective: Objective,
    pub param_names: Vec<String>,
    pub config: WalkForwardConfig,
    pub windows: Vec<WalkForwardWindow>,
    pub combined_metrics: Metrics,
    pub equity_curve: Vec<EquityPoint>,
    pub trades: Vec<Trade>,
    pub oos_efficiency: Option<f64>,
    pub elapsed_ms: u64,
    pub evaluated_combinations: usize,
    pub skipped_combinations: usize,
}

/// Walk-forward analysis: optimasi parameter di in-sample masing-masing window,
/// lalu uji parameter terbaik di out-of-sample berikutnya dan sambungkan kurva OOS.
#[allow(clippy::too_many_arguments)]
pub fn walk_forward(
    symbol: &str,
    instrument: &Instrument,
    bars: &[Bar],
    benchmark: Option<&BarSeries>,
    data_source: Option<String>,
    adjusted: bool,
    base_strategy: &StrategySelection,
    config: &BacktestConfig,
    ranges: &[ParamRange],
    wf: &WalkForwardConfig,
) -> Result<WalkForwardResult, OptimizeError> {
    let started = Instant::now();
    let plan = StrategyPlan::from_selection(base_strategy)?;
    if bars.is_empty() {
        return Err(OptimizeError::NoData);
    }
    let n = bars.len();
    let is_bars = wf.in_sample_bars;
    let oos_bars = wf.out_sample_bars;
    if is_bars < 10 {
        return Err(OptimizeError::InvalidConfig(
            "in_sample_bars minimal 10".into(),
        ));
    }
    if oos_bars < 5 {
        return Err(OptimizeError::InvalidConfig(
            "out_sample_bars minimal 5".into(),
        ));
    }
    if is_bars + oos_bars > n {
        return Err(OptimizeError::InvalidConfig(format!(
            "data {n} bar tidak cukup untuk window IS {is_bars} + OOS {oos_bars}"
        )));
    }
    let step = wf.step_bars.unwrap_or(oos_bars);
    if step == 0 {
        return Err(OptimizeError::InvalidConfig("step_bars harus > 0".into()));
    }
    if step < oos_bars {
        return Err(OptimizeError::InvalidConfig(
            "step_bars harus >= out_sample_bars agar jendela OOS tidak tumpang tindih".into(),
        ));
    }
    // Pastikan grid parameter sudah tervalidasi sebelum loop.
    let effective_ranges = plan.resolve_ranges(ranges)?;
    let _ = combo_count(&effective_ranges)?;

    let mut windows: Vec<WalkForwardWindow> = Vec::new();
    let mut combined_curve: Vec<EquityPoint> = Vec::new();
    let mut combined_trades: Vec<Trade> = Vec::new();
    let mut capital = config.initial_cash;
    let mut evaluated_combinations = 0usize;
    let mut skipped_combinations = 0usize;

    let mut cursor = 0usize;
    let mut index = 0usize;
    while cursor + is_bars + oos_bars <= n {
        if index >= 200 {
            break;
        }
        let is_start_idx = if wf.anchored { 0 } else { cursor };
        let is_end_idx = cursor + is_bars; // eksklusif
        let oos_start_idx = is_end_idx;
        let oos_end_idx = oos_start_idx + oos_bars;

        let is_bars_slice = &bars[is_start_idx..is_end_idx];
        let oos_bars_slice = &bars[oos_start_idx..oos_end_idx];

        let grid = grid_search(
            symbol,
            instrument,
            is_bars_slice,
            benchmark,
            data_source.clone(),
            adjusted,
            base_strategy,
            config,
            &effective_ranges,
            wf.objective,
            wf.min_trades,
            wf.max_combinations,
        )?;
        evaluated_combinations += grid.evaluated;
        skipped_combinations += grid.skipped;

        let Some(best) = grid.best.clone() else {
            // Tidak ada kombinasi memenuhi syarat min_trades di window ini; lewati.
            cursor += step;
            index += 1;
            continue;
        };

        let best_strategy = plan.make_strategy(&best.params)?;

        // OOS dijalankan dengan modal = kapital berjalan agar kurva bisa dirantai.
        let mut oos_cfg = config.clone();
        oos_cfg.initial_cash = capital;
        oos_cfg.start = None;
        oos_cfg.end = None;
        let oos_res = run_backtest(
            symbol,
            instrument,
            oos_bars_slice,
            &best_strategy,
            &oos_cfg,
            data_source.clone(),
            adjusted,
            benchmark,
        )?;

        // Sambungkan kurva OOS.
        for p in &oos_res.equity_curve {
            combined_curve.push(EquityPoint {
                benchmark: None,
                ..p.clone()
            });
        }
        for mut t in oos_res.trades.iter().cloned() {
            t.id = combined_trades.len() + 1;
            combined_trades.push(t);
        }
        if let Some(last) = oos_res.equity_curve.last() {
            capital = last.equity;
        }

        let is_metrics = best.metrics.clone();
        let oos_metrics = SummaryMetrics::from(&oos_res.metrics);
        let oos_efficiency = if is_metrics.total_return.abs() > 1e-9 {
            Some(oos_metrics.total_return / is_metrics.total_return)
        } else {
            None
        };

        windows.push(WalkForwardWindow {
            index,
            is_start_ts: is_bars_slice[0].ts,
            is_end_ts: is_bars_slice[is_bars_slice.len() - 1].ts,
            oos_start_ts: oos_bars_slice[0].ts,
            oos_end_ts: oos_bars_slice[oos_bars_slice.len() - 1].ts,
            is_bars: is_bars_slice.len(),
            oos_bars: oos_bars_slice.len(),
            best_params: best.params.clone(),
            is_score: best.score,
            is_metrics,
            oos_metrics,
            oos_efficiency,
        });

        cursor += step;
        index += 1;
    }

    if windows.is_empty() {
        return Err(OptimizeError::NoValidCombination);
    }

    // Hitung ulang drawdown global kurva gabungan.
    let mut peak = f64::NEG_INFINITY;
    for p in combined_curve.iter_mut() {
        if p.equity > peak {
            peak = p.equity;
        }
        p.drawdown = if peak > 0.0 {
            (p.equity / peak - 1.0).min(0.0)
        } else {
            0.0
        };
    }

    let total_commission: f64 = combined_trades.iter().map(|t| t.commission).sum();
    let total_slippage: f64 = combined_trades.iter().map(|t| t.slippage).sum();
    let combined_metrics = ab_engine::metrics::compute_metrics(
        &combined_curve,
        &combined_trades,
        config,
        None,
        total_commission,
        total_slippage,
    );

    let avg_is: f64 = windows
        .iter()
        .map(|w| w.is_metrics.total_return)
        .sum::<f64>()
        / windows.len() as f64;
    let avg_oos: f64 = windows
        .iter()
        .map(|w| w.oos_metrics.total_return)
        .sum::<f64>()
        / windows.len() as f64;
    let oos_efficiency = if avg_is.abs() > 1e-9 {
        Some(avg_oos / avg_is)
    } else {
        None
    };

    Ok(WalkForwardResult {
        symbol: symbol.to_string(),
        strategy: plan.label(),
        objective: wf.objective,
        param_names: effective_ranges.iter().map(|r| r.name.clone()).collect(),
        config: wf.clone(),
        windows,
        combined_metrics,
        equity_curve: combined_curve,
        trades: combined_trades,
        oos_efficiency,
        elapsed_ms: started.elapsed().as_millis() as u64,
        evaluated_combinations,
        skipped_combinations,
    })
}

// ---------------------------------------------------------------------------
// Monte Carlo
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MonteCarloMethod {
    /// Bootstrap return harian dari kurva ekuitas.
    DailyReturns,
    /// Bootstrap urutan trade (pnl_pct per trade).
    TradeBootstrap,
}

impl Default for MonteCarloMethod {
    fn default() -> Self {
        Self::DailyReturns
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonteCarloConfig {
    #[serde(default = "mc_default_runs")]
    pub runs: usize,
    #[serde(default = "mc_default_seed")]
    pub seed: u64,
    #[serde(default)]
    pub method: MonteCarloMethod,
    #[serde(default)]
    pub horizon_days: Option<usize>,
}

fn mc_default_runs() -> usize {
    1000
}
fn mc_default_seed() -> u64 {
    42
}

impl Default for MonteCarloConfig {
    fn default() -> Self {
        Self {
            runs: mc_default_runs(),
            seed: mc_default_seed(),
            method: MonteCarloMethod::DailyReturns,
            horizon_days: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Percentiles {
    pub p5: f64,
    pub p25: f64,
    pub p50: f64,
    pub p75: f64,
    pub p95: f64,
    pub mean: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistBin {
    pub lo: f64,
    pub hi: f64,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonteCarloResult {
    pub method: MonteCarloMethod,
    pub runs: usize,
    pub seed: u64,
    pub horizon: usize,
    pub initial_equity: f64,
    pub total_return: Percentiles,
    pub max_drawdown: Percentiles,
    pub final_equity: Percentiles,
    pub prob_profit: f64,
    pub prob_drawdown_gt_20: f64,
    pub prob_drawdown_gt_30: f64,
    pub observed_total_return: f64,
    pub observed_max_drawdown: f64,
    pub observed_trades: usize,
    pub total_return_hist: Vec<HistBin>,
    pub max_drawdown_hist: Vec<HistBin>,
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let s = if seed == 0 { 0x9E3779B97F4A7C15 } else { seed };
        Self(s)
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        if n <= 1 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let pos = p.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let w = pos - lo as f64;
        sorted[lo] * (1.0 - w) + sorted[hi] * w
    }
}

fn summarize(mut vals: Vec<f64>) -> Percentiles {
    let mean = if vals.is_empty() {
        0.0
    } else {
        vals.iter().sum::<f64>() / vals.len() as f64
    };
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    Percentiles {
        p5: percentile_sorted(&vals, 0.05),
        p25: percentile_sorted(&vals, 0.25),
        p50: percentile_sorted(&vals, 0.50),
        p75: percentile_sorted(&vals, 0.75),
        p95: percentile_sorted(&vals, 0.95),
        mean,
    }
}

fn histogram(vals: &[f64], bins: usize) -> Vec<HistBin> {
    if vals.is_empty() || bins == 0 {
        return Vec::new();
    }
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for v in vals {
        if v.is_finite() {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return Vec::new();
    }
    if (hi - lo).abs() < 1e-12 {
        let c = vals.len();
        return vec![HistBin {
            lo,
            hi: hi + 1e-9,
            count: c,
        }];
    }
    let width = (hi - lo) / bins as f64;
    let mut out: Vec<HistBin> = (0..bins)
        .map(|i| HistBin {
            lo: lo + i as f64 * width,
            hi: lo + (i + 1) as f64 * width,
            count: 0,
        })
        .collect();
    for v in vals {
        if !v.is_finite() {
            continue;
        }
        let mut idx = ((v - lo) / width).floor() as usize;
        if idx >= bins {
            idx = bins - 1;
        }
        out[idx].count += 1;
    }
    out
}

fn max_drawdown_of_path(equity: &[f64]) -> f64 {
    let mut peak = f64::NEG_INFINITY;
    let mut max_dd = 0.0f64;
    for &e in equity {
        if e > peak {
            peak = e;
        }
        if peak > 0.0 {
            let dd = 1.0 - e / peak;
            if dd > max_dd {
                max_dd = dd;
            }
        }
    }
    max_dd
}

/// Simulasi Monte Carlo dari hasil backtest.
pub fn monte_carlo(
    result: &BacktestResult,
    cfg: &MonteCarloConfig,
) -> Result<MonteCarloResult, OptimizeError> {
    if cfg.runs == 0 || cfg.runs > 20_000 {
        return Err(OptimizeError::InvalidConfig(
            "runs harus 1..20000".into(),
        ));
    }
    let initial = result.metrics.initial_equity.max(1.0);
    let method = cfg.method;
    let mut rng = Rng::new(cfg.seed);

    let mut returns_out: Vec<f64> = Vec::with_capacity(cfg.runs);
    let mut dd_out: Vec<f64> = Vec::with_capacity(cfg.runs);
    let mut final_out: Vec<f64> = Vec::with_capacity(cfg.runs);
    let horizon;

    match method {
        MonteCarloMethod::DailyReturns => {
            let curve = &result.equity_curve;
            if curve.len() < 2 {
                return Err(OptimizeError::NoTrades);
            }
            let mut daily: Vec<f64> = Vec::new();
            for i in 1..curve.len() {
                let p = curve[i - 1].equity;
                let e = curve[i].equity;
                if p > 0.0 && e.is_finite() {
                    let r = e / p - 1.0;
                    if r.is_finite() && r > -1.0 {
                        daily.push(r);
                    }
                }
            }
            if daily.is_empty() {
                return Err(OptimizeError::NoTrades);
            }
            horizon = cfg.horizon_days.unwrap_or(daily.len()).max(1);
            if horizon > 50_000 {
                return Err(OptimizeError::InvalidConfig(
                    "horizon_days maksimal 50000".into(),
                ));
            }
            for _ in 0..cfg.runs {
                let mut equity = initial;
                let mut peak = initial;
                let mut max_dd = 0.0f64;
                for _ in 0..horizon {
                    let r = daily[rng.below(daily.len())];
                    equity *= 1.0 + r;
                    if equity > peak {
                        peak = equity;
                    }
                    if peak > 0.0 {
                        let dd = 1.0 - equity / peak;
                        if dd > max_dd {
                            max_dd = dd;
                        }
                    }
                }
                returns_out.push(equity / initial - 1.0);
                dd_out.push(max_dd);
                final_out.push(equity);
            }
        }
        MonteCarloMethod::TradeBootstrap => {
            if result.trades.is_empty() {
                return Err(OptimizeError::NoTrades);
            }
            let pcts: Vec<f64> = result
                .trades
                .iter()
                .map(|t| t.pnl_pct)
                .filter(|x| x.is_finite() && *x > -1.0)
                .collect();
            if pcts.is_empty() {
                return Err(OptimizeError::NoTrades);
            }
            horizon = cfg.horizon_days.unwrap_or(pcts.len()).max(1);
            if horizon > 50_000 {
                return Err(OptimizeError::InvalidConfig(
                    "horizon_days maksimal 50000".into(),
                ));
            }
            for _ in 0..cfg.runs {
                let mut equity = initial;
                let mut path = vec![initial];
                for _ in 0..horizon {
                    let r = pcts[rng.below(pcts.len())];
                    equity *= 1.0 + r;
                    path.push(equity);
                }
                returns_out.push(equity / initial - 1.0);
                dd_out.push(max_drawdown_of_path(&path));
                final_out.push(equity);
            }
        }
    }

    let prob_profit = returns_out.iter().filter(|x| **x > 0.0).count() as f64 / cfg.runs as f64;
    let prob_dd20 = dd_out.iter().filter(|x| **x > 0.20).count() as f64 / cfg.runs as f64;
    let prob_dd30 = dd_out.iter().filter(|x| **x > 0.30).count() as f64 / cfg.runs as f64;

    let ret_hist = histogram(&returns_out, 24);
    let dd_hist = histogram(&dd_out, 24);

    Ok(MonteCarloResult {
        method,
        runs: cfg.runs,
        seed: cfg.seed,
        horizon,
        initial_equity: initial,
        total_return: summarize(returns_out),
        max_drawdown: summarize(dd_out),
        final_equity: summarize(final_out),
        prob_profit,
        prob_drawdown_gt_20: prob_dd20,
        prob_drawdown_gt_30: prob_dd30,
        observed_total_return: result.metrics.total_return,
        observed_max_drawdown: result.metrics.max_drawdown,
        observed_trades: result.trades.len(),
        total_return_hist: ret_hist,
        max_drawdown_hist: dd_hist,
    })
}

/// Format tanggal ringkas untuk catatan/laporan (dipakai test/CLI).
pub fn fmt_date(ts: i64) -> String {
    time::format_date(ts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_core::{CommissionModel, Instrument};

    fn synth_bars(n: usize) -> Vec<Bar> {
        let start = time::parse_date_ms("2015-01-05").unwrap();
        let mut bars = Vec::with_capacity(n);
        let mut price = 1000.0f64;
        for i in 0..n {
            // siklus naik-turun yang bervariasi agar SMA cross menghasilkan trade
            let wave = ((i as f64) / 18.0).sin() * 0.03 + ((i as f64) / 7.0).sin() * 0.012;
            price *= 1.0 + wave + 0.0004;
            let open = price * (1.0 - 0.002);
            let close = price;
            let high = open.max(close) * 1.01;
            let low = open.min(close) * 0.99;
            bars.push(Bar {
                ts: start + i as i64 * 86_400_000,
                open,
                high,
                low,
                close,
                volume: 1_000_000.0,
            });
        }
        bars
    }

    fn base_cfg() -> BacktestConfig {
        BacktestConfig {
            initial_cash: 100_000_000.0,
            commission: CommissionModel::Percent {
                buy_pct: 0.15,
                sell_pct: 0.25,
                min_fee: 0.0,
            },
            benchmark: None,
            ..Default::default()
        }
    }

    fn base_strategy() -> StrategySelection {
        StrategySelection::Builtin {
            name: "sma_cross".into(),
            params: serde_json::json!({"fast": 10, "slow": 30}),
        }
    }

    #[test]
    fn grid_search_sorts_by_objective_and_finds_best() {
        let bars = synth_bars(500);
        let inst = Instrument::idx("TEST");
        let ranges = vec![
            ParamRange { name: "fast".into(), start: 3.0, end: 12.0, step: 3.0 },
            ParamRange { name: "slow".into(), start: 15.0, end: 45.0, step: 15.0 },
        ];
        let res = grid_search(
            "TEST",
            &inst,
            &bars,
            None,
            None,
            false,
            &base_strategy(),
            &base_cfg(),
            &ranges,
            Objective::TotalReturn,
            1,
            100,
        )
        .unwrap();
        assert_eq!(res.total_combinations, 12);
        assert!(res.evaluated > 0);
        assert!(res.best.is_some());
        let best = res.best.unwrap();
        for c in &res.cells {
            if let (Some(bs), Some(cs)) = (best.score, c.score) {
                assert!(bs >= cs - 1e-12);
            }
        }
        // cells terurut menurun berdasarkan score (di antara yang eligible)
        let elig: Vec<&GridCell> = res.cells.iter().filter(|c| c.eligible).collect();
        for w in elig.windows(2) {
            assert!(w[0].score.unwrap_or(f64::NEG_INFINITY) >= w[1].score.unwrap_or(f64::NEG_INFINITY) - 1e-12);
        }
    }

    #[test]
    fn grid_search_skips_invalid_combinations() {
        let bars = synth_bars(200);
        let inst = Instrument::idx("TEST");
        // fast bisa >= slow sehingga sebagian kombinasi invalid (slow <= fast)
        let ranges = vec![
            ParamRange { name: "fast".into(), start: 10.0, end: 30.0, step: 10.0 },
            ParamRange { name: "slow".into(), start: 15.0, end: 35.0, step: 10.0 },
        ];
        let res = grid_search(
            "TEST",
            &inst,
            &bars,
            None,
            None,
            false,
            &base_strategy(),
            &base_cfg(),
            &ranges,
            Objective::Sharpe,
            0,
            100,
        )
        .unwrap();
        assert!(res.skipped > 0);
        assert_eq!(res.evaluated + res.skipped, res.total_combinations);
    }

    const OPT_FORMULA: &str = r#"fast = Optimize("fast", 5, 3, 9, 3);
slow = Optimize("slow", 15, 15, 30, 15);
Buy = Cross(MA(C, fast), MA(C, slow));
Sell = Cross(MA(C, slow), MA(C, fast));
PositionSize = -100;"#;

    fn formula(code: &str) -> StrategySelection {
        StrategySelection::Formula { code: code.into(), params: Default::default() }
    }

    #[test]
    fn grid_search_formula_uses_optimize_declarations() {
        let bars = synth_bars(500);
        let inst = Instrument::idx("TEST");
        let res = grid_search(
            "TEST", &inst, &bars, None, None, false, &formula(OPT_FORMULA), &base_cfg(), &[],
            Objective::TotalReturn, 0, 100,
        )
        .unwrap();
        assert_eq!(res.strategy, "formula");
        assert_eq!(res.param_names, vec!["fast".to_string(), "slow".to_string()]);
        // fast: 3,6,9 (3) x slow: 15,30 (2) = 6
        assert_eq!(res.total_combinations, 6);
        assert_eq!(res.evaluated + res.skipped, 6);
        assert!(res.best.is_some());

        // Sel grid harus sama dengan backtest manual dengan parameter yang sama.
        let cell = res
            .cells
            .iter()
            .find(|c| c.params.get("fast") == Some(&6.0) && c.params.get("slow") == Some(&15.0))
            .expect("sel fast=6,slow=15 harus ada");
        let mut params = BTreeMap::new();
        params.insert("fast".to_string(), 6.0);
        params.insert("slow".to_string(), 15.0);
        let manual = StrategySelection::Formula { code: OPT_FORMULA.into(), params };
        let bt = run_backtest("TEST", &inst, &bars, &manual, &base_cfg(), None, false, None).unwrap();
        assert_eq!(cell.metrics.trades, bt.metrics.trades);
        assert!((cell.metrics.total_return - bt.metrics.total_return).abs() < 1e-12);
    }

    #[test]
    fn grid_search_formula_explicit_ranges_and_errors() {
        let bars = synth_bars(300);
        let inst = Instrument::idx("TEST");
        // Override hanya `fast`; `slow` tetap default formula (15).
        let ranges = vec![ParamRange { name: "fast".into(), start: 3.0, end: 6.0, step: 3.0 }];
        let res = grid_search(
            "TEST", &inst, &bars, None, None, false, &formula(OPT_FORMULA), &base_cfg(), &ranges,
            Objective::Sharpe, 0, 100,
        )
        .unwrap();
        assert_eq!(res.total_combinations, 2);
        assert_eq!(res.param_names, vec!["fast".to_string()]);
        let cell = res.cells.iter().find(|c| c.params.get("fast") == Some(&3.0)).unwrap();
        assert!(cell.params.get("slow").is_none());

        // Nama parameter yang tidak dideklarasikan ditolak.
        let bad = vec![ParamRange { name: "foo".into(), start: 1.0, end: 2.0, step: 1.0 }];
        let err = grid_search(
            "TEST", &inst, &bars, None, None, false, &formula(OPT_FORMULA), &base_cfg(), &bad,
            Objective::Sharpe, 0, 100,
        )
        .unwrap_err();
        assert!(matches!(err, OptimizeError::InvalidRange(_)));

        // Formula tanpa Optimize() dan tanpa grid manual ditolak jelas.
        let plain = formula("Buy = C > 0; Sell = C < 0;");
        let err = grid_search(
            "TEST", &inst, &bars, None, None, false, &plain, &base_cfg(), &[],
            Objective::Sharpe, 0, 100,
        )
        .unwrap_err();
        assert!(matches!(err, OptimizeError::InvalidRange(_)));
    }

    #[test]
    fn grid_search_too_many_combos() {
        let bars = synth_bars(50);
        let inst = Instrument::idx("TEST");
        let big = vec![
            ParamRange { name: "fast".into(), start: 1.0, end: 100.0, step: 1.0 },
            ParamRange { name: "slow".into(), start: 1.0, end: 100.0, step: 1.0 },
        ];
        let err = grid_search(
            "TEST", &inst, &bars, None, None, false, &base_strategy(), &base_cfg(), &big,
            Objective::Sharpe, 0, 100,
        )
        .unwrap_err();
        assert!(matches!(err, OptimizeError::TooManyCombinations(10000, 100)));
    }

    #[test]
    fn walk_forward_supports_formula_optimize() {
        let bars = synth_bars(600);
        let inst = Instrument::idx("TEST");
        let wf = WalkForwardConfig {
            in_sample_bars: 300,
            out_sample_bars: 100,
            step_bars: None,
            anchored: false,
            objective: Objective::TotalReturn,
            min_trades: 0,
            max_combinations: 100,
        };
        let res = walk_forward(
            "TEST", &inst, &bars, None, None, false, &formula(OPT_FORMULA), &base_cfg(), &[], &wf,
        )
        .unwrap();
        assert_eq!(res.strategy, "formula");
        assert_eq!(res.windows.len(), 3);
        for w in &res.windows {
            assert_eq!(w.best_params.len(), 2);
        }
        assert!(res.combined_metrics.total_return.is_finite());
    }

    #[test]
    fn walk_forward_produces_windows_and_stitched_curve() {
        let bars = synth_bars(700);
        let inst = Instrument::idx("TEST");
        let ranges = vec![
            ParamRange { name: "fast".into(), start: 3.0, end: 9.0, step: 3.0 },
            ParamRange { name: "slow".into(), start: 15.0, end: 30.0, step: 15.0 },
        ];
        let wf = WalkForwardConfig {
            in_sample_bars: 300,
            out_sample_bars: 100,
            step_bars: None,
            anchored: false,
            objective: Objective::Cagr,
            min_trades: 0,
            max_combinations: 100,
        };
        let res = walk_forward(
            "TEST", &inst, &bars, None, None, false, &base_strategy(), &base_cfg(), &ranges, &wf,
        )
        .unwrap();
        // (700-300)/100 = 4 window
        assert_eq!(res.windows.len(), 4);
        for w in &res.windows {
            assert_eq!(w.is_bars, 300);
            assert_eq!(w.oos_bars, 100);
            assert!(!w.best_params.is_empty());
        }
        assert_eq!(res.equity_curve.len(), 400);
        assert!(res.combined_metrics.total_return.is_finite());
        // timestamp OOS tersambung berurutan
        for w in res.equity_curve.windows(2) {
            assert!(w[1].ts > w[0].ts);
        }
    }

    #[test]
    fn walk_forward_anchored_grows_is_window() {
        let bars = synth_bars(600);
        let inst = Instrument::idx("TEST");
        let ranges = vec![ParamRange { name: "fast".into(), start: 5.0, end: 10.0, step: 5.0 }];
        let wf = WalkForwardConfig {
            in_sample_bars: 200,
            out_sample_bars: 100,
            step_bars: Some(100),
            anchored: true,
            objective: Objective::TotalReturn,
            min_trades: 0,
            max_combinations: 100,
        };
        let res = walk_forward(
            "TEST", &inst, &bars, None, None, false, &base_strategy(), &base_cfg(), &ranges, &wf,
        )
        .unwrap();
        assert_eq!(res.windows.len(), 4);
        assert_eq!(res.windows[0].is_bars, 200);
        assert_eq!(res.windows[1].is_bars, 300);
        assert_eq!(res.windows[3].is_bars, 500);
        // OOS window terakhir adalah 100 bar terakhir data
        assert_eq!(res.windows[3].oos_bars, 100);
    }

    #[test]
    fn monte_carlo_is_deterministic_and_bounded() {
        let bars = synth_bars(500);
        let inst = Instrument::idx("TEST");
        let res = run_backtest(
            "TEST",
            &inst,
            &bars,
            &base_strategy(),
            &base_cfg(),
            None,
            false,
            None,
        )
        .unwrap();
        let cfg = MonteCarloConfig { runs: 300, seed: 7, horizon_days: None, method: MonteCarloMethod::DailyReturns };
        let a = monte_carlo(&res, &cfg).unwrap();
        let b = monte_carlo(&res, &cfg).unwrap();
        assert_eq!(a.total_return.p50, b.total_return.p50);
        assert_eq!(a.max_drawdown.p95, b.max_drawdown.p95);
        assert!(a.total_return.p5 <= a.total_return.p50);
        assert!(a.total_return.p50 <= a.total_return.p95);
        assert!(a.max_drawdown.p50 >= 0.0 && a.max_drawdown.p50 <= 1.0);
        assert!((0.0..=1.0).contains(&a.prob_profit));
        assert_eq!(a.total_return_hist.iter().map(|h| h.count).sum::<usize>(), 300);
    }

    #[test]
    fn monte_carlo_trade_bootstrap_requires_trades() {
        let bars = synth_bars(50);
        let inst = Instrument::idx("TEST");
        // formula tanpa sinyal -> tidak ada trade
        let strat = StrategySelection::Formula { code: "Buy = 0; Sell = 0;".into(), params: Default::default() };
        let res = run_backtest("TEST", &inst, &bars, &strat, &base_cfg(), None, false, None).unwrap();
        let cfg = MonteCarloConfig { method: MonteCarloMethod::TradeBootstrap, ..Default::default() };
        let err = monte_carlo(&res, &cfg).unwrap_err();
        assert!(matches!(err, OptimizeError::NoTrades));
    }
}
