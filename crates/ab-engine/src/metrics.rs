//! Perhitungan metrik kinerja dari kurva ekuitas & daftar trade.

use crate::{EquityPoint, Trade};
use ab_core::{BacktestConfig, BarSeries};
use serde::{Deserialize, Serialize};

const TRADING_DAYS: f64 = 252.0;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Metrics {
    pub initial_equity: f64,
    pub final_equity: f64,
    pub total_return: f64,
    pub cagr: f64,
    pub volatility: f64,
    pub sharpe: Option<f64>,
    pub sortino: Option<f64>,
    pub calmar: Option<f64>,
    pub max_drawdown: f64,
    pub max_drawdown_duration_bars: usize,
    pub max_drawdown_start_ts: Option<i64>,
    pub max_drawdown_end_ts: Option<i64>,
    pub recovery_ts: Option<i64>,
    pub exposure: f64,
    pub turnover: f64,
    pub trades: usize,
    pub win_rate: f64,
    pub profit_factor: Option<f64>,
    pub expectancy: f64,
    pub avg_win: Option<f64>,
    pub avg_loss: Option<f64>,
    pub largest_win: Option<f64>,
    pub largest_loss: Option<f64>,
    pub avg_holding_bars: f64,
    pub total_commission: f64,
    pub total_slippage: f64,
    pub realized_pnl: f64,
    pub benchmark_return: Option<f64>,
    pub alpha: Option<f64>,
    pub beta: Option<f64>,
    pub correlation: Option<f64>,
    pub risk_free_rate: f64,
    #[serde(default)]
    pub interest_earned: f64,
    #[serde(default)]
    pub interest_charged: f64,
    // --- Metrik AmiBroker (T4.1) ---
    #[serde(default)]
    pub k_ratio: Option<f64>,
    #[serde(default)]
    pub ulcer_index: Option<f64>,
    #[serde(default)]
    pub ulcer_performance_index: Option<f64>,
    #[serde(default)]
    pub standard_error: Option<f64>,
    #[serde(default)]
    pub risk_reward_ratio: Option<f64>,
    #[serde(default)]
    pub risk_adjusted_return: Option<f64>,
    #[serde(default)]
    pub net_risk_adjusted_return: Option<f64>,
    #[serde(default)]
    pub recovery_factor: Option<f64>,
    #[serde(default)]
    pub payoff_ratio: Option<f64>,
    #[serde(default)]
    pub expectancy_pct: Option<f64>,
    #[serde(default)]
    pub sharpe_of_trades: Option<f64>,
    #[serde(default)]
    pub max_trade_drawdown: Option<f64>,
    #[serde(default)]
    pub max_consecutive_wins: usize,
    #[serde(default)]
    pub max_consecutive_losses: usize,
    #[serde(default)]
    pub avg_win_loss_ratio: Option<f64>,
    #[serde(default)]
    pub bars_in_largest_win: usize,
    #[serde(default)]
    pub bars_in_largest_loss: usize,
}

/// Statistik terpisah All / Long / Short.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SplitMetrics {
    pub all: Metrics,
    pub long: Metrics,
    pub short: Metrics,
}

fn opt(x: f64) -> Option<f64> {
    if x.is_finite() {
        Some(x)
    } else {
        None
    }
}

fn finite(x: f64) -> f64 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        0.0
    } else {
        xs.iter().sum::<f64>() / xs.len() as f64
    }
}

fn var(xs: &[f64], m: f64) -> f64 {
    if xs.is_empty() {
        0.0
    } else {
        xs.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / xs.len() as f64
    }
}

fn cov(xs: &[f64], xm: f64, ys: &[f64], ym: f64) -> f64 {
    let n = xs.len().min(ys.len());
    if n == 0 {
        0.0
    } else {
        (0..n).map(|i| (xs[i] - xm) * (ys[i] - ym)).sum::<f64>() / n as f64
    }
}

pub fn compute_metrics(
    curve: &[EquityPoint],
    trades: &[Trade],
    config: &BacktestConfig,
    _benchmark: Option<&BarSeries>,
    total_commission: f64,
    total_slippage: f64,
) -> Metrics {
    let n = curve.len();
    let initial = config.initial_cash;
    let mut m = Metrics::default();
    if n == 0 {
        return m;
    }
    let final_equity = curve[n - 1].equity;
    let total_return = if initial > 0.0 { final_equity / initial - 1.0 } else { 0.0 };
    let years = (curve[n - 1].ts - curve[0].ts) as f64 / (365.25 * 86_400_000.0);
    let cagr = if years > 1e-9 && final_equity > 0.0 && initial > 0.0 {
        (final_equity / initial).powf(1.0 / years) - 1.0
    } else {
        total_return
    };

    // Return harian.
    let mut rets: Vec<f64> = Vec::new();
    let mut idxs: Vec<usize> = Vec::new();
    for i in 1..n {
        let p = curve[i - 1].equity;
        if p > 0.0 && curve[i].equity.is_finite() {
            rets.push(curve[i].equity / p - 1.0);
            idxs.push(i);
        }
    }
    let rf_daily = (1.0 + config.risk_free_rate).powf(1.0 / TRADING_DAYS) - 1.0;
    let mean_r = mean(&rets);
    let sd_r = var(&rets, mean_r).sqrt();
    let volatility = sd_r * TRADING_DAYS.sqrt();
    let sharpe = if sd_r > 1e-12 {
        opt((mean_r - rf_daily) / sd_r * TRADING_DAYS.sqrt())
    } else {
        None
    };
    let downside = if rets.is_empty() {
        0.0
    } else {
        (rets
            .iter()
            .map(|r| {
                let d = (r - rf_daily).min(0.0);
                d * d
            })
            .sum::<f64>()
            / rets.len() as f64)
            .sqrt()
    };
    let sortino = if downside > 1e-12 {
        opt((mean_r - rf_daily) / downside * TRADING_DAYS.sqrt())
    } else {
        None
    };

    // Max drawdown & durasi.
    let mut peak_val = curve[0].equity;
    let mut peak_idx = 0usize;
    let mut min_dd = 0.0f64;
    let mut dd_peak_idx = 0usize;
    let mut dd_trough_idx = 0usize;
    let mut dd_peak_val = peak_val;
    for i in 0..n {
        if curve[i].equity > peak_val {
            peak_val = curve[i].equity;
            peak_idx = i;
        }
        if peak_val > 0.0 {
            let dd = curve[i].equity / peak_val - 1.0;
            if dd < min_dd - 1e-15 {
                min_dd = dd;
                dd_peak_idx = peak_idx;
                dd_trough_idx = i;
                dd_peak_val = peak_val;
            }
        }
    }
    let max_drawdown = -min_dd;
    let (recovery_idx, recovery_ts) = if min_dd < 0.0 {
        let mut found = None;
        for j in (dd_trough_idx + 1)..n {
            if curve[j].equity >= dd_peak_val {
                found = Some(j);
                break;
            }
        }
        (found, found.map(|j| curve[j].ts))
    } else {
        (None, None)
    };
    let dd_duration = if min_dd < 0.0 {
        recovery_idx.unwrap_or(n - 1).saturating_sub(dd_peak_idx)
    } else {
        0
    };
    let calmar = if max_drawdown > 1e-12 {
        opt(cagr / max_drawdown)
    } else {
        None
    };

    let exposure = curve.iter().filter(|p| p.position != 0.0).count() as f64 / n as f64;
    let mean_equity = mean(&curve.iter().map(|p| p.equity).collect::<Vec<_>>());
    let notional: f64 = trades
        .iter()
        .map(|t| t.qty * (t.entry_price.abs() + t.exit_price.abs()))
        .sum();
    let turnover = if mean_equity > 0.0 { notional / mean_equity } else { 0.0 };

    // Statistik trade.
    let nt = trades.len();
    let wins: Vec<f64> = trades.iter().filter(|t| t.pnl > 0.0).map(|t| t.pnl).collect();
    let losses: Vec<f64> = trades.iter().filter(|t| t.pnl < 0.0).map(|t| t.pnl).collect();
    let gross_profit: f64 = wins.iter().sum();
    let gross_loss: f64 = losses.iter().sum::<f64>().abs();
    let win_rate = if nt > 0 { wins.len() as f64 / nt as f64 } else { 0.0 };
    let profit_factor = if gross_loss > 1e-12 {
        opt(gross_profit / gross_loss)
    } else {
        None
    };
    let expectancy = if nt > 0 {
        trades.iter().map(|t| t.pnl).sum::<f64>() / nt as f64
    } else {
        0.0
    };
    let avg_win = if wins.is_empty() { None } else { opt(mean(&wins)) };
    let avg_loss = if losses.is_empty() { None } else { opt(mean(&losses)) };
    let largest_win = trades.iter().map(|t| t.pnl).fold(None, |a, b| Some(a.map_or(b, |x: f64| x.max(b))));
    let largest_loss = trades.iter().map(|t| t.pnl).fold(None, |a, b| Some(a.map_or(b, |x: f64| x.min(b))));
    let avg_holding_bars = if nt > 0 {
        trades.iter().map(|t| t.bars_held as f64).sum::<f64>() / nt as f64
    } else {
        0.0
    };
    let realized_pnl: f64 = trades.iter().map(|t| t.pnl).sum();

    // Benchmark (dari titik kurva yang sudah dialign).
    let bench_pts: Vec<(usize, f64)> = curve
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.benchmark.filter(|b| b.is_finite() && *b > 0.0).map(|b| (i, b)))
        .collect();
    let (benchmark_return, alpha, beta, correlation) = if bench_pts.len() >= 2 {
        let first_b = bench_pts.first().unwrap().1;
        let last_b = bench_pts.last().unwrap().1;
        let brett = last_b / first_b - 1.0;
        let mut rs = Vec::new();
        let mut rb = Vec::new();
        for i in 1..n {
            if let (Some(b0), Some(b1)) = (curve[i - 1].benchmark, curve[i].benchmark) {
                let e0 = curve[i - 1].equity;
                let e1 = curve[i].equity;
                if b0 > 0.0 && b1 > 0.0 && e0 > 0.0 {
                    rs.push(e1 / e0 - 1.0);
                    rb.push(b1 / b0 - 1.0);
                }
            }
        }
        let _ = idxs;
        let mr = mean(&rs);
        let mb = mean(&rb);
        let vr = var(&rb, mb);
        let sr = var(&rs, mr).sqrt();
        let sb = vr.sqrt();
        let beta_v = if vr > 1e-18 {
            let c = cov(&rs, mr, &rb, mb);
            let b = c / vr;
            let alpha_v = (mr - rf_daily - b * (mb - rf_daily)) * TRADING_DAYS;
            let corr = if sr > 1e-18 && sb > 1e-18 {
                opt(c / (sr * sb))
            } else {
                None
            };
            (opt(b), opt(alpha_v), corr)
        } else {
            (None, None, None)
        };
        (opt(brett), beta_v.1, beta_v.0, beta_v.2)
    } else {
        (None, None, None, None)
    };

    m.initial_equity = finite(initial);
    m.final_equity = finite(final_equity);
    m.total_return = finite(total_return);
    m.cagr = finite(cagr);
    m.volatility = finite(volatility);
    m.sharpe = sharpe;
    m.sortino = sortino;
    m.calmar = calmar;
    m.max_drawdown = finite(max_drawdown);
    m.max_drawdown_duration_bars = dd_duration;
    m.max_drawdown_start_ts = if min_dd < 0.0 { Some(curve[dd_peak_idx].ts) } else { None };
    m.max_drawdown_end_ts = if min_dd < 0.0 { Some(curve[dd_trough_idx].ts) } else { None };
    m.recovery_ts = recovery_ts;
    m.exposure = finite(exposure);
    m.turnover = finite(turnover);
    m.trades = nt;
    m.win_rate = finite(win_rate);
    m.profit_factor = profit_factor;
    m.expectancy = finite(expectancy);
    m.avg_win = avg_win;
    m.avg_loss = avg_loss;
    m.largest_win = largest_win;
    m.largest_loss = largest_loss;
    m.avg_holding_bars = finite(avg_holding_bars);
    m.total_commission = finite(total_commission);
    m.total_slippage = finite(total_slippage);
    m.realized_pnl = finite(realized_pnl);
    m.benchmark_return = benchmark_return;
    m.alpha = alpha;
    m.beta = beta;
    m.correlation = correlation;
    m.risk_free_rate = config.risk_free_rate;

    // --- Metrik AmiBroker (T4.1) ---
    // Regresi linear ekuitas terhadap indeks bar: slope & standard error residual.
    let (slope, se) = linear_regression(&curve.iter().map(|p| p.equity).collect::<Vec<_>>());
    m.standard_error = se.filter(|x| x.is_finite() && *x > 0.0);
    m.k_ratio = match (slope, se) {
        (Some(s), Some(e)) if e > 1e-12 => opt(s / e),
        _ => None,
    };
    let dd_pct_sq: Vec<f64> = curve.iter().map(|p| (p.drawdown * 100.0).powi(2)).collect();
    let ulcer = if dd_pct_sq.is_empty() {
        0.0
    } else {
        (dd_pct_sq.iter().sum::<f64>() / dd_pct_sq.len() as f64).sqrt()
    };
    m.ulcer_index = opt(ulcer);
    m.ulcer_performance_index = if ulcer > 1e-12 {
        opt((cagr - config.risk_free_rate) / (ulcer / 100.0))
    } else {
        None
    };
    m.risk_reward_ratio = match (avg_win, avg_loss) {
        (Some(w), Some(l)) if l.abs() > 1e-12 => opt(w / l.abs()),
        _ => None,
    };
    m.payoff_ratio = m.risk_reward_ratio;
    m.avg_win_loss_ratio = m.risk_reward_ratio;
    m.risk_adjusted_return = if exposure > 1e-12 { opt(cagr / exposure) } else { None };
    let net_ret = if initial > 0.0 {
        (realized_pnl - total_commission - total_slippage) / initial
    } else {
        0.0
    };
    m.net_risk_adjusted_return = if exposure > 1e-12 { opt(net_ret / exposure) } else { None };
    let max_dd_abs = max_drawdown * initial;
    m.recovery_factor = if max_dd_abs > 1e-12 {
        opt(realized_pnl / max_dd_abs)
    } else {
        None
    };
    m.expectancy_pct = if initial > 0.0 { opt(expectancy / initial) } else { None };
    // Sharpe of trades: mean/std PnL trade * sqrt(252 / avg_bars_per_trade).
    let pnls: Vec<f64> = trades.iter().map(|t| t.pnl).collect();
    let mean_p = mean(&pnls);
    let sd_p = var(&pnls, mean_p).sqrt();
    m.sharpe_of_trades = if sd_p > 1e-12 && avg_holding_bars > 0.0 {
        opt(mean_p / sd_p * (TRADING_DAYS / avg_holding_bars).sqrt())
    } else {
        None
    };
    m.max_trade_drawdown = trades.iter().map(|t| t.pnl).fold(None, |a, b| {
        Some(a.map_or(b.min(0.0), |x: f64| x.min(b).min(0.0)))
    }).map(|x| x.abs());
    // Consecutive wins/losses.
    let (mut cw, mut cl, mut mw, mut ml) = (0usize, 0usize, 0usize, 0usize);
    for t in trades {
        if t.pnl > 0.0 {
            cw += 1;
            cl = 0;
            mw = mw.max(cw);
        } else if t.pnl < 0.0 {
            cl += 1;
            cw = 0;
            ml = ml.max(cl);
        } else {
            cw = 0;
            cl = 0;
        }
    }
    m.max_consecutive_wins = mw;
    m.max_consecutive_losses = ml;
    if let Some(best) = trades.iter().max_by(|a, b| a.pnl.total_cmp(&b.pnl)) {
        m.bars_in_largest_win = best.bars_held;
    }
    if let Some(worst) = trades.iter().min_by(|a, b| a.pnl.total_cmp(&b.pnl)) {
        m.bars_in_largest_loss = worst.bars_held;
    }
    m
}

/// Regresi linear y = a + b*x dengan x = 0..n-1. Mengembalikan (slope, standard_error_residual).
fn linear_regression(ys: &[f64]) -> (Option<f64>, Option<f64>) {
    let n = ys.len();
    if n < 2 {
        return (None, None);
    }
    let xs: Vec<f64> = (0..n).map(|i| i as f64).collect();
    let mx = mean(&xs);
    let my = mean(ys);
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for i in 0..n {
        sxx += (xs[i] - mx) * (xs[i] - mx);
        sxy += (xs[i] - mx) * (ys[i] - my);
    }
    if sxx <= 1e-18 {
        return (None, None);
    }
    let slope = sxy / sxx;
    let intercept = my - slope * mx;
    let sse: f64 = (0..n)
        .map(|i| {
            let r = ys[i] - (intercept + slope * xs[i]);
            r * r
        })
        .sum();
    let se = if n > 2 { (sse / (n as f64 - 2.0)).sqrt() } else { 0.0 };
    (opt(slope), opt(se))
}

/// Hitung metrik All + Long + Short. Metrik Long/Short memakai kurva ekuitas
/// yang sama dengan trade yang difilter berdasarkan sisi.
pub fn compute_split_metrics(
    curve: &[EquityPoint],
    trades: &[Trade],
    config: &BacktestConfig,
    benchmark: Option<&BarSeries>,
    total_commission: f64,
    total_slippage: f64,
) -> SplitMetrics {
    let all = compute_metrics(curve, trades, config, benchmark, total_commission, total_slippage);
    let long_trades: Vec<Trade> = trades.iter().filter(|t| t.side == "long").cloned().collect();
    let short_trades: Vec<Trade> = trades.iter().filter(|t| t.side == "short").cloned().collect();
    let lc: f64 = long_trades.iter().map(|t| t.commission).sum();
    let sc: f64 = short_trades.iter().map(|t| t.commission).sum();
    let long = compute_metrics(curve, &long_trades, config, benchmark, lc, 0.0);
    let short = compute_metrics(curve, &short_trades, config, benchmark, sc, 0.0);
    SplitMetrics { all, long, short }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ab_core::time;

    fn curve_from(equities: &[f64], positions: &[f64]) -> Vec<EquityPoint> {
        let start = time::parse_date_ms("2020-01-01").unwrap();
        let mut peak = f64::NEG_INFINITY;
        equities
            .iter()
            .enumerate()
            .map(|(i, e)| {
                if *e > peak {
                    peak = *e;
                }
                EquityPoint {
                    ts: start + i as i64 * 86_400_000,
                    equity: *e,
                    drawdown: if peak > 0.0 { (*e / peak - 1.0).min(0.0) } else { 0.0 },
                    cash: *e,
                    position: positions.get(i).copied().unwrap_or(0.0),
                    close: 1.0,
                    benchmark: None,
                }
            })
            .collect()
    }

    fn trade(pnl: f64, bars: usize, side: &str) -> Trade {
        Trade {
            id: 1,
            side: side.into(),
            qty: 1.0,
            entry_ts: 0,
            exit_ts: 0,
            entry_price: 100.0,
            exit_price: 100.0,
            pnl,
            pnl_pct: pnl / 100.0,
            commission: 0.0,
            slippage: 0.0,
            bars_held: bars,
            exit_reason: "signal".into(),
            exit_reason_code: 1,
            symbol: None,
            leg_index: None,
            leg_count: None,
            avg_entry_price: None,
        }
    }

    fn cfg() -> BacktestConfig {
        BacktestConfig {
            initial_cash: 100.0,
            benchmark: None,
            ..Default::default()
        }
    }

    #[test]
    fn ulcer_index_known_curve() {
        let curve = curve_from(&[100.0, 90.0, 100.0], &[0.0, 0.0, 0.0]);
        let m = compute_metrics(&curve, &[], &cfg(), None, 0.0, 0.0);
        // dd_pct = 0, -10, 0 -> sqrt(100/3)
        let expected = (100.0f64 / 3.0).sqrt();
        assert!((m.ulcer_index.unwrap() - expected).abs() < 1e-6);
    }

    #[test]
    fn k_ratio_and_standard_error_known_curve() {
        let curve = curve_from(&[100.0, 110.0, 105.0, 120.0], &[0.0; 4]);
        let m = compute_metrics(&curve, &[], &cfg(), None, 0.0, 0.0);
        // slope = 5.5, se = sqrt(33.75), k = 5.5 / se
        let se = 33.75f64.sqrt();
        assert!((m.standard_error.unwrap() - se).abs() < 1e-6);
        assert!((m.k_ratio.unwrap() - 5.5 / se).abs() < 1e-6);
    }

    #[test]
    fn consecutive_wins_losses_and_largest_trade_bars() {
        let curve = curve_from(&[100.0, 110.0], &[0.0, 0.0]);
        let trades = vec![
            trade(10.0, 2, "long"),
            trade(20.0, 5, "long"),
            trade(-5.0, 1, "long"),
            trade(-10.0, 3, "long"),
            trade(5.0, 4, "long"),
        ];
        let m = compute_metrics(&curve, &trades, &cfg(), None, 0.0, 0.0);
        assert_eq!(m.max_consecutive_wins, 2);
        assert_eq!(m.max_consecutive_losses, 2);
        assert_eq!(m.bars_in_largest_win, 5);
        assert_eq!(m.bars_in_largest_loss, 3);
        assert!((m.max_trade_drawdown.unwrap() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn split_metrics_all_long_short() {
        let curve = curve_from(&[100.0, 110.0], &[1.0, 0.0]);
        let trades = vec![trade(10.0, 1, "long"), trade(-5.0, 1, "short")];
        let s = compute_split_metrics(&curve, &trades, &cfg(), None, 0.0, 0.0);
        assert_eq!(s.all.trades, 2);
        assert_eq!(s.long.trades, 1);
        assert_eq!(s.short.trades, 1);
        assert!((s.long.realized_pnl - 10.0).abs() < 1e-9);
        assert!((s.short.realized_pnl + 5.0).abs() < 1e-9);
    }

    #[test]
    fn risk_reward_payoff_recovery_expectancy() {
        let curve = curve_from(&[100.0, 90.0, 110.0], &[0.0; 3]);
        let trades = vec![
            trade(10.0, 1, "long"),
            trade(20.0, 1, "long"),
            trade(-5.0, 1, "long"),
            trade(-10.0, 1, "long"),
        ];
        let m = compute_metrics(&curve, &trades, &cfg(), None, 0.0, 0.0);
        // avg win 15, avg loss -7.5 -> ratio 2
        assert!((m.risk_reward_ratio.unwrap() - 2.0).abs() < 1e-9);
        assert!((m.payoff_ratio.unwrap() - 2.0).abs() < 1e-9);
        assert!((m.avg_win_loss_ratio.unwrap() - 2.0).abs() < 1e-9);
        // realized 15, max dd 10% of 100 = 10 -> recovery 1.5
        assert!((m.recovery_factor.unwrap() - 1.5).abs() < 1e-9);
        // expectancy 15/4 = 3.75 -> 3.75% of initial 100
        assert!((m.expectancy_pct.unwrap() - 0.0375).abs() < 1e-9);
    }

    #[test]
    fn sharpe_of_trades_known_numbers() {
        let curve = curve_from(&[100.0, 110.0], &[0.0, 0.0]);
        let trades = vec![
            trade(10.0, 2, "long"),
            trade(20.0, 5, "long"),
            trade(-5.0, 1, "long"),
            trade(-10.0, 3, "long"),
            trade(5.0, 4, "long"),
        ];
        let m = compute_metrics(&curve, &trades, &cfg(), None, 0.0, 0.0);
        // mean 4, sd sqrt(114), avg bars 3 -> 4/sqrt(114)*sqrt(252/3)
        let expected = 4.0 / 114.0f64.sqrt() * (252.0f64 / 3.0).sqrt();
        assert!((m.sharpe_of_trades.unwrap() - expected).abs() < 1e-6);
    }

    #[test]
    fn risk_adjusted_and_net_adjusted_return() {
        let curve = curve_from(&[100.0, 110.0, 115.0, 120.0], &[1.0, 1.0, 0.0, 0.0]);
        let trades = vec![trade(10.0, 1, "long")];
        let m = compute_metrics(&curve, &trades, &cfg(), None, 2.0, 1.0);
        // exposure 0.5
        assert!((m.exposure - 0.5).abs() < 1e-9);
        assert!((m.risk_adjusted_return.unwrap() - m.cagr / 0.5).abs() < 1e-9);
        // net = (10 - 2 - 1)/100 / 0.5 = 0.14
        assert!((m.net_risk_adjusted_return.unwrap() - 0.14).abs() < 1e-9);
    }

    #[test]
    fn ulcer_performance_index_uses_risk_free_rate() {
        let curve = curve_from(&[100.0, 90.0, 100.0], &[0.0; 3]);
        let mut c = cfg();
        c.risk_free_rate = 0.05;
        let m = compute_metrics(&curve, &[], &c, None, 0.0, 0.0);
        let ui = (100.0f64 / 3.0).sqrt();
        let expected = (m.cagr - 0.05) / (ui / 100.0);
        assert!((m.ulcer_performance_index.unwrap() - expected).abs() < 1e-6);
    }
}
