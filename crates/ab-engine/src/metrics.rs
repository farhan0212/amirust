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
    m
}