//! Optimasi parameter & uji robustness: grid search, walk-forward analysis,
//! dan simulasi Monte Carlo. Semua fungsi deterministik (seed eksplisit).

use ab_core::{time, BacktestConfig, Bar, BarSeries, Instrument, StrategySelection};
use ab_engine::metrics::Metrics;
use ab_engine::portfolio::run_backtest_portfolio;
use ab_engine::{run_backtest, run_backtest_with_series, BacktestResult, EquityPoint, Trade};
use ab_strategy::generate_symbol_signals;
use ab_strategy::eval_formula_directives;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

mod engines;
mod plugin;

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
    #[error("plugin optimizer: {0}")]
    Plugin(String),
}

/// Objektif optimasi. Semua diarahkan ke nilai lebih besar = lebih baik.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Objective {
    TotalReturn,
    Cagr,
    Sharpe,
    Sortino,
    Calmar,
    ProfitFactor,
    Expectancy,
    FinalEquity,
    /// Objektif metrik kustom: `objective: "custom:<nama>"` dari AddCustomMetric.
    Custom(String),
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
            other if other.starts_with("custom:") => {
                let name = s.trim()["custom:".len()..].trim().to_string();
                let _ = other;
                if name.is_empty() { None } else { Some(Self::Custom(name)) }
            }
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::TotalReturn => "Total Return".into(),
            Self::Cagr => "CAGR".into(),
            Self::Sharpe => "Sharpe".into(),
            Self::Sortino => "Sortino".into(),
            Self::Calmar => "Calmar".into(),
            Self::ProfitFactor => "Profit Factor".into(),
            Self::Expectancy => "Expectancy".into(),
            Self::FinalEquity => "Ekuitas Akhir".into(),
            Self::Custom(name) => format!("Custom: {name}"),
        }
    }

    /// Skor dengan memperhitungkan custom metrics hasil AddCustomMetric.
    pub fn score_result(&self, m: &Metrics, custom: &BTreeMap<String, f64>) -> Option<f64> {
        match self {
            Self::Custom(name) => custom.get(name).copied().filter(|v| v.is_finite()),
            _ => self.score(m),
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
            Self::Custom(_) => None,
        }?;
        if v.is_finite() {
            Some(v)
        } else {
            None
        }
    }
}

impl Serialize for Objective {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let s = match self {
            Self::TotalReturn => "total_return".to_string(),
            Self::Cagr => "cagr".to_string(),
            Self::Sharpe => "sharpe".to_string(),
            Self::Sortino => "sortino".to_string(),
            Self::Calmar => "calmar".to_string(),
            Self::ProfitFactor => "profit_factor".to_string(),
            Self::Expectancy => "expectancy".to_string(),
            Self::FinalEquity => "final_equity".to_string(),
            Self::Custom(name) => format!("custom:{name}"),
        };
        serializer.serialize_str(&s)
    }
}

impl<'de> Deserialize<'de> for Objective {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("objective tidak dikenal: {s}")))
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

fn expand_all_combos(ranges: &[ParamRange]) -> Result<Vec<BTreeMap<String, f64>>, OptimizeError> {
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

fn expand_combos(
    ranges: &[ParamRange],
    max_combinations: usize,
) -> Result<Vec<BTreeMap<String, f64>>, OptimizeError> {
    let total = combo_count(ranges)?;
    if total > max_combinations {
        return Err(OptimizeError::TooManyCombinations(total, max_combinations));
    }
    expand_all_combos(ranges)
}

/// Subset deterministik untuk optimizer "smart": pilih `limit` kombinasi
/// secara acak ber-seed dari seluruh ruang kombinasi.
fn smart_subset(
    mut combos: Vec<BTreeMap<String, f64>>,
    limit: usize,
    seed: u64,
) -> Vec<BTreeMap<String, f64>> {
    if combos.len() <= limit {
        return combos;
    }
    let mut rng = Rng::new(seed);
    for i in (1..combos.len()).rev() {
        let j = rng.below(i + 1);
        combos.swap(i, j);
    }
    combos.truncate(limit);
    combos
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_metrics: BTreeMap<String, f64>,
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
            custom_metrics: BTreeMap::new(),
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
    /// Nama engine optimizer efektif: "grid", "smart", "spso", "trib", "cmae", atau nama plugin/jsonl.
    #[serde(default = "default_engine_name")]
    pub engine: String,
    /// Jumlah restart engine (`Runs`) bila memakai engine eksternal/bawaan.
    #[serde(default)]
    pub runs: usize,
    /// Batas evaluasi per run (`MaxEval`) bila memakai engine eksternal/bawaan.
    #[serde(default)]
    pub max_eval: usize,
    /// Opsi optimizer efektif yang dikirim formula (`OptimizerSetOption`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub engine_options: BTreeMap<String, f64>,
}

fn default_engine_name() -> String {
    "grid".to_string()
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
    grid_search_opts(
        symbol, instrument, bars, benchmark, data_source, adjusted, base_strategy, config,
        ranges, objective, min_trades, max_combinations, false, 42,
    )
}

/// Seperti `grid_search`, dengan opsi optimizer "smart" deterministik
/// (`smart=true` mengevaluasi subset ber-seed sebanyak `max_combinations`).
#[allow(clippy::too_many_arguments)]
pub fn grid_search_opts(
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
    smart: bool,
    seed: u64,
) -> Result<GridResult, OptimizeError> {
    grid_search_opts_series(
        symbol, instrument, bars, benchmark, data_source, adjusted, base_strategy, config,
        ranges, objective, min_trades, max_combinations, smart, seed, &[],
    )
}

/// Seperti `grid_search_opts`, dengan deret simbol lain untuk formula multi-simbol (`Foreign`).
#[allow(clippy::too_many_arguments)]
pub fn grid_search_opts_series(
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
    smart: bool,
    seed: u64,
    extra_series: &[BarSeries],
) -> Result<GridResult, OptimizeError> {
    let started = Instant::now();
    let plan = StrategyPlan::from_selection(base_strategy)?;
    if bars.is_empty() {
        return Err(OptimizeError::NoData);
    }
    let effective_ranges = plan.resolve_ranges(ranges)?;
    let directives = match base_strategy {
        StrategySelection::Formula { code, params } => {
            eval_formula_directives(code, bars, params)
                .map_err(|e| OptimizeError::InvalidConfig(e.to_string()))?
        }
        StrategySelection::Builtin { .. } => ab_strategy::TradeDirectives::default(),
    };
    let requested_engine = directives.optimizer_engine.clone();
    let engine_name = match &requested_engine {
        None => if smart { "smart".to_string() } else { "grid".to_string() },
        Some(n) => {
            // Validasi opsi: hanya Runs, MaxEval, TimeoutMs (untuk jsonl) yang dikenali host;
            // plugin boleh menerima opsi lain dan memvalidasinya sendiri.
            let builtin_or_jsonl = matches!(n.to_ascii_lowercase().as_str(), "spso" | "trib" | "cmae" | "jsonl")
                || n.starts_with("jsonl:");
            if builtin_or_jsonl {
                for k in directives.optimizer_options.keys() {
                    if !matches!(k.to_ascii_lowercase().as_str(), "runs" | "maxeval" | "timeoutms") {
                        return Err(OptimizeError::InvalidConfig(format!(
                            "opsi OptimizerSetOption tidak dikenal untuk engine '{n}': \"{k}\" (didukung: Runs, MaxEval)"
                        )));
                    }
                }
            }
            n.to_ascii_lowercase()
        }
    };
    let opt_num = |names: &[&str], default: f64| -> f64 {
        directives
            .optimizer_options
            .iter()
            .find(|(k, _)| names.iter().any(|n| k.eq_ignore_ascii_case(n)))
            .map(|(_, v)| *v)
            .unwrap_or(default)
    };
    let default_runs = match engine_name.as_str() {
        "trib" => 5.0,
        "cmae" => 5.0,
        _ => 1.0,
    };
    let default_max_eval = match engine_name.as_str() {
        "trib" => 1000.0,
        "cmae" => 0.0,
        "spso" => 1000.0,
        _ => (max_combinations as f64).max(1.0),
    };
    let mut runs = opt_num(&["Runs"], default_runs).round() as usize;
    let max_eval_opt = opt_num(&["MaxEval"], default_max_eval).round();
    let mut max_eval = if max_eval_opt <= 0.0 {
        // cmae 0 = otomatis: 100 * dimensi * runs (tetap dibatasi max_combinations)
        let auto = 100usize
            .saturating_mul(effective_ranges.len())
            .saturating_mul(runs.max(1));
        auto.min(max_combinations.max(1))
    } else {
        (max_eval_opt as usize).min(max_combinations.saturating_mul(1000).max(1))
    };
    if runs == 0 { runs = default_runs.round() as usize; }
    if matches!(engine_name.as_str(), "trib" | "cmae") {
        runs = runs.clamp(1, 10);
    }
    if max_eval == 0 { max_eval = 1; }

    let mut cells: Vec<GridCell> = Vec::new();
    let mut skipped = 0usize;
    let mut notes: Vec<String> = Vec::new();
    let total_combinations: usize;

    if let Some(engine) = &requested_engine {
        // Engine eksternal/bawaan: evaluasi lewat callback, kumpulkan sel trial.
        let mut seen = BTreeSet::<String>::new();
        let mut evaluate = |combo: &BTreeMap<String, f64>,
                        cells: &mut Vec<GridCell>,
                        skipped: &mut usize,
                        notes: &mut Vec<String>|
         -> Option<f64> {
            let key = format_params(combo);
            let strat = match plan.make_strategy(combo) {
                Ok(s) => s,
                Err(e) => {
                    *skipped += 1;
                    if notes.len() < 5 {
                        notes.push(format!("{key}: {e}"));
                    }
                    return None;
                }
            };
            match run_backtest_with_series(
                symbol, instrument, bars, &strat, config,
                data_source.clone(), adjusted, benchmark, extra_series,
            ) {
                Ok(res) => {
                    let score = objective.score_result(&res.metrics, &res.custom_metrics);
                    let eligible = res.metrics.trades >= min_trades && score.is_some();
                    let out_score = if eligible { score } else { None };
                    if seen.insert(key) {
                        let mut sm = SummaryMetrics::from(&res.metrics);
                        sm.custom_metrics = res.custom_metrics.clone();
                        cells.push(GridCell {
                            params: combo.clone(),
                            score,
                            eligible,
                            metrics: sm,
                        });
                    }
                    out_score
                }
                Err(e) => {
                    *skipped += 1;
                    if notes.len() < 5 {
                        let msg = format!("{key}: {e}");
                        if !notes.contains(&msg) {
                            notes.push(msg);
                        }
                    }
                    None
                }
            }
        };
        if let Some(cmd) = plugin::jsonl_command(engine) {
            let names: Vec<String> = effective_ranges.iter().map(|r| r.name.clone()).collect();
            let mins: Vec<f64> = effective_ranges.iter().map(|r| r.start).collect();
            let maxs: Vec<f64> = effective_ranges.iter().map(|r| r.end).collect();
            let steps: Vec<f64> = effective_ranges.iter().map(|r| r.step).collect();
            let opts: Vec<(String, f64)> = directives.optimizer_options.iter().map(|(k, v)| (k.clone(), *v)).collect();
            let mut eval_raw = |raw: &[f64]| -> f64 {
                let snapped = engines::snap_vec(raw, &mins, &maxs, &steps);
                let mut combo = BTreeMap::new();
                for (i, r) in effective_ranges.iter().enumerate() {
                    combo.insert(r.name.clone(), snapped[i]);
                }
                evaluate(&combo, &mut cells, &mut skipped, &mut notes).unwrap_or(f64::NEG_INFINITY)
            };
            plugin::run_jsonl_process(
                &cmd, &opts, &names, &mins, &maxs, &steps, runs, max_eval, seed, &mut eval_raw,
            )?;
        } else if matches!(engine.as_str(), "spso" | "trib" | "cmae") {
            let mins: Vec<f64> = effective_ranges.iter().map(|r| r.start).collect();
            let maxs: Vec<f64> = effective_ranges.iter().map(|r| r.end).collect();
            let steps: Vec<f64> = effective_ranges.iter().map(|r| r.step).collect();
            let mut eval_raw = |raw: &[f64]| -> f64 {
                let snapped = engines::snap_vec(raw, &mins, &maxs, &steps);
                let mut combo = BTreeMap::new();
                for (i, r) in effective_ranges.iter().enumerate() {
                    combo.insert(r.name.clone(), snapped[i]);
                }
                evaluate(&combo, &mut cells, &mut skipped, &mut notes).unwrap_or(f64::NEG_INFINITY)
            };
            engines::run_builtin(engine, &mins, &maxs, &steps, runs, max_eval, seed, &mut eval_raw)?;
        } else {
            let path = plugin::find_plugin(engine)?;
            let mins: Vec<f64> = effective_ranges.iter().map(|r| r.start).collect();
            let maxs: Vec<f64> = effective_ranges.iter().map(|r| r.end).collect();
            let steps: Vec<f64> = effective_ranges.iter().map(|r| r.step).collect();
            let opts: Vec<(String, f64)> = directives.optimizer_options.iter().map(|(k, v)| (k.clone(), *v)).collect();
            let mut eval_raw = |raw: &[f64]| -> f64 {
                let snapped = engines::snap_vec(raw, &mins, &maxs, &steps);
                let mut combo = BTreeMap::new();
                for (i, r) in effective_ranges.iter().enumerate() {
                    combo.insert(r.name.clone(), snapped[i]);
                }
                evaluate(&combo, &mut cells, &mut skipped, &mut notes).unwrap_or(f64::NEG_INFINITY)
            };
            plugin::run_plugin_file(
                &path, &opts, &mins, &maxs, &steps, runs, max_eval, seed, &mut eval_raw,
            )?;
        }
        total_combinations = cells.len() + skipped;
    } else {
        let combos = if smart {
            let all = expand_all_combos(&effective_ranges)?;
            let total = all.len();
            if total > 50_000 {
                return Err(OptimizeError::TooManyCombinations(total, 50_000));
            }
            smart_subset(all, max_combinations, seed)
        } else {
            expand_combos(&effective_ranges, max_combinations)?
        };
        total_combinations = combos.len();
        cells.reserve(total_combinations);
        for combo in &combos {
            let strat = plan.make_strategy(combo)?;
            match run_backtest_with_series(
                symbol,
                instrument,
                bars,
                &strat,
                config,
                data_source.clone(),
                adjusted,
                benchmark,
                extra_series,
            ) {
                Ok(res) => {
                    let score = objective.score_result(&res.metrics, &res.custom_metrics);
                    let eligible = res.metrics.trades >= min_trades && score.is_some();
                    let mut sm = SummaryMetrics::from(&res.metrics);
                    sm.custom_metrics = res.custom_metrics.clone();
                    cells.push(GridCell {
                        params: combo.clone(),
                        score,
                        eligible,
                        metrics: sm,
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
        engine: engine_name,
        runs,
        max_eval,
        engine_options: directives.optimizer_options.clone(),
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

/// Ekspor hasil grid ke CSV (header + satu baris per sel).
pub fn grid_to_csv(res: &GridResult) -> String {
    let mut custom_names: BTreeSet<String> = BTreeSet::new();
    for c in &res.cells {
        for k in c.metrics.custom_metrics.keys() {
            custom_names.insert(k.clone());
        }
    }
    let custom_cols = if custom_names.is_empty() {
        String::new()
    } else {
        format!(
            ",{}",
            custom_names.iter().map(|n| format!("custom_{}", n.replace(',', "_"))).collect::<Vec<_>>().join(",")
        )
    };
    let mut out = format!(
        "rank,params,score,eligible,total_return,cagr,max_drawdown,sharpe,sortino,calmar,trades,win_rate,profit_factor,expectancy,final_equity,volatility,exposure{}\n",
        custom_cols
    );
    for (i, c) in res.cells.iter().enumerate() {
        let m = &c.metrics;
        let params = format_params(&c.params).replace(',', ";");
        let opt = |v: Option<f64>| v.map(|x| format!("{x:.8}")).unwrap_or_default();
        let custom_vals: String = if custom_names.is_empty() {
            String::new()
        } else {
            format!(
                ",{}",
                custom_names
                    .iter()
                    .map(|n| m.custom_metrics.get(n).map(|v| format!("{v:.8}")).unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join(",")
            )
        };
        out.push_str(&format!(
            "{},{},{},{},{:.8},{:.8},{:.8},{},{},{},{},{:.8},{},{:.8},{:.4},{:.8},{:.8}{}\n",
            i + 1,
            params,
            opt(c.score),
            c.eligible,
            m.total_return,
            m.cagr,
            m.max_drawdown,
            opt(m.sharpe),
            opt(m.sortino),
            opt(m.calmar),
            m.trades,
            m.win_rate,
            opt(m.profit_factor),
            m.expectancy,
            m.final_equity,
            m.volatility,
            m.exposure,
            custom_vals,
        ));
    }
    out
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
            wf.objective.clone(),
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
        objective: wf.objective.clone(),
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

/// Walk-forward multi-simbol: tiap window mengoptimasi parameter dengan
/// backtest portofolio pada data IS, lalu menjalankan OOS portofolio dan
/// merantai kurva ekuitasnya.
#[allow(clippy::too_many_arguments)]
pub fn walk_forward_portfolio(
    symbol_label: &str,
    symbols: &[String],
    series: &[BarSeries],
    instrument: &Instrument,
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
    let calendar = series
        .iter()
        .find(|s| !s.bars.is_empty())
        .map(|s| s.bars.clone())
        .ok_or(OptimizeError::NoData)?;
    let n = calendar.len();
    let is_bars = wf.in_sample_bars;
    let oos_bars = wf.out_sample_bars;
    if is_bars < 10 || oos_bars < 5 {
        return Err(OptimizeError::InvalidConfig(
            "in_sample_bars minimal 10 dan out_sample_bars minimal 5".into(),
        ));
    }
    if is_bars + oos_bars > n {
        return Err(OptimizeError::InvalidConfig(format!(
            "data {n} bar tidak cukup untuk window IS {is_bars} + OOS {oos_bars}"
        )));
    }
    let step = wf.step_bars.unwrap_or(oos_bars);
    if step < oos_bars || step == 0 {
        return Err(OptimizeError::InvalidConfig(
            "step_bars harus >= out_sample_bars dan > 0".into(),
        ));
    }
    let effective_ranges = plan.resolve_ranges(ranges)?;
    let combos = expand_combos(&effective_ranges, wf.max_combinations)?;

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
        let is_end_idx = cursor + is_bars;
        let oos_start_idx = is_end_idx;
        let oos_end_idx = oos_start_idx + oos_bars;
        let is_start_ts = calendar[is_start_idx].ts;
        let is_end_ts = calendar[is_end_idx - 1].ts;
        let oos_start_ts = calendar[oos_start_idx].ts;
        let oos_end_ts = calendar[oos_end_idx - 1].ts;

        let is_series: Vec<BarSeries> = series
            .iter()
            .map(|s| s.filter_range(Some(is_start_ts), Some(is_end_ts)))
            .collect();
        let oos_series: Vec<BarSeries> = series
            .iter()
            .map(|s| s.filter_range(Some(oos_start_ts), Some(oos_end_ts)))
            .collect();

        let mut best: Option<(BTreeMap<String, f64>, Option<f64>, SummaryMetrics)> = None;
        for combo in &combos {
            let strat = match plan.make_strategy(combo) {
                Ok(s) => s,
                Err(_) => {
                    skipped_combinations += 1;
                    continue;
                }
            };
            let cands = match generate_symbol_signals(symbols, &strat, &is_series) {
                Ok(c) => c,
                Err(_) => {
                    skipped_combinations += 1;
                    continue;
                }
            };
            let mut is_cfg = config.clone();
            is_cfg.initial_cash = config.initial_cash;
            let res = match run_backtest_portfolio(
                cands,
                &is_series,
                instrument,
                &strat,
                &is_cfg,
                data_source.clone(),
                adjusted,
                benchmark,
            ) {
                Ok(r) => r,
                Err(_) => {
                    skipped_combinations += 1;
                    continue;
                }
            };
            evaluated_combinations += 1;
            let score = wf.objective.score(&res.metrics);
            let eligible = res.metrics.trades >= wf.min_trades && score.is_some();
            let sm = SummaryMetrics::from(&res.metrics);
            let better = match &best {
                None => eligible,
                Some((_, bs, _)) => {
                    eligible
                        && (bs.is_none()
                            || score.unwrap_or(f64::NEG_INFINITY)
                                > bs.unwrap_or(f64::NEG_INFINITY))
                }
            };
            if better {
                best = Some((combo.clone(), score, sm));
            }
        }

        let Some((best_params, is_score, is_metrics)) = best else {
            cursor += step;
            index += 1;
            continue;
        };
        let best_strategy = plan.make_strategy(&best_params)?;
        let mut oos_cfg = config.clone();
        oos_cfg.initial_cash = capital;
        oos_cfg.start = None;
        oos_cfg.end = None;
        let cands = generate_symbol_signals(symbols, &best_strategy, &oos_series)
            .map_err(|e| OptimizeError::InvalidConfig(e.to_string()))?;
        let oos_res = run_backtest_portfolio(
            cands,
            &oos_series,
            instrument,
            &best_strategy,
            &oos_cfg,
            data_source.clone(),
            adjusted,
            benchmark,
        )?;
        for p in &oos_res.equity_curve {
            combined_curve.push(EquityPoint { benchmark: None, ..p.clone() });
        }
        for mut t in oos_res.trades.iter().cloned() {
            t.id = combined_trades.len() + 1;
            combined_trades.push(t);
        }
        if let Some(last) = oos_res.equity_curve.last() {
            capital = last.equity;
        }
        let oos_metrics = SummaryMetrics::from(&oos_res.metrics);
        let oos_efficiency = if is_metrics.total_return.abs() > 1e-9 {
            Some(oos_metrics.total_return / is_metrics.total_return)
        } else {
            None
        };
        windows.push(WalkForwardWindow {
            index,
            is_start_ts,
            is_end_ts,
            oos_start_ts,
            oos_end_ts,
            is_bars: is_end_idx - is_start_idx,
            oos_bars: oos_end_idx - oos_start_idx,
            best_params,
            is_score,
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
    let mut peak = f64::NEG_INFINITY;
    for p in combined_curve.iter_mut() {
        if p.equity > peak {
            peak = p.equity;
        }
        p.drawdown = if peak > 0.0 { (p.equity / peak - 1.0).min(0.0) } else { 0.0 };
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
    let avg_is: f64 = windows.iter().map(|w| w.is_metrics.total_return).sum::<f64>() / windows.len() as f64;
    let avg_oos: f64 = windows.iter().map(|w| w.oos_metrics.total_return).sum::<f64>() / windows.len() as f64;
    let oos_efficiency = if avg_is.abs() > 1e-9 { Some(avg_oos / avg_is) } else { None };

    Ok(WalkForwardResult {
        symbol: symbol_label.to_string(),
        strategy: plan.label(),
        objective: wf.objective.clone(),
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
    /// Acak ukuran posisi per trade (shares/value/pct equity).
    PositionSize,
    /// Resample perubahan ekuitas (delta absolut), bukan return harian.
    EquityChanges,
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
    /// Ukuran posisi untuk metode PositionSize.
    #[serde(default)]
    pub pos_size_shares: Option<f64>,
    #[serde(default)]
    pub pos_size_value: Option<f64>,
    #[serde(default)]
    pub pos_size_pct_equity: Option<f64>,
    /// Izinkan ekuitas negatif (drawdown > 100%).
    #[serde(default)]
    pub negative_drawdown: bool,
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
            pos_size_shares: None,
            pos_size_value: None,
            pos_size_pct_equity: None,
            negative_drawdown: false,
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
    #[serde(default)]
    pub mc_car: Percentiles,
    #[serde(default)]
    pub mc_drawdown_pct: Percentiles,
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
        MonteCarloMethod::PositionSize => {
            if result.trades.is_empty() {
                return Err(OptimizeError::NoTrades);
            }
            horizon = cfg.horizon_days.unwrap_or(result.trades.len()).max(1);
            if horizon > 50_000 {
                return Err(OptimizeError::InvalidConfig(
                    "horizon_days maksimal 50000".into(),
                ));
            }
            for _ in 0..cfg.runs {
                let mut equity = initial;
                let mut path = vec![initial];
                for i in 0..horizon {
                    let tr = &result.trades[i % result.trades.len()];
                    let qty = if let Some(s) = cfg.pos_size_shares {
                        s.max(0.0)
                    } else if let Some(v) = cfg.pos_size_value {
                        if tr.entry_price > 0.0 { (v / tr.entry_price).max(0.0) } else { 0.0 }
                    } else if let Some(p) = cfg.pos_size_pct_equity {
                        if tr.entry_price > 0.0 { (equity * p / 100.0 / tr.entry_price).max(0.0) } else { 0.0 }
                    } else {
                        tr.qty
                    };
                    let sign = if tr.side == "short" { -1.0 } else { 1.0 };
                    let pnl = (tr.exit_price - tr.entry_price) * sign * qty - tr.commission;
                    equity += pnl;
                    if !cfg.negative_drawdown && equity < 0.0 {
                        equity = 0.0;
                    }
                    path.push(equity);
                }
                returns_out.push(equity / initial - 1.0);
                dd_out.push(max_drawdown_of_path(&path));
                final_out.push(equity);
            }
        }
        MonteCarloMethod::EquityChanges => {
            let curve = &result.equity_curve;
            if curve.len() < 2 {
                return Err(OptimizeError::NoTrades);
            }
            let mut deltas: Vec<f64> = Vec::new();
            for i in 1..curve.len() {
                let d = curve[i].equity - curve[i - 1].equity;
                if d.is_finite() {
                    deltas.push(d);
                }
            }
            if deltas.is_empty() {
                return Err(OptimizeError::NoTrades);
            }
            horizon = cfg.horizon_days.unwrap_or(deltas.len()).max(1);
            if horizon > 50_000 {
                return Err(OptimizeError::InvalidConfig(
                    "horizon_days maksimal 50000".into(),
                ));
            }
            for _ in 0..cfg.runs {
                let mut equity = initial;
                let mut path = vec![initial];
                for _ in 0..horizon {
                    let d = deltas[rng.below(deltas.len())];
                    equity += d;
                    if !cfg.negative_drawdown && equity < 0.0 {
                        equity = 0.0;
                    }
                    path.push(equity);
                }
                returns_out.push(equity / initial - 1.0);
                dd_out.push(max_drawdown_of_path(&path));
                final_out.push(equity);
            }
        }
    }

    let car_out: Vec<f64> = returns_out
        .iter()
        .map(|r| {
            let final_eq = initial * (1.0 + r);
            if final_eq > 0.0 && horizon > 0 {
                (final_eq / initial).powf(252.0 / horizon as f64) - 1.0
            } else {
                -1.0
            }
        })
        .collect();
    let dd_pct_out: Vec<f64> = dd_out.iter().map(|d| d * 100.0).collect();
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
        mc_car: summarize(car_out),
        mc_drawdown_pct: summarize(dd_pct_out),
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
        let cfg = MonteCarloConfig { runs: 300, seed: 7, horizon_days: None, method: MonteCarloMethod::DailyReturns, ..Default::default() };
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

    #[test]
    fn smart_optimizer_is_deterministic_and_limited() {
        let bars = synth_bars(400);
        let inst = Instrument::idx("TEST");
        let ranges = vec![
            ParamRange { name: "fast".into(), start: 3.0, end: 12.0, step: 3.0 },
            ParamRange { name: "slow".into(), start: 15.0, end: 45.0, step: 10.0 },
        ];
        let a = grid_search_opts(
            "TEST", &inst, &bars, None, None, false, &base_strategy(), &base_cfg(), &ranges,
            Objective::TotalReturn, 0, 5, true, 42,
        )
        .unwrap();
        let b = grid_search_opts(
            "TEST", &inst, &bars, None, None, false, &base_strategy(), &base_cfg(), &ranges,
            Objective::TotalReturn, 0, 5, true, 42,
        )
        .unwrap();
        assert_eq!(a.total_combinations, 5);
        assert!(a.evaluated + a.skipped <= 5);
        let pa: Vec<_> = a.cells.iter().map(|c| c.params.clone()).collect();
        let pb: Vec<_> = b.cells.iter().map(|c| c.params.clone()).collect();
        assert_eq!(pa, pb);
        // seed beda boleh beda
        let c = grid_search_opts(
            "TEST", &inst, &bars, None, None, false, &base_strategy(), &base_cfg(), &ranges,
            Objective::TotalReturn, 0, 5, true, 7,
        )
        .unwrap();
        let pc: Vec<_> = c.cells.iter().map(|c| c.params.clone()).collect();
        assert_ne!(pa, pc);
        // smart=false tetap exhaustive
        let full = grid_search_opts(
            "TEST", &inst, &bars, None, None, false, &base_strategy(), &base_cfg(), &ranges,
            Objective::TotalReturn, 0, 100, false, 42,
        )
        .unwrap();
        assert_eq!(full.total_combinations, 16);
    }

    #[test]
    fn grid_to_csv_has_header_and_rows() {
        let bars = synth_bars(300);
        let inst = Instrument::idx("TEST");
        let ranges = vec![ParamRange { name: "fast".into(), start: 5.0, end: 10.0, step: 5.0 }];
        let res = grid_search(
            "TEST", &inst, &bars, None, None, false, &base_strategy(), &base_cfg(), &ranges,
            Objective::TotalReturn, 0, 100,
        )
        .unwrap();
        let csv = grid_to_csv(&res);
        let lines: Vec<&str> = csv.lines().collect();
        assert!(lines[0].starts_with("rank,params,score,eligible,total_return"));
        assert_eq!(lines.len(), res.cells.len() + 1);
    }

    #[test]
    fn walk_forward_portfolio_produces_windows_and_curve() {
        let bars = synth_bars(600);
        let series: Vec<BarSeries> = ["AAA", "BBB", "CCC"]
            .iter()
            .map(|sym| BarSeries::new(*sym, false, bars.clone()))
            .collect();
        let symbols: Vec<String> = vec!["AAA".into(), "BBB".into(), "CCC".into()];
        let inst = Instrument::idx("AAA");
        let mut cfg = base_cfg();
        cfg.portfolio = Some(ab_core::PortfolioConfig {
            max_open_positions: 2,
            ..Default::default()
        });
        let ranges = vec![ParamRange { name: "fast".into(), start: 5.0, end: 10.0, step: 5.0 }];
        let wf = WalkForwardConfig {
            in_sample_bars: 200,
            out_sample_bars: 100,
            step_bars: Some(100),
            anchored: false,
            objective: Objective::TotalReturn,
            min_trades: 0,
            max_combinations: 100,
        };
        let strat = StrategySelection::Builtin { name: "buy_hold".into(), params: serde_json::json!({}) };
        let res = walk_forward_portfolio(
            "AAA,BBB,CCC", &symbols, &series, &inst, None, None, false,
            &strat, &cfg, &ranges, &wf,
        )
        .unwrap();
        assert_eq!(res.windows.len(), 4);
        assert_eq!(res.equity_curve.len(), 400);
        assert!(!res.trades.is_empty());
        assert!(res.combined_metrics.total_return.is_finite());
    }

    #[test]
    fn monte_carlo_new_methods_are_deterministic() {
        let bars = synth_bars(500);
        let inst = Instrument::idx("TEST");
        let res = run_backtest(
            "TEST", &inst, &bars, &base_strategy(), &base_cfg(), None, false, None,
        )
        .unwrap();
        for method in [MonteCarloMethod::PositionSize, MonteCarloMethod::EquityChanges] {
            let cfg = MonteCarloConfig {
                runs: 200,
                seed: 11,
                method,
                pos_size_shares: Some(100.0),
                ..Default::default()
            };
            let a = monte_carlo(&res, &cfg).unwrap();
            let b = monte_carlo(&res, &cfg).unwrap();
            assert_eq!(a.total_return.p50, b.total_return.p50);
            assert!(a.total_return.p5 <= a.total_return.p50);
            assert!(a.total_return.p50 <= a.total_return.p95);
            assert!(a.mc_car.p5 <= a.mc_car.p50);
            assert!(a.mc_car.p50 <= a.mc_car.p95);
            assert!(a.mc_drawdown_pct.p5 <= a.mc_drawdown_pct.p50);
            assert!(a.mc_drawdown_pct.p50 <= a.mc_drawdown_pct.p95);
        }
    }

    #[test]
    fn formula_optimizer_engines_run_and_are_deterministic() {
        let bars = synth_bars(240);
        let inst = Instrument::idx("TEST");
        let cfg = base_cfg();
        for eng in ["spso", "trib", "cmae"] {
            let code = format!(
                "OptimizerSetEngine(\"{eng}\"); OptimizerSetOption(\"Runs\", 2); OptimizerSetOption(\"MaxEval\", 14);\nfast = Optimize(\"fast\", 3, 2, 6, 1);\nslow = Optimize(\"slow\", 12, 8, 20, 2);\nBuy = Cross(MA(C, fast), MA(C, slow));\nSell = Cross(MA(C, slow), MA(C, fast));\nPositionSize = -100;"
            );
            let strat = StrategySelection::Formula { code, params: BTreeMap::new() };
            let ranges: Vec<ParamRange> = vec![];
            let a = grid_search_opts("TEST", &inst, &bars, None, None, false, &strat, &cfg, &ranges, Objective::Cagr, 0, 500, false, 42).unwrap();
            let b = grid_search_opts("TEST", &inst, &bars, None, None, false, &strat, &cfg, &ranges, Objective::Cagr, 0, 500, false, 42).unwrap();
            assert_eq!(a.engine, eng);
            assert_eq!(a.runs, 2);
            assert_eq!(a.max_eval, 14);
            assert!(!a.cells.is_empty(), "engine {eng} tidak mengevaluasi");
            assert!(a.evaluated <= 2 * 14, "engine {eng} melebihi budget: {}", a.evaluated);
            assert_eq!(format_params(&a.cells[0].params), format_params(&b.cells[0].params));
            assert_eq!(a.best.as_ref().map(|c| format_params(&c.params)), b.best.as_ref().map(|c| format_params(&c.params)));
            assert_eq!(a.engine_options.get("Runs"), Some(&2.0));
        }
    }

    #[test]
    fn formula_optimizer_unknown_option_and_engine_errors() {
        let bars = synth_bars(200);
        let inst = Instrument::idx("TEST");
        let cfg = base_cfg();
        let strat = StrategySelection::Formula {
            code: "OptimizerSetEngine(\"spso\"); OptimizerSetOption(\"Nope\", 1); fast = Optimize(\"fast\", 3, 2, 6, 1); Buy = Cross(MA(C, fast), MA(C, 10));".into(),
            params: BTreeMap::new(),
        };
        let err = grid_search_opts("TEST", &inst, &bars, None, None, false, &strat, &cfg, &[], Objective::Cagr, 0, 100, false, 42).unwrap_err();
        assert!(err.to_string().contains("Nope"), "{err}");
        let strat2 = StrategySelection::Formula {
            code: "OptimizerSetEngine(\"no_such_engine_xyz\"); fast = Optimize(\"fast\", 3, 2, 6, 1); Buy = Cross(MA(C, fast), MA(C, 10));".into(),
            params: BTreeMap::new(),
        };
        let err2 = grid_search_opts("TEST", &inst, &bars, None, None, false, &strat2, &cfg, &[], Objective::Cagr, 0, 100, false, 42).unwrap_err();
        assert!(err2.to_string().contains("tidak ditemukan"), "{err2}");
    }

    #[test]
    fn plugin_c_abi_runs_and_forwards_options() {
        use std::process::Command;
        let dir = std::env::temp_dir().join(format!("amirust_plugin_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugin_simple/plugin.c");
        let so = dir.join(if cfg!(target_os = "macos") { "libsimple.dylib" } else if cfg!(target_os = "windows") { "simple.dll" } else { "libsimple.so" });
        let out = Command::new("cc")
            .args(["-shared", "-fPIC", "-O2", src.to_str().unwrap(), "-o", so.to_str().unwrap(), "-lm"])
            .output();
        let Ok(out) = out else { return; };
        if !out.status.success() {
            panic!("gagal compile plugin contoh: {}", String::from_utf8_lossy(&out.stderr));
        }
        let mut evals = 0usize;
        let best = plugin::run_plugin_file(
            &so,
            &[("MaxEval".to_string(), 25.0)],
            &[1.0, 2.0],
            &[5.0, 8.0],
            &[1.0, 2.0],
            1,
            100,
            42,
            &mut |x| {
                evals += 1;
                -((x[0] - 3.0).powi(2) + (x[1] - 6.0).powi(2))
            },
        ).unwrap();
        assert!(evals > 0 && evals <= 25, "evals={evals}");
        assert_eq!(best, vec![3.0, 6.0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn jsonl_process_engine_protocol_timeout_and_max_eval() {
        let dir = std::env::temp_dir().join(format!("amirust_jsonl_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("opt.py");
        std::fs::write(&script, r#"import sys, json
init = json.loads(sys.stdin.readline())
runs = init.get("runs", 1); max_eval = init.get("max_eval", 10)
best = None; best_s = None
for i in range(max_eval):
    params = [1.0 + (i % 5)]
    print(json.dumps({"type": "eval", "params": params}), flush=True)
    r = json.loads(sys.stdin.readline())
    s = r.get("score")
    if s is not None and (best_s is None or s > best_s):
        best_s = s; best = params
print(json.dumps({"type": "done", "best": best or [1.0]}), flush=True)
"#).unwrap();
        let mut evals = 0usize;
        let cmd = format!("python3 {}", script.display());
        let best = plugin::run_jsonl_process(
            &cmd,
            &[("TimeoutMs".to_string(), 5000.0)],
            &["x".to_string()],
            &[1.0], &[5.0], &[1.0],
            1, 5, 42,
            &mut |x| { evals += 1; -((x[0] - 3.0).powi(2)) },
        ).unwrap();
        assert_eq!(evals, 5);
        assert_eq!(best, vec![3.0]);
        // timeout
        let err = plugin::run_jsonl_process(
            "sleep 2",
            &[("TimeoutMs".to_string(), 100.0)],
            &["x".to_string()], &[0.0], &[1.0], &[1.0], 1, 5, 1,
            &mut |_| 0.0,
        ).unwrap_err();
        assert!(err.to_string().contains("timeout"), "{err}");
        // max eval enforcement
        let script2 = dir.join("forever.py");
        std::fs::write(&script2, r#"import sys, json
sys.stdin.readline()
for i in range(100):
    print(json.dumps({"type":"eval","params":[2.0]}), flush=True)
    sys.stdin.readline()
"#).unwrap();
        let err2 = plugin::run_jsonl_process(
            &format!("python3 {}", script2.display()),
            &[],
            &["x".to_string()], &[1.0], &[3.0], &[1.0], 1, 2, 1,
            &mut |_| 0.0,
        ).unwrap_err();
        assert!(err2.to_string().contains("MaxEval"), "{err2}");
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn custom_metric_objective_and_csv_column() {
        let bars = synth_bars(260);
        let inst = Instrument::idx("TEST");
        let cfg = base_cfg();
        let code = r#"
fast = Optimize("fast", 3, 2, 5, 1);
slow = 10;
Buy = Cross(MA(C, fast), MA(C, slow));
Sell = Cross(MA(C, slow), MA(C, fast));
PositionSize = -100;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) { bo.ProcessTradeSignals(i); }
    bo.PostProcess();
    AddCustomMetric("myscore", fast * 10, combineLast);
}
"#;
        let strat = StrategySelection::Formula { code: code.into(), params: BTreeMap::new() };
        let obj = Objective::parse("custom:myscore").unwrap();
        assert_eq!(obj, Objective::Custom("myscore".into()));
        let res = grid_search("TEST", &inst, &bars, None, None, false, &strat, &cfg, &[], obj, 0, 100).unwrap();
        assert_eq!(res.best.as_ref().unwrap().params["fast"], 5.0);
        assert_eq!(res.best.as_ref().unwrap().score, Some(50.0));
        assert_eq!(res.cells[0].metrics.custom_metrics.get("myscore"), Some(&50.0));
        let csv = grid_to_csv(&res);
        assert!(csv.lines().next().unwrap().contains("custom_myscore"), "{csv}");
        assert!(csv.contains("50.00000000"), "{csv}");
    }

}
