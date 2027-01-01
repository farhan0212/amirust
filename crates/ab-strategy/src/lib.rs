//! Strategi bawaan + DSL formula AFL-like subset.
//!
//! Menghasilkan `SignalSet`: sinyal entry/exit long/short per bar, plus hint
//! ukuran posisi (persen ekuitas / nominal tetap) dan deret overlay untuk chart.

use ab_core::{Bar, BarSeries, StrategySelection};
use ab_indicators as ta;
use serde::Serialize;
use std::collections::BTreeMap;
use thiserror::Error;

pub mod formula;
pub use formula::{eval_formula_with_params, formula_params, FormulaParam};

pub const ENGINE_VERSION: &str = "0.1.0";

#[derive(Debug, Error)]
pub enum StrategyError {
    #[error("strategi tidak dikenal: {0}")]
    UnknownStrategy(String),
    #[error("parameter tidak valid: {0}")]
    InvalidParam(String),
    #[error("kesalahan formula: {0}")]
    Formula(String),
}

#[derive(Clone, Debug, Serialize)]
pub struct ParamSpec {
    pub name: String,
    pub label: String,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub integer: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct StrategyDescriptor {
    pub name: String,
    pub label: String,
    pub description: String,
    pub params: Vec<ParamSpec>,
}

/// Jenis stop yang bisa diaktifkan formula lewat `ApplyStop()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    Loss,
    Profit,
    Trailing,
    NBar,
}

/// Satuan `amount` pada stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopMode {
    /// Persen harga entry (atau harga ekstrem untuk trailing).
    Percent,
    /// Selisih harga absolut (poin/rupiah).
    Point,
    /// Jumlah bar (khusus NBar).
    Bars,
}

/// Satu aturan stop aktif; `amount` boleh per-bar (mis. kelipatan ATR).
#[derive(Clone, Debug)]
pub struct StopSpec {
    pub kind: StopKind,
    pub mode: StopMode,
    pub amount: Vec<f64>,
    /// Ambang profit (satuan `mode`) sebelum trailing stop mulai ratchet.
    /// `None`/0 = ratchet aktif sejak bar pertama setelah entry.
    pub activation_floor: Option<f64>,
    /// 0 = exit di harga close (cek close vs level), 1 = exit di level stop (default),
    /// 2 = cek High/Low tapi isi di open bar berikutnya.
    pub exit_at_stop: u8,
    /// true = amount dievaluasi ulang tiap bar (default, perilaku lama).
    /// false = kunci amount pada bar entry.
    pub volatile: bool,
    /// Setelah stop ini kena, abaikan sinyal entry N bar.
    pub reentry_delay: usize,
    /// Offset bar validitas stop (inklusif). None/0 = tidak dibatasi.
    pub valid_from: Option<usize>,
    /// Offset bar validitas stop (inklusif). None/0 = tidak dibatasi.
    pub valid_to: Option<usize>,
}

/// Urutan evaluasi stop. Nilai adalah kode alasan: 6 ruin, 2 loss, 3 profit, 4 trailing, 5 N-bar.
/// Default: ruin → loss → profit → trailing → N-bar.
pub const DEFAULT_STOP_PRECEDENCE: [u8; 5] = [6, 2, 3, 4, 5];

/// Direktif backtest yang dikumpulkan dari formula (SetOption/SetTradeDelays/ApplyStop).
#[derive(Clone, Debug)]
pub struct TradeDirectives {
    /// [buy, sell, short, cover] dalam bar. None = pakai default timing engine.
    pub trade_delays: Option<[usize; 4]>,
    /// SetOption("InitialEquity", ...): menimpa modal awal konfigurasi.
    pub initial_equity: Option<f64>,
    /// SetOption("RoundLotSize", ...): menimpa ukuran lot instrumen.
    pub round_lot_size: Option<u32>,
    /// SetOption("AllowPositionShrinking", ...): true = potong qty ke kas tersedia; false = tolak.
    /// None = tidak diset formula (engine pakai default konteksnya).
    pub allow_position_shrinking: Option<bool>,
    /// SetOption("PriceBoundChecking", ...): jepit harga kustom ke [Low,High] bar eksekusi. Default false.
    pub price_bound_checking: bool,
    /// SetOption("AllowSameBarExit", ...): izinkan exit di bar yang sama dengan entry. Default true.
    pub allow_same_bar_exit: bool,
    /// SetOption("ReverseSignalForcesExit", ...): sinyal entry lawan arah memaksa exit. Default false.
    pub reverse_signal_forces_exit: bool,
    /// SetOption("HoldMinBars", ...): tahan exit minimal N bar sejak entry.
    pub hold_min_bars: usize,
    /// SetOption("HoldMinDays", ...): tahan exit minimal N hari kalender sejak entry.
    pub hold_min_days: usize,
    /// SetOption("MaxTraded", ...): batas ukuran trade sebagai % volume bar entry. None = tidak dibatasi.
    pub max_traded_pct: Option<f64>,
    /// SetOption("SettlementDelay", ...): hari kalender sebelum hasil jual bisa dipakai beli.
    pub settlement_delay_days: usize,
    /// SetOption("EarlyExitBars", ...): periode bar untuk fee early exit.
    pub early_exit_bars: usize,
    /// SetOption("EarlyExitDays", ...): periode hari kalender untuk fee early exit.
    pub early_exit_days: usize,
    /// SetOption("EarlyExitFee", ...): fee persen bila exit dalam periode early-exit.
    pub early_exit_fee_pct: f64,
    /// SetOption("DisableRuinStop", ...): nonaktifkan paksa-exit saat equity <= 0.
    pub disable_ruin_stop: bool,
    pub stops: Vec<StopSpec>,
    /// Urutan evaluasi stop (kode alasan). Default = DEFAULT_STOP_PRECEDENCE.
    pub stop_precedence: [u8; 5],
}

impl Default for TradeDirectives {
    fn default() -> Self {
        Self {
            trade_delays: None,
            initial_equity: None,
            round_lot_size: None,
            allow_position_shrinking: None,
            price_bound_checking: false,
            allow_same_bar_exit: true,
            reverse_signal_forces_exit: false,
            hold_min_bars: 0,
            hold_min_days: 0,
            max_traded_pct: None,
            settlement_delay_days: 0,
            early_exit_bars: 0,
            early_exit_days: 0,
            early_exit_fee_pct: 0.0,
            disable_ruin_stop: false,
            stops: Vec::new(),
            stop_precedence: DEFAULT_STOP_PRECEDENCE,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SignalSet {
    pub entry_long: Vec<bool>,
    pub exit_long: Vec<bool>,
    pub entry_short: Vec<bool>,
    pub exit_short: Vec<bool>,
    /// Diset oleh formula `PositionSize` (persen ekuitas). NaN = tidak diset.
    pub position_pct: Option<Vec<f64>>,
    /// Nominal tetap (IDR). NaN = tidak diset.
    pub position_amount: Option<Vec<f64>>,
    /// Harga eksekusi per sisi (`BuyPrice`, `SellPrice`, `ShortPrice`, `CoverPrice`).
    pub buy_price: Option<Vec<f64>>,
    pub sell_price: Option<Vec<f64>>,
    pub short_price: Option<Vec<f64>>,
    pub cover_price: Option<Vec<f64>>,
    /// Penanda scaling dari formula (`ScaleIn`, `ScaleOut`), boolean series.
    pub scale_in: Option<Vec<bool>>,
    pub scale_out: Option<Vec<bool>>,
    pub directives: TradeDirectives,
    /// Deret variabel pengguna untuk overlay chart (boleh berisi NaN).
    pub series: BTreeMap<String, Vec<f64>>,
}

impl SignalSet {
    fn empty(n: usize) -> Self {
        Self {
            entry_long: vec![false; n],
            exit_long: vec![false; n],
            entry_short: vec![false; n],
            exit_short: vec![false; n],
            position_pct: None,
            position_amount: None,
            buy_price: None,
            sell_price: None,
            short_price: None,
            cover_price: None,
            scale_in: None,
            scale_out: None,
            directives: TradeDirectives::default(),
            series: BTreeMap::new(),
        }
    }
}

fn p(params: &serde_json::Value, key: &str, default: f64) -> f64 {
    match params.get(key) {
        Some(serde_json::Value::Number(n)) => n.as_f64().unwrap_or(default),
        Some(serde_json::Value::String(s)) => s.parse::<f64>().unwrap_or(default),
        Some(serde_json::Value::Bool(b)) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        _ => default,
    }
}

fn pi(params: &serde_json::Value, key: &str, default: usize) -> Result<usize, StrategyError> {
    let v = p(params, key, default as f64);
    if !v.is_finite() || v < 1.0 || v > 10_000.0 {
        return Err(StrategyError::InvalidParam(format!(
            "{key} harus bilangan bulat positif (1..10000)"
        )));
    }
    Ok(v.round() as usize)
}

pub fn list_strategies() -> Vec<StrategyDescriptor> {
    let n = |name: &str, label: &str, default: f64, min: f64, max: f64, step: f64, integer: bool| ParamSpec {
        name: name.into(),
        label: label.into(),
        default,
        min,
        max,
        step,
        integer,
    };
    vec![
        StrategyDescriptor {
            name: "buy_hold".into(),
            label: "Buy & Hold".into(),
            description: "Beli di bar pertama dan tahan sampai akhir periode.".into(),
            params: vec![],
        },
        StrategyDescriptor {
            name: "sma_cross".into(),
            label: "SMA Crossover".into(),
            description: "Beli saat MA cepat memotong ke atas MA lambat; jual saat kebalikannya.".into(),
            params: vec![
                n("fast", "Periode cepat", 10.0, 1.0, 200.0, 1.0, true),
                n("slow", "Periode lambat", 30.0, 2.0, 400.0, 1.0, true),
            ],
        },
        StrategyDescriptor {
            name: "ema_cross".into(),
            label: "EMA Crossover".into(),
            description: "Beli saat EMA cepat memotong ke atas EMA lambat; jual saat kebalikannya.".into(),
            params: vec![
                n("fast", "Periode cepat", 12.0, 1.0, 200.0, 1.0, true),
                n("slow", "Periode lambat", 26.0, 2.0, 400.0, 1.0, true),
            ],
        },
        StrategyDescriptor {
            name: "rsi_reversion".into(),
            label: "RSI Mean Reversion".into(),
            description: "Beli saat RSI turun melewati batas bawah; jual saat RSI naik melewati batas atas.".into(),
            params: vec![
                n("period", "Periode RSI", 14.0, 2.0, 100.0, 1.0, true),
                n("buy_below", "Batas bawah (beli)", 30.0, 1.0, 50.0, 1.0, false),
                n("sell_above", "Batas atas (jual)", 70.0, 50.0, 99.0, 1.0, false),
            ],
        },
        StrategyDescriptor {
            name: "donchian_breakout".into(),
            label: "Donchian Breakout".into(),
            description: "Beli saat close menembus high tertinggi N bar sebelumnya; jual saat menembus low terendah M bar.".into(),
            params: vec![
                n("entry", "Periode breakout", 20.0, 2.0, 200.0, 1.0, true),
                n("exit", "Periode exit", 10.0, 2.0, 200.0, 1.0, true),
            ],
        },
        StrategyDescriptor {
            name: "macd_cross".into(),
            label: "MACD Crossover".into(),
            description: "Beli saat garis MACD memotong ke atas signal; jual saat memotong ke bawah.".into(),
            params: vec![
                n("fast", "EMA cepat", 12.0, 1.0, 100.0, 1.0, true),
                n("slow", "EMA lambat", 26.0, 2.0, 200.0, 1.0, true),
                n("signal", "Periode signal", 9.0, 1.0, 100.0, 1.0, true),
            ],
        },
    ]
}

fn cols(bars: &[Bar]) -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
    (
        bars.iter().map(|b| b.open).collect(),
        bars.iter().map(|b| b.high).collect(),
        bars.iter().map(|b| b.low).collect(),
        bars.iter().map(|b| b.close).collect(),
        bars.iter().map(|b| b.volume).collect(),
    )
}

impl SignalSet {
    /// Skor kandidat (PositionScore).
    ///
    /// Bila formula mengisi variabel `PositionScore` (deret), nilai skornya
    /// adalah nilai terakhir finite dari deret tersebut. Jika formula tidak
    /// mengisi `PositionScore`, semua kandidat menerima 1.0 dan urutan
    /// simbol di universe menjadi tie-break (pilihan rencana, dicatat di README).
    pub fn position_score(&self) -> f64 {
        for (k, vals) in &self.series {
            if k.eq_ignore_ascii_case("POSITIONSCORE") {
                for v in vals.iter().rev() {
                    if v.is_finite() {
                        return *v;
                    }
                }
                break;
            }
        }
        1.0
    }
}

/// Kandidat satu simbol untuk mode portofolio: SignalSet + skor kandidat.
#[derive(Clone, Debug)]
pub struct SymbolCandidate {
    pub symbol: String,
    pub signal: SignalSet,
    pub position_score: f64,
}

/// Evaluasi strategi per simbol. Setiap simbol memakai hanya bar simbol itu
/// sendiri (tanpa `Foreign`).
pub fn generate_symbol_signals(
    symbols: &[String],
    selection: &StrategySelection,
    series: &[BarSeries],
) -> Result<Vec<SymbolCandidate>, StrategyError> {
    let mut out = Vec::new();
    for sym in symbols {
        let Some(s) = series.iter().find(|s| &s.symbol == sym) else {
            return Err(StrategyError::Formula(format!(
                "data tidak tersedia untuk simbol {sym}"
            )));
        };
        if s.bars.is_empty() {
            return Err(StrategyError::Formula(format!(
                "data kosong untuk simbol {sym}"
            )));
        }
        let signal = generate(selection, &s.bars)?;
        out.push(SymbolCandidate {
            symbol: sym.clone(),
            position_score: signal.position_score(),
            signal,
        });
    }
    Ok(out)
}

pub fn generate(selection: &StrategySelection, bars: &[Bar]) -> Result<SignalSet, StrategyError> {
    match selection {
        StrategySelection::Builtin { name, params } => generate_builtin(name, params, bars),
        StrategySelection::Formula { code, params } => formula::eval_formula_with_params(code, bars, params),
    }
}

pub fn generate_builtin(
    name: &str,
    params: &serde_json::Value,
    bars: &[Bar],
) -> Result<SignalSet, StrategyError> {
    let n = bars.len();
    let (_o, h, l, c, _v) = cols(bars);
    let mut sig = SignalSet::empty(n);
    if n == 0 {
        return Ok(sig);
    }
    match name {
        "buy_hold" => {
            sig.entry_long[0] = true;
        }
        "sma_cross" | "ema_cross" => {
            let fast = pi(params, "fast", if name == "sma_cross" { 10 } else { 12 })?;
            let slow = pi(params, "slow", if name == "sma_cross" { 30 } else { 26 })?;
            if slow <= fast {
                return Err(StrategyError::InvalidParam(
                    "periode lambat harus lebih besar dari periode cepat".into(),
                ));
            }
            let (f, s) = if name == "sma_cross" {
                (ta::sma(&c, fast), ta::sma(&c, slow))
            } else {
                (ta::ema(&c, fast), ta::ema(&c, slow))
            };
            sig.entry_long = ta::cross_up(&f, &s);
            sig.exit_long = ta::cross_down(&f, &s);
            sig.series.insert("fast".into(), f);
            sig.series.insert("slow".into(), s);
        }
        "rsi_reversion" => {
            let period = pi(params, "period", 14)?;
            let buy_below = p(params, "buy_below", 30.0);
            let sell_above = p(params, "sell_above", 70.0);
            if buy_below >= sell_above {
                return Err(StrategyError::InvalidParam(
                    "batas bawah harus lebih kecil dari batas atas".into(),
                ));
            }
            let r = ta::rsi(&c, period);
            let lo = vec![buy_below; n];
            let hi = vec![sell_above; n];
            sig.entry_long = ta::cross_down(&r, &lo);
            sig.exit_long = ta::cross_up(&r, &hi);
            sig.series.insert("rsi".into(), r);
        }
        "donchian_breakout" => {
            let entry = pi(params, "entry", 20)?;
            let exit = pi(params, "exit", 10)?;
            let upper = ta::hhv(&h, entry);
            let lower = ta::llv(&l, exit);
            let prev_upper = ta::shift(&upper, 1);
            let prev_lower = ta::shift(&lower, 1);
            for i in 0..n {
                sig.entry_long[i] = prev_upper[i].is_finite() && c[i] > prev_upper[i];
                sig.exit_long[i] = prev_lower[i].is_finite() && c[i] < prev_lower[i];
            }
            sig.series.insert("upper".into(), prev_upper);
            sig.series.insert("lower".into(), prev_lower);
        }
        "macd_cross" => {
            let fast = pi(params, "fast", 12)?;
            let slow = pi(params, "slow", 26)?;
            let signal_period = pi(params, "signal", 9)?;
            if slow <= fast {
                return Err(StrategyError::InvalidParam(
                    "EMA lambat harus lebih besar dari EMA cepat".into(),
                ));
            }
            let (line, signal, _hist) = ta::macd(&c, fast, slow, signal_period);
            sig.entry_long = ta::cross_up(&line, &signal);
            sig.exit_long = ta::cross_down(&line, &signal);
            sig.series.insert("macd".into(), line);
            sig.series.insert("signal".into(), signal);
        }
        other => return Err(StrategyError::UnknownStrategy(other.into())),
    }
    Ok(sig)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_core::Bar;

    fn mk_bars(closes: &[f64]) -> Vec<Bar> {
        closes
            .iter()
            .enumerate()
            .map(|(i, c)| Bar {
                ts: (i as i64) * 86_400_000,
                open: *c,
                high: *c + 1.0,
                low: *c - 1.0,
                close: *c,
                volume: 1000.0,
            })
            .collect()
    }

    #[test]
    fn sma_cross_triggers_entry() {
        let bars = mk_bars(&[10.0, 9.0, 8.0, 9.0, 10.0, 11.0, 12.0]);
        let sig = generate_builtin(
            "sma_cross",
            &serde_json::json!({"fast": 2, "slow": 3}),
            &bars,
        )
        .unwrap();
        assert!(sig.entry_long.iter().any(|x| *x));
    }

    #[test]
    fn formula_buy_cross() {
        let bars = mk_bars(&[10.0, 9.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 13.0, 12.0, 11.0, 10.0, 9.0]);
        let code = "fast = MA(C, 2); slow = MA(C, 4); Buy = Cross(fast, slow); Sell = Cross(slow, fast); PositionSize = -50;";
        let sig = formula::eval_formula(code, &bars).unwrap();
        assert!(sig.entry_long.iter().any(|x| *x));
        assert!(sig.exit_long.iter().any(|x| *x));
        let pct = sig.position_pct.unwrap();
        assert_eq!(pct[0], 50.0);
    }

    #[test]
    fn formula_unknown_ident_errors() {
        let bars = mk_bars(&[1.0, 2.0, 3.0]);
        assert!(formula::eval_formula("Buy = Foo + 1;", &bars).is_err());
    }

    #[test]
    fn formula_optimize_defaults_and_overrides() {
        let bars = mk_bars(&[10.0, 9.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 13.0, 12.0, 11.0, 10.0, 9.0]);
        let code = r#"fast = Optimize("fast", 2, 1, 5, 1);
slow = Param("slow", 4, 2, 10, 1);
Buy = Cross(MA(C, fast), MA(C, slow));
Sell = Cross(MA(C, slow), MA(C, fast));
PositionSize = -50;"#;
        let declared = formula_params(code).unwrap();
        assert_eq!(declared.len(), 2);
        assert_eq!(declared[0].name, "fast");
        assert_eq!((declared[0].default, declared[0].min, declared[0].max, declared[0].step), (2.0, 1.0, 5.0, 1.0));
        assert_eq!(declared[1].name, "slow");
        assert_eq!((declared[1].default, declared[1].min, declared[1].max, declared[1].step), (4.0, 2.0, 10.0, 1.0));

        // Tanpa override = default formula.
        let sig_default = formula::eval_formula(code, &bars).unwrap();
        assert_eq!(sig_default.entry_long, generate(&StrategySelection::Formula { code: code.into(), params: Default::default() }, &bars).unwrap().entry_long);

        // Override parameter lewat peta params.
        let mut params = BTreeMap::new();
        params.insert("fast".to_string(), 1.0);
        params.insert("slow".to_string(), 3.0);
        let sig_override = formula::eval_formula_with_params(code, &bars, &params).unwrap();
        assert!(sig_default.entry_long.iter().any(|x| *x));
        assert!(sig_override.entry_long.iter().any(|x| *x));
        // MA(1) vs MA(3) berbeda dari MA(2) vs MA(4) pada deret awal.
        assert_ne!(sig_default.entry_long, sig_override.entry_long);

        // Parameter yang tidak dideklarasikan ditolak.
        let mut bad = BTreeMap::new();
        bad.insert("nope".to_string(), 1.0);
        assert!(formula::eval_formula_with_params(code, &bars, &bad).is_err());
    }

    #[test]
    fn formula_optimize_argument_errors() {
        let bars = mk_bars(&[1.0, 2.0, 3.0]);
        assert!(formula::eval_formula(r#"x = Optimize("fast", 10, 5, 25); Buy = C > x;"#, &bars).is_err());
        assert!(formula::eval_formula(r#"x = Optimize("fast", 10, 5, 25, 0); Buy = C > x;"#, &bars).is_err());
        assert!(formula::eval_formula(r#"x = Optimize("fast", 10, 30, 25, 5); Buy = C > x;"#, &bars).is_err());
        assert!(formula::eval_formula(r#"x = Optimize(123, 10, 5, 25, 5); Buy = C > x;"#, &bars).is_err());
        assert!(formula::eval_formula(r#"x = Optimize("fast", 10, 5, 25, 5); y = Optimize("fast", 1, 1, 2, 1); Buy = C > x;"#, &bars).is_err());
        // string tidak ditutup
        assert!(formula::eval_formula(r#"x = Optimize("fast, 10, 5, 25, 5); Buy = C > x;"#, &bars).is_err());
        // string di luar Optimize ditolak saat evaluasi
        assert!(formula::eval_formula(r#"Buy = "x" == C;"#, &bars).is_err());
    }

    fn ser(symbol: &str, closes: &[f64]) -> BarSeries {
        let bars = mk_bars(closes);
        BarSeries::new(symbol, false, bars)
    }

    #[test]
    fn position_score_from_formula_variable() {
        let bars = mk_bars(&[10.0, 11.0, 12.0, 13.0]);
        let code = "PositionScore = 3; Buy = C > 100;";
        let sig = formula::eval_formula(code, &bars).unwrap();
        // PositionScore dicatat sebagai variabel series (key atas).
        assert!(sig.series.contains_key("POSITIONSCORE"));
        assert_eq!(sig.series["POSITIONSCORE"].len(), 4);
        assert!(sig.series["POSITIONSCORE"].iter().all(|x| *x == 3.0));
        assert_eq!(sig.position_score(), 3.0);
    }

    #[test]
    fn position_score_defaults_to_one() {
        let bars = mk_bars(&[10.0, 11.0, 12.0, 13.0]);
        let code = "Buy = C > 100;";
        let sig = formula::eval_formula(code, &bars).unwrap();
        assert!(!sig.series.contains_key("POSITIONSCORE"));
        // Tanpa PositionScore semua kandidat menerima 1.0.
        assert_eq!(sig.position_score(), 1.0);
    }

    #[test]
    fn generate_symbol_signals_evaluates_each_symbol_alone() {
        let symbols: Vec<String> = vec!["SYM_A".into(), "SYM_B".into()];
        let series = vec![
            ser("SYM_A", &[100.0, 110.0, 105.0, 120.0, 115.0, 130.0, 125.0, 140.0]),
            ser("SYM_B", &[50.0, 45.0, 55.0, 40.0, 60.0, 35.0, 65.0, 30.0]),
        ];
        let selection = StrategySelection::Builtin {
            name: "buy_hold".into(),
            params: serde_json::json!({}),
        };
        let cands = generate_symbol_signals(&symbols, &selection, &series).unwrap();
        assert_eq!(cands.len(), 2);
        for (i, c) in cands.iter().enumerate() {
            assert_eq!(c.symbol, symbols[i]);
            // Setiap simbol memakai bar simbol itu sendiri: buy_hold entry di bar 0.
            assert!(c.signal.entry_long[0], "c{i}");
            assert!(!c.signal.entry_long[1..].iter().any(|x| *x), "c{i}");
            // Tanpa PositionScore, skor default 1.0 untuk semua kandidat.
            assert_eq!(c.position_score, 1.0);
        }
    }
}