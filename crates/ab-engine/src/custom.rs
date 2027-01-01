//! Custom Backtester Interface (G11): host objek Backtester/Trade/OpenPos/Signal/Stats.
//! Single-symbol memakai mesin per-bar yang sama dengan engine default (copy loop
//! yang sama) sehingga script default identik; portofolio memakai mask bar pada
//! engine portofolio default.

use super::*;
use ab_core::{BarSeries, StrategySelection};
use ab_strategy::{SymbolCandidate, backtester::{
    BacktesterHost, OpenPosView, SignalView, StatsView, TradeView,
}};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(crate) struct MetricAcc {
    combine: f64,
    sum: f64,
    count: usize,
    max: f64,
    min: f64,
    last: f64,
}

impl MetricAcc {
    fn new(combine: f64) -> Self {
        Self {
            combine,
            sum: 0.0,
            count: 0,
            max: f64::NEG_INFINITY,
            min: f64::INFINITY,
            last: f64::NAN,
        }
    }
    fn push(&mut self, v: f64, combine: f64) {
        if v.is_nan() {
            return;
        }
        self.combine = combine;
        self.sum += v;
        self.count += 1;
        if v > self.max {
            self.max = v;
        }
        if v < self.min {
            self.min = v;
        }
        self.last = v;
    }
    fn value(&self) -> Option<f64> {
        if self.count == 0 {
            return None;
        }
        match self.combine.round() as i64 {
            1 => Some(self.max),
            2 => Some(self.min),
            3 => Some(self.sum / self.count as f64),
            4 => Some(self.last),
            _ => Some(self.sum),
        }
    }
}

fn merge_metric(acc: &mut BTreeMap<String, MetricAcc>, name: &str, value: f64, combine: f64) {
    let e = acc
        .entry(name.to_string())
        .or_insert_with(|| MetricAcc::new(combine));
    e.push(value, combine);
}

fn finalize_metrics(acc: &BTreeMap<String, MetricAcc>) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for (k, v) in acc {
        if let Some(x) = v.value() {
            out.insert(k.clone(), x);
        }
    }
    out
}

pub fn uses_custom_backtest(strategy: &StrategySelection) -> bool {
    ab_strategy::selection_uses_custom_backtest(strategy)
}

pub fn uses_custom_portfolio(strategy: &StrategySelection) -> bool {
    ab_strategy::selection_uses_custom_portfolio(strategy)
}

// ---------------------------------------------------------------------------
// Single-symbol host
// ---------------------------------------------------------------------------

pub struct SingleCustomHost {
    pub symbol: String,
    pub bars: Vec<Bar>,
    pub sig: SignalSet,
    pub directive_cfg: BacktestConfig,
    pub directive_inst: Instrument,
    pub strategy: StrategySelection,
    pub data_source: Option<String>,
    pub adjusted: bool,
    pub benchmark: Option<BarSeries>,
    pub warnings: Vec<String>,
    pub(crate) sim: Sim,
    pub(crate) eff_cfg: BacktestConfig,
    pub(crate) eff_inst: Instrument,
    pub(crate) schedule: Vec<Vec<Pending>>,
    pub(crate) active_orders: Vec<Pending>,
    pub(crate) book: Option<RatchetBook>,
    pub reentry_blocked_until: usize,
    pub price_at_open: bool,
    pub delays: [usize; 4],
    pub allow_position_shrinking: bool,
    pub oc: OrderExecutionConfig,
    pub processed: Vec<bool>,
    pub equity_points: Vec<Option<EquityPoint>>,
    pub current_bar: usize,
    pub done: bool,
    pub final_result: Option<BacktestResult>,
    pub(crate) metrics: BTreeMap<String, MetricAcc>,
}

impl SingleCustomHost {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        symbol: &str,
        instrument: &Instrument,
        bars: &[Bar],
        sig: SignalSet,
        strategy: &StrategySelection,
        config: &BacktestConfig,
        data_source: Option<String>,
        adjusted: bool,
        benchmark: Option<BarSeries>,
        warnings: Vec<String>,
    ) -> Self {
        let n = bars.len();
        let mut eff_cfg = config.clone();
        let mut eff_inst = instrument.clone();
        if let Some(eq) = sig.directives.initial_equity {
            eff_cfg.initial_cash = eq;
        }
        if let Some(lot) = sig.directives.round_lot_size {
            eff_inst.lot_size = lot;
        }
        let delays: [usize; 4] = match sig.directives.trade_delays {
            Some(d) => d,
            None => match eff_cfg.execution {
                ab_core::ExecutionTiming::SameClose => [0, 0, 0, 0],
                _ => [1, 1, 1, 1],
            },
        };
        let price_at_open = matches!(eff_cfg.execution, ab_core::ExecutionTiming::NextOpen);
        let allow_position_shrinking = sig.directives.allow_position_shrinking.unwrap_or(true);
        let oc = resolve_order_config(&sig, &eff_cfg);
        let sim = Sim {
            cfg: eff_cfg.clone(),
            inst: eff_inst.clone(),
            cash: eff_cfg.initial_cash,
            position_qty: 0.0,
            open: None,
            trades: Vec::new(),
            total_commission: 0.0,
            total_slippage: 0.0,
            allow_position_shrinking,
            max_traded_pct: sig.directives.max_traded_pct,
            max_traded_hits: 0,
            settlement_delay_days: sig.directives.settlement_delay_days,
            unsettled_cash: Vec::new(),
            early_exit_bars: sig.directives.early_exit_bars,
            early_exit_days: sig.directives.early_exit_days,
            early_exit_fee_pct: sig.directives.early_exit_fee_pct,
            futures_mode: sig.directives.futures_mode,
            account_margin: sig.directives.account_margin,
            margin_deposit: sig.directives.margin_deposit,
            point_value: sig.directives.point_value,
            tick_size: sig.directives.tick_size,
            min_shares: sig.directives.min_shares,
            min_pos_value: sig.directives.min_pos_value,
            interest_rate_pct: sig.directives.interest_rate_pct,
            commission_mode: sig.directives.commission_mode,
            interest_earned: 0.0,
            interest_charged: 0.0,
            orders: Vec::new(),
        };
        Self {
            symbol: symbol.to_string(),
            bars: bars.to_vec(),
            sig,
            directive_cfg: eff_cfg.clone(),
            directive_inst: eff_inst.clone(),
            strategy: strategy.clone(),
            data_source,
            adjusted,
            benchmark,
            warnings,
            sim,
            eff_cfg,
            eff_inst,
            schedule: (0..n).map(|_| Vec::new()).collect(),
            active_orders: Vec::new(),
            book: None,
            reentry_blocked_until: 0,
            price_at_open,
            delays,
            allow_position_shrinking,
            oc,
            processed: vec![false; n],
            equity_points: vec![None; n],
            current_bar: 0,
            done: false,
            final_result: None,
            metrics: BTreeMap::new(),
        }
    }

    /// Satu langkah bar penuh, identik dengan loop `run_backtest` default.
    fn step_bar(&mut self, t: usize) {
        let n = self.bars.len();
        if t >= n || self.processed[t] {
            return;
        }
        self.processed[t] = true;
        self.current_bar = t;
        let bar = self.bars[t];
        let eff_cfg_initial = self.eff_cfg.initial_cash;
        if self.sim.interest_rate_pct > 0.0 {
            let daily = self.sim.interest_rate_pct / 100.0 / 252.0;
            let earned = eff_cfg_initial.max(0.0) * daily;
            self.sim.interest_earned += earned;
            self.sim.cash += earned;
            if self.sim.futures_mode && self.sim.account_margin < 100.0 && !self.sim.is_flat() {
                let notional = self.sim.position_qty.abs() * bar.close * self.sim.point_value;
                let eq = self.sim.equity_at(bar.close);
                let loan = (notional - eq).max(0.0);
                let charged = loan * daily;
                self.sim.interest_charged += charged;
                self.sim.cash -= charged;
            }
        }
        self.sim.settle_cash(bar.ts);
        // A. Eksekusi order jatuh tempo/pending.
        let due = std::mem::take(&mut self.schedule[t]);
        self.active_orders.extend(due);
        let mut still_active: Vec<Pending> = Vec::new();
        for p in self.active_orders.drain(..) {
            if p.target > t {
                still_active.push(p);
                continue;
            }
            let is_close = matches!(p.kind, PendingKind::CloseLong | PendingKind::CloseShort);
            let same_bar = self.sim.open.as_ref().map(|op| op.entry_index == t).unwrap_or(false);
            if is_close && !self.sig.directives.allow_same_bar_exit && same_bar {
                if let Some(id) = p.order_id {
                    finish_order(&mut self.sim, id, OrderState::Cancelled, "same_bar_exit_diblokir");
                }
                continue;
            }
            if let Some(rest) = process_order(
                &mut self.sim, p, &self.sig, &self.oc, &bar, t, self.price_at_open,
                p.stop_reason.is_some(),
            ) {
                still_active.push(rest);
            }
        }
        self.active_orders = still_active;
        ensure_book(&self.sig, &mut self.book, self.sim.open.as_ref());

        // A2. Stop intraday.
        if let Some(op) = self.sim.open.clone() {
            let hold_block = hold_blocks_exit(&self.sig, &op, t, bar.ts);
            let same_bar = op.entry_index == t;
            let allow_exit_now = !hold_block && (self.sig.directives.allow_same_bar_exit || !same_bar);
            if allow_exit_now {
                if let Some(hit) = evaluate_stops(&self.sig, &op, self.book.as_ref(), &self.bars, t) {
                    if hit.defer_next_open {
                        let target = t + 1;
                        if target < n {
                            let kind = if op.side == Side::Buy { PendingKind::CloseLong } else { PendingKind::CloseShort };
                            let p = make_pending(
                                &mut self.sim, &self.sig, &self.oc, kind, None, None, Some(hit.reason),
                                t, target, bar.ts, None,
                            );
                            self.schedule[target].push(p);
                        } else {
                            let base = if hit.fill_price.is_finite() && hit.fill_price > 0.0 { hit.fill_price } else { bar.close };
                            self.sim.close_position(base, bar.ts, t, hit.reason);
                            ensure_book(&self.sig, &mut self.book, self.sim.open.as_ref());
                        }
                    } else if hit.fill_price.is_finite() && hit.fill_price > 0.0 {
                        self.sim.close_position(hit.fill_price, bar.ts, t, hit.reason);
                        ensure_book(&self.sig, &mut self.book, self.sim.open.as_ref());
                    }
                    if hit.reentry_delay > 0 {
                        self.reentry_blocked_until = self.reentry_blocked_until.max(t + hit.reentry_delay + 1);
                    } else {
                        let _ = &hit.code;
                    }
                }
            }
        }

        // B. Sinyal pada close bar t.
        if let Some(kind) = decide(&self.sig, t, self.sim.position_qty) {
            let blocked_entry = kind.is_open() && t < self.reentry_blocked_until;
            let blocked_hold = if !kind.is_open() {
                self.sim.open.as_ref().map(|op| hold_blocks_exit(&self.sig, op, t, bar.ts)).unwrap_or(false)
            } else { false };
            let blocked_same_bar = if !kind.is_open() {
                !self.sig.directives.allow_same_bar_exit && self.sim.open.as_ref().map(|op| op.entry_index == t).unwrap_or(false)
            } else { false };
            if !blocked_entry && !blocked_hold && !blocked_same_bar {
                let (pct, amt) = hint_at(&self.sig, t);
                let delay = self.delays[delay_index(kind)];
                if delay == 0 {
                    let skip_last = t + 1 >= n && self.eff_cfg.close_at_end && kind.is_open();
                    if !skip_last {
                        let p = make_pending(
                            &mut self.sim, &self.sig, &self.oc, kind, pct, amt, None, t, t, bar.ts, None,
                        );
                        if let Some(rest) = process_order(&mut self.sim, p, &self.sig, &self.oc, &bar, t, false, false) {
                            self.active_orders.push(rest);
                        }
                        ensure_book(&self.sig, &mut self.book, self.sim.open.as_ref());
                    }
                } else {
                    let target = t + delay;
                    if target < n {
                        let p = make_pending(
                            &mut self.sim, &self.sig, &self.oc, kind, pct, amt, None, t, target, bar.ts, None,
                        );
                        self.schedule[target].push(p);
                    }
                }
            }
        }
        ensure_book(&self.sig, &mut self.book, self.sim.open.as_ref());
        if let Some(b) = self.book.as_mut() {
            let hold = self.sim.open.as_ref().map(|op| hold_blocks_exit(&self.sig, op, t, bar.ts)).unwrap_or(false);
            if !hold {
                advance_ratchet(&self.sig, b, &self.bars, t);
            }
        }
        if !self.sim.is_flat() && !self.sig.directives.disable_ruin_stop {
            let eq_now = self.sim.equity_at(bar.close);
            if eq_now <= 0.0 {
                let base = if bar.close.is_finite() && bar.close > 0.0 { bar.close } else { 0.0 };
                if base > 0.0 {
                    self.sim.close_position(base, bar.ts, t, "ruin");
                    ensure_book(&self.sig, &mut self.book, self.sim.open.as_ref());
                }
            }
        }
        if t + 1 == n && self.eff_cfg.close_at_end && !self.sim.is_flat() {
            let base = bar.close;
            if base.is_finite() && base > 0.0 {
                self.sim.close_position(base, bar.ts, t, "end_of_data");
                ensure_book(&self.sig, &mut self.book, self.sim.open.as_ref());
            }
        }
        self.mark_equity(t);
    }

    fn mark_equity(&mut self, t: usize) {
        let bar = self.bars[t];
        let unsettled: f64 = self.sim.unsettled_cash.iter().map(|(_, a)| *a).sum();
        let equity = self.sim.equity_at(bar.close) + unsettled;
        self.equity_points[t] = Some(EquityPoint {
            ts: bar.ts,
            equity: finite(equity),
            drawdown: 0.0,
            cash: finite(self.sim.cash + unsettled),
            position: finite(self.sim.position_qty),
            close: bar.close,
            benchmark: None,
        });
    }

    fn finalize(&mut self) {
        if self.done {
            return;
        }
        let n = self.bars.len();
        for t in 0..n {
            if self.equity_points[t].is_none() {
                selfmark_fill(self, t);
            }
        }
        let mut equity_curve: Vec<EquityPoint> = self
            .equity_points
            .iter()
            .filter_map(|p| p.clone())
            .collect();
        let eff_cfg = &self.eff_cfg;
        // Benchmark alignment.
        let bench_symbol = self.benchmark.as_ref().map(|b| b.symbol.clone());
        let bench_hash = self.benchmark.as_ref().map(|b| b.content_hash());
        if let Some(bench) = &self.benchmark {
            if !bench.bars.is_empty() && !equity_curve.is_empty() {
                let mut idx = 0usize;
                let mut last: Option<f64> = None;
                let first_ts = equity_curve[0].ts;
                while idx < bench.bars.len() && bench.bars[idx].ts <= first_ts {
                    if bench.bars[idx].close.is_finite() {
                        last = Some(bench.bars[idx].close);
                    }
                    idx += 1;
                }
                let base = last;
                for p in equity_curve.iter_mut() {
                    while idx < bench.bars.len() && bench.bars[idx].ts <= p.ts {
                        if bench.bars[idx].close.is_finite() {
                            last = Some(bench.bars[idx].close);
                        }
                        idx += 1;
                    }
                    if let (Some(b), Some(l)) = (base, last) {
                        if b > 0.0 {
                            p.benchmark = Some(eff_cfg.initial_cash * l / b);
                        }
                    }
                }
            }
        }
        let mut peak = f64::NEG_INFINITY;
        for p in equity_curve.iter_mut() {
            if p.equity > peak {
                peak = p.equity;
            }
            p.drawdown = if peak > 0.0 { finite((p.equity / peak - 1.0).min(0.0)) } else { 0.0 };
        }
        let monthly_returns = compute_monthly(&equity_curve, eff_cfg.initial_cash);
        let yearly_returns = compute_yearly(&equity_curve, eff_cfg.initial_cash);
        let mut metrics = metrics::compute_metrics(
            &equity_curve,
            &self.sim.trades,
            eff_cfg,
            self.benchmark.as_ref(),
            self.sim.total_commission,
            self.sim.total_slippage,
        );
        metrics.interest_earned = finite(self.sim.interest_earned);
        metrics.interest_charged = finite(self.sim.interest_charged);
        let split_metrics = Some(metrics::compute_split_metrics(
            &equity_curve,
            &self.sim.trades,
            eff_cfg,
            self.benchmark.as_ref(),
            self.sim.total_commission,
            self.sim.total_slippage,
        ));
        let overlays: Vec<OverlaySeries> = self
            .sig
            .series
            .iter()
            .map(|(name, vals)| OverlaySeries {
                name: name.clone(),
                values: (0..n)
                    .map(|i| vals.get(i).copied().filter(|x| x.is_finite()))
                    .collect(),
            })
            .collect();
        let series_meta = BarSeries::new(self.symbol.clone(), self.adjusted, self.bars.clone());
        let bars_hash = series_meta.content_hash();
        let mut manifest = RunManifest {
            id: String::new(),
            created_at: time::now_ms(),
            engine_version: ENGINE_VERSION.into(),
            app_version: APP_VERSION.into(),
            symbol: self.symbol.clone(),
            instrument: self.eff_inst.clone(),
            bars_hash,
            bars_count: n,
            start_ts: self.bars[0].ts,
            end_ts: self.bars[n - 1].ts,
            adjusted: self.adjusted,
            data_source: self.data_source.clone(),
            strategy: self.strategy.clone(),
            config: eff_cfg.clone(),
            benchmark_symbol: bench_symbol,
            benchmark_hash: bench_hash,
            warnings: self.warnings.clone(),
        };
        manifest.id = manifest.compute_id();
        self.final_result = Some(BacktestResult {
            manifest,
            metrics,
            equity_curve,
            trades: self.sim.trades.clone(),
            monthly_returns,
            yearly_returns,
            overlays,
            symbol_stats: Vec::new(),
            max_traded_hits: self.sim.max_traded_hits,
            interest_earned: finite(self.sim.interest_earned),
            interest_charged: finite(self.sim.interest_charged),
            split_metrics,
            orders: self.sim.orders.clone(),
            custom_metrics: finalize_metrics(&self.metrics),
        });
        self.done = true;
    }

    pub fn take_result(&mut self) -> Option<BacktestResult> {
        self.finalize();
        let mut r = self.final_result.clone()?;
        r.custom_metrics = finalize_metrics(&self.metrics);
        Some(r)
    }

    fn current_ts(&self) -> (i64, usize, usize) {
        let idx = self.current_bar.min(self.bars.len().saturating_sub(1));
        (self.bars.get(idx).map(|b| b.ts).unwrap_or(0), idx, self.bars.len())
    }

    fn check_symbol(&self, symbol: &str) -> bool {
        let s = symbol.trim();
        s.is_empty()
            || s.eq_ignore_ascii_case(&self.symbol)
            || s.eq_ignore_ascii_case(&self.symbol.trim_start_matches('~'))
    }
}

fn selfmark_fill(host: &mut SingleCustomHost, t: usize) {
    host.mark_equity(t);
}

impl BacktesterHost for SingleCustomHost {
    fn pre_process(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn process_trade_signals(&mut self, bar: usize) -> Result<(), String> {
        if self.done {
            return Err("backtest sudah PostProcess".into());
        }
        let n = self.bars.len();
        if bar >= n {
            return Err(format!("ProcessTradeSignals: bar {bar} di luar jangkauan (BarCount={n})"));
        }
        if self.processed[bar] {
            return Ok(());
        }
        self.step_bar(bar);
        Ok(())
    }
    fn handle_stops(&mut self) -> Result<(), String> {
        // Stops dievaluasi di dalam ProcessTradeSignals(bar) agar idempoten/identik default.
        Ok(())
    }
    fn post_process(&mut self) -> Result<(), String> {
        self.finalize();
        Ok(())
    }
    fn cash(&self) -> f64 {
        let unsettled: f64 = self.sim.unsettled_cash.iter().map(|(_, a)| *a).sum();
        self.sim.cash + unsettled
    }
    fn equity(&self) -> f64 {
        if let Some(r) = &self.final_result {
            return r.metrics.final_equity;
        }
        let idx = self.current_bar.min(self.bars.len().saturating_sub(1));
        self.bars.get(idx).map(|b| self.sim.equity_at(b.close)).unwrap_or(self.sim.cash)
    }
    fn initial_equity(&self) -> f64 {
        self.eff_cfg.initial_cash
    }
    fn position_count(&self) -> usize {
        if self.sim.is_flat() { 0 } else { 1 }
    }
    fn long_count(&self) -> usize {
        self.sim.open.as_ref().map(|o| o.side == Side::Buy).unwrap_or(false) as usize
    }
    fn short_count(&self) -> usize {
        self.sim.open.as_ref().map(|o| o.side == Side::Sell).unwrap_or(false) as usize
    }
    fn bars(&self) -> usize {
        self.bars.len()
    }
    fn symbols(&self) -> Vec<String> {
        vec![self.symbol.clone()]
    }
    fn symbol(&self) -> String {
        self.symbol.clone()
    }
    fn trades(&self) -> Vec<TradeView> {
        let list = if let Some(r) = &self.final_result {
            r.trades.clone()
        } else {
            self.sim.trades.clone()
        };
        list.iter()
            .map(|t| TradeView {
                symbol: t.symbol.clone().unwrap_or_else(|| self.symbol.clone()),
                entry_price: t.entry_price,
                exit_price: t.exit_price,
                entry_time: t.entry_ts,
                exit_time: t.exit_ts,
                shares: t.qty,
                pnl: t.pnl,
                commission: t.commission,
                bars_in_trade: t.bars_held,
                is_long: t.side == "long",
                is_open: false,
                reason: t.exit_reason.clone(),
                leg_index: t.leg_index.unwrap_or(1),
            })
            .collect()
    }
    fn open_positions(&self) -> Vec<OpenPosView> {
        if let Some(op) = &self.sim.open {
            let idx = self.current_bar.min(self.bars.len().saturating_sub(1));
            let px = self.bars.get(idx).map(|b| b.close).unwrap_or(op.entry_price);
            let pnl = if op.side == Side::Buy {
                (px - op.entry_price) * op.qty
            } else {
                (op.entry_price - px) * op.qty
            };
            vec![OpenPosView {
                symbol: self.symbol.clone(),
                shares: op.qty,
                price: px,
                entry_price: op.entry_price,
                pnl,
                is_long: op.side == Side::Buy,
            }]
        } else {
            Vec::new()
        }
    }
    fn signals(&self) -> Vec<SignalView> {
        let mut out = Vec::new();
        for i in 0..self.bars.len() {
            let is_buy = self.sig.entry_long.get(i).copied().unwrap_or(false);
            let is_sell = self.sig.exit_long.get(i).copied().unwrap_or(false);
            let is_short = self.sig.entry_short.get(i).copied().unwrap_or(false);
            let is_cover = self.sig.exit_short.get(i).copied().unwrap_or(false);
            if is_buy || is_sell || is_short || is_cover {
                let (pct, amt) = hint_at(&self.sig, i);
                out.push(SignalView {
                    symbol: self.symbol.clone(),
                    bar: i,
                    is_buy,
                    is_sell,
                    is_short,
                    is_cover,
                    price: self.bars[i].close,
                    score: self.sig.position_score(),
                    position_size: amt.or(pct.map(|p| p / 100.0)).unwrap_or(0.0),
                });
            }
        }
        out
    }
    fn stats(&self) -> StatsView {
        if let Some(r) = &self.final_result {
            let m = &r.metrics;
            return StatsView {
                net_profit: m.realized_pnl,
                car: m.cagr,
                max_drawdown: m.max_drawdown,
                sharpe: m.sharpe.unwrap_or(0.0),
                num_trades: m.trades,
                win_rate: m.win_rate,
                profit_factor: m.profit_factor.unwrap_or(0.0),
                total_return: m.total_return,
                cagr: m.cagr,
                final_equity: m.final_equity,
                initial_equity: m.initial_equity,
                commission: m.total_commission,
                slippage: m.total_slippage,
                exposure: m.exposure,
                ulnar_index: m.ulcer_index.unwrap_or(0.0),
                recovery_factor: m.recovery_factor.unwrap_or(0.0),
                payoff_ratio: m.payoff_ratio.unwrap_or(0.0),
            };
        }
        let eq = self.equity();
        StatsView {
            final_equity: eq,
            net_profit: eq - self.eff_cfg.initial_cash,
            total_return: if self.eff_cfg.initial_cash > 0.0 {
                eq / self.eff_cfg.initial_cash - 1.0
            } else {
                0.0
            },
            initial_equity: self.eff_cfg.initial_cash,
            num_trades: self.sim.trades.len(),
            commission: self.sim.total_commission,
            slippage: self.sim.total_slippage,
            ..Default::default()
        }
    }
    fn enter_trade(&mut self, symbol: &str, price: f64, shares: f64, round_lot: bool) -> Result<f64, String> {
        if !self.check_symbol(symbol) {
            return Ok(0.0);
        }
        let (ts, idx, _) = self.current_ts();
        let lot = if round_lot && self.eff_inst.lot_size > 1 {
            self.eff_inst.lot_size as f64
        } else {
            1.0
        };
        let mut qty = (shares / lot).floor() * lot;
        if qty <= 0.0 {
            return Ok(0.0);
        }
        if let Some(op) = &self.sim.open {
            if op.side != Side::Buy {
                return Ok(0.0);
            }
        }
        if !self.allow_position_shrinking {
            let fill = self.sim.fill_price(Side::Buy, price);
            let fee = self.sim.commission(Side::Buy, fill, qty);
            if !(fill * qty + fee <= self.sim.cash + 1e-6) {
                return Ok(0.0);
            }
        } else {
            loop {
                let fill = self.sim.fill_price(Side::Buy, price);
                let fee = self.sim.commission(Side::Buy, fill, qty);
                if qty > 0.0 && fill * qty + fee <= self.sim.cash + 1e-6 {
                    break;
                }
                if qty <= lot {
                    qty = 0.0;
                    break;
                }
                qty -= lot;
            }
            if qty <= 0.0 {
                return Ok(0.0);
            }
        }
        if self.sim.open_position_qty(PendingKind::OpenLong, price, ts, idx, qty) {
            Ok(qty)
        } else {
            Ok(0.0)
        }
    }
    fn exit_trade(&mut self, symbol: &str, price: f64, shares: f64) -> Result<f64, String> {
        if !self.check_symbol(symbol) {
            return Ok(0.0);
        }
        let (ts, idx, _) = self.current_ts();
        Ok(self.sim.close_position_qty(price, ts, idx, "custom_exit", Some(shares)))
    }
    fn scale_trade(&mut self, symbol: &str, price: f64, shares: f64) -> Result<f64, String> {
        self.enter_trade(symbol, price, shares, false)
    }
    fn cancel_pending_orders(&mut self, symbol: &str) -> Result<usize, String> {
        if !self.check_symbol(symbol) {
            return Ok(0);
        }
        let mut n = 0usize;
        for v in self.schedule.iter_mut() {
            n += v.len();
            v.clear();
        }
        n += self.active_orders.len();
        self.active_orders.clear();
        for id in 0..self.sim.orders.len() {
            if matches!(self.sim.orders[id].state, OrderState::Pending | OrderState::PartiallyFilled) {
                self.sim.orders[id].state = OrderState::Cancelled;
                self.sim.orders[id].reason = "cancelled_custom".into();
            }
        }
        Ok(n)
    }
    fn add_custom_metric(&mut self, name: &str, value: f64, combine: f64) -> Result<(), String> {
        if name.trim().is_empty() {
            return Err("AddCustomMetric: nama metric tidak boleh kosong".into());
        }
        merge_metric(&mut self.metrics, name.trim(), value, combine);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Portfolio host
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum ManualActionKind {
    Enter,
    Exit,
    Scale,
}

#[derive(Clone, Debug)]
struct ManualAction {
    bar: usize,
    kind: ManualActionKind,
    symbol: String,
    price: f64,
    shares: f64,
    round_lot: bool,
}

pub struct PortfolioCustomHost {
    pub symbols: Vec<String>,
    pub series: Vec<BarSeries>,
    pub candidates: Vec<SymbolCandidate>,
    pub instrument: Instrument,
    pub strategy: StrategySelection,
    pub config: BacktestConfig,
    pub data_source: Option<String>,
    pub adjusted: bool,
    pub benchmark: Option<BarSeries>,
    pub warnings: Vec<String>,
    pub merged: Vec<i64>,
    pub script_bars: Vec<Bar>,
    pub processed: Vec<bool>,
    pub current_bar: usize,
    pub done: bool,
    manual: Vec<ManualAction>,
    manual_cash: f64,
    manual_positions: BTreeMap<String, (f64, bool, f64)>, // symbol -> (qty, is_long, entry_price)
    pub final_result: Option<BacktestResult>,
    pub(crate) metrics: BTreeMap<String, MetricAcc>,
}

impl PortfolioCustomHost {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        candidates: Vec<SymbolCandidate>,
        series: &[BarSeries],
        instrument: &Instrument,
        strategy: &StrategySelection,
        config: &BacktestConfig,
        data_source: Option<String>,
        adjusted: bool,
        benchmark: Option<&BarSeries>,
    ) -> Self {
        let mut merged: Vec<i64> = Vec::new();
        for s in series {
            for b in &s.bars {
                if !merged.contains(&b.ts) {
                    merged.push(b.ts);
                }
            }
        }
        merged.sort();
        merged.dedup();
        let first = series.first();
        let script_bars: Vec<Bar> = merged
            .iter()
            .enumerate()
            .map(|(i, ts)| {
                let src = first.and_then(|s| s.bars.get(i));
                Bar {
                    ts: *ts,
                    open: src.map(|b| b.open).unwrap_or(0.0),
                    high: src.map(|b| b.high).unwrap_or(0.0),
                    low: src.map(|b| b.low).unwrap_or(0.0),
                    close: src.map(|b| b.close).unwrap_or(0.0),
                    volume: src.map(|b| b.volume).unwrap_or(0.0),
                }
            })
            .collect();
        let n = merged.len();
        Self {
            symbols: candidates.iter().map(|c| c.symbol.clone()).collect(),
            series: series.to_vec(),
            candidates,
            instrument: instrument.clone(),
            strategy: strategy.clone(),
            config: config.clone(),
            data_source,
            adjusted,
            benchmark: benchmark.cloned(),
            warnings: Vec::new(),
            merged,
            script_bars,
            processed: vec![false; n],
            current_bar: 0,
            done: false,
            manual: Vec::new(),
            manual_cash: config.initial_cash,
            manual_positions: BTreeMap::new(),
            final_result: None,
            metrics: BTreeMap::new(),
        }
    }

    fn ensure_simulated(&mut self) -> Result<(), String> {
        if self.done {
            return Ok(());
        }
        if !self.manual.is_empty() {
            self.simulate_manual()?;
            self.done = true;
            return Ok(());
        }
        let mask = self.processed.clone();
        let res = portfolio::run_backtest_portfolio_masked(
            self.candidates.clone(),
            &self.series,
            &self.instrument,
            &self.strategy,
            &self.config,
            self.data_source.clone(),
            self.adjusted,
            self.benchmark.as_ref(),
            Some(&mask),
        )
        .map_err(|e| e.to_string())?;
        let mut res = res;
        if !self.warnings.is_empty() {
            res.manifest.warnings = self.warnings.clone();
        }
        if let Some(r) = res.manifest.symbol.clone().split(',').next() {
            let _ = r;
        }
        self.final_result = Some(res);
        self.done = true;
        Ok(())
    }

    fn simulate_manual(&mut self) -> Result<(), String> {
        let mut cash = self.config.initial_cash;
        let mut trades: Vec<Trade> = Vec::new();
        let mut total_comm = 0.0;
        let mut total_slip = 0.0;
        let allow_shrink = self.config.portfolio.as_ref().map(|p| p.allow_position_shrinking).unwrap_or(false);
        let inst = self.instrument.clone();
        let mut actions = self.manual.clone();
        actions.sort_by_key(|a| a.bar);
        let closed_pnl: f64 = 0.0;
        let _ = closed_pnl;
        let mut positions: BTreeMap<String, (f64, bool, f64, i64, usize)> = BTreeMap::new();
        let mut trade_id = 0usize;
        // returns over merged bars
        let (mut equity_curve, benchmark_alignment) = (Vec::new(), ());
        let _ = benchmark_alignment;
        let mut action_idx = 0usize;
        for (mi, ts) in self.merged.iter().enumerate() {
            while action_idx < actions.len() && actions[action_idx].bar == mi {
                let a = actions[action_idx].clone();
                action_idx += 1;
                let sym = if a.symbol.trim().is_empty() {
                    self.symbols.first().cloned().unwrap_or_default()
                } else {
                    a.symbol.trim().to_ascii_uppercase()
                };
                let Some(sb) = self
                    .series
                    .iter()
                    .find(|s| s.symbol.eq_ignore_ascii_case(&sym))
                    .and_then(|s| s.bars.iter().position(|b| b.ts == *ts))
                else {
                    continue;
                };
                match a.kind {
                    ManualActionKind::Enter | ManualActionKind::Scale => {
                        let tick = inst.tick_for_price(a.price);
                        let fill = self.config.slippage.adjust(Side::Buy, a.price, tick);
                        let lot = if a.round_lot && inst.lot_size > 1 { inst.lot_size as f64 } else { 1.0 };
                        let mut qty = (a.shares / lot).floor() * lot;
                        if qty <= 0.0 { continue; }
                        let fee = commission_for(&self.config.commission, Side::Buy, fill, qty);
                        let cost = fill * qty + fee;
                        if cost > cash + 1e-6 {
                            if !allow_shrink { continue; }
                            while qty > 0.0 {
                                let fee2 = commission_for(&self.config.commission, Side::Buy, fill, qty);
                                if fill * qty + fee2 <= cash + 1e-6 { break; }
                                qty -= lot;
                            }
                            if qty <= 0.0 { continue; }
                        }
                        let fee = commission_for(&self.config.commission, Side::Buy, fill, qty);
                        cash -= fill * qty + fee;
                        total_comm += fee;
                        total_slip += (fill - a.price).abs() * qty;
                        positions
                            .entry(sym.clone())
                            .and_modify(|p| {
                                let total_qty = p.0 + qty;
                                p.2 = (p.2 * p.0 + fill * qty) / total_qty;
                                p.0 = total_qty;
                            })
                            .or_insert((qty, true, fill, *ts, sb));
                    }
                    ManualActionKind::Exit => {
                        let Some((qty_held, is_long, entry_price, entry_ts, entry_idx)) = positions.get(&sym).cloned() else { continue };
                        let qty = a.shares.min(qty_held);
                        if qty <= 0.0 { continue; }
                        let tick = inst.tick_for_price(a.price);
                        let side = if is_long { Side::Sell } else { Side::Buy };
                        let fill = self.config.slippage.adjust(side, a.price, tick);
                        let fee = commission_for(&self.config.commission, side, fill, qty);
                        let gross = if is_long { (fill - entry_price) * qty } else { (entry_price - fill) * qty };
                        if is_long {
                            cash += fill * qty - fee;
                        } else {
                            cash -= fill * qty + fee;
                        }
                        total_comm += fee;
                        total_slip += (fill - a.price).abs() * qty;
                        trade_id += 1;
                        let pnl = gross - fee;
                        trades.push(Trade {
                            id: trade_id,
                            side: if is_long { "long".into() } else { "short".into() },
                            qty,
                            entry_ts,
                            exit_ts: *ts,
                            entry_price,
                            exit_price: fill,
                            pnl: finite(pnl),
                            pnl_pct: finite(if entry_price * qty > 0.0 { pnl / (entry_price * qty) } else { 0.0 }),
                            commission: finite(fee),
                            slippage: finite((fill - a.price).abs() * qty),
                            bars_held: sb.saturating_sub(entry_idx),
                            exit_reason: "custom_exit".into(),
                            exit_reason_code: 1,
                            symbol: Some(sym.clone()),
                            leg_index: None,
                            leg_count: None,
                            avg_entry_price: None,
                        });
                        if qty >= qty_held - 1e-9 {
                            positions.remove(&sym);
                        } else if let Some(p) = positions.get_mut(&sym) {
                            p.0 -= qty;
                        }
                    }
                }
            }
            // mark equity
            let mut pos_val = 0.0;
            for (sym, (qty, is_long, entry, _, _)) in &positions {
                let px = self
                    .series
                    .iter()
                    .find(|s| s.symbol.eq_ignore_ascii_case(sym))
                    .and_then(|s| s.bars.iter().rev().find(|b| b.ts <= *ts))
                    .map(|b| b.close)
                    .unwrap_or(*entry);
                pos_val += if *is_long { qty * px } else { qty * (2.0 * entry - px) };
            }
            let close = self.script_bars[mi].close;
            equity_curve.push(EquityPoint {
                ts: *ts,
                equity: finite(cash + pos_val),
                drawdown: 0.0,
                cash: finite(cash),
                position: positions.values().map(|p| p.0).sum(),
                close,
                benchmark: None,
            });
        }
        // close remaining positions at last close
        if self.config.close_at_end {
            for (sym, (qty, is_long, entry, entry_ts, entry_idx)) in positions.clone() {
                let px = self
                    .series
                    .iter()
                    .find(|s| s.symbol.eq_ignore_ascii_case(&sym))
                    .and_then(|s| s.bars.last())
                    .map(|b| b.close)
                    .unwrap_or(entry);
                let ts = self.merged.last().copied().unwrap_or(entry_ts);
                let side = if is_long { Side::Sell } else { Side::Buy };
                let fee = commission_for(&self.config.commission, side, px, qty);
                let gross = if is_long { (px - entry) * qty } else { (entry - px) * qty };
                cash += if is_long { px * qty - fee } else { -(px * qty + fee) };
                total_comm += fee;
                trade_id += 1;
                trades.push(Trade {
                    id: trade_id,
                    side: if is_long { "long".into() } else { "short".into() },
                    qty,
                    entry_ts,
                    exit_ts: ts,
                    entry_price: entry,
                    exit_price: px,
                    pnl: finite(gross - fee),
                    pnl_pct: finite(if entry * qty > 0.0 { (gross - fee) / (entry * qty) } else { 0.0 }),
                    commission: finite(fee),
                    slippage: 0.0,
                    bars_held: self.merged.len().saturating_sub(1).saturating_sub(entry_idx),
                    exit_reason: "end_of_data".into(),
                    exit_reason_code: 1,
                    symbol: Some(sym),
                    leg_index: None,
                    leg_count: None,
                    avg_entry_price: None,
                });
            }
            if let Some(last) = equity_curve.last_mut() {
                last.equity = finite(cash);
                last.cash = finite(cash);
                last.position = 0.0;
            }
        }
        let mut peak = f64::NEG_INFINITY;
        for p in equity_curve.iter_mut() {
            if p.equity > peak { peak = p.equity; }
            p.drawdown = if peak > 0.0 { finite((p.equity / peak - 1.0).min(0.0)) } else { 0.0 };
        }
        let monthly_returns = compute_monthly(&equity_curve, self.config.initial_cash);
        let yearly_returns = compute_yearly(&equity_curve, self.config.initial_cash);
        let metrics = metrics::compute_metrics(
            &equity_curve,
            &trades,
            &self.config,
            self.benchmark.as_ref(),
            total_comm,
            total_slip,
        );
        let mut manifest = RunManifest {
            id: String::new(),
            created_at: time::now_ms(),
            engine_version: ENGINE_VERSION.into(),
            app_version: APP_VERSION.into(),
            symbol: self.symbols.join(","),
            instrument: self.instrument.clone(),
            bars_hash: BarSeries::new(self.symbols.first().cloned().unwrap_or_default(), self.adjusted, self.script_bars.clone()).content_hash(),
            bars_count: self.merged.len(),
            start_ts: self.merged.first().copied().unwrap_or(0),
            end_ts: self.merged.last().copied().unwrap_or(0),
            adjusted: self.adjusted,
            data_source: self.data_source.clone(),
            strategy: self.strategy.clone(),
            config: self.config.clone(),
            benchmark_symbol: self.benchmark.as_ref().map(|b| b.symbol.clone()),
            benchmark_hash: self.benchmark.as_ref().map(|b| b.content_hash()),
            warnings: self.warnings.clone(),
        };
        manifest.id = manifest.compute_id();
        self.final_result = Some(BacktestResult {
            manifest,
            metrics,
            equity_curve,
            trades,
            monthly_returns,
            yearly_returns,
            overlays: Vec::new(),
            symbol_stats: Vec::new(),
            max_traded_hits: 0,
            interest_earned: 0.0,
            interest_charged: 0.0,
            split_metrics: None,
            orders: Vec::new(),
            custom_metrics: finalize_metrics(&self.metrics),
        });
        Ok(())
    }

    pub fn take_result(&mut self) -> Result<Option<BacktestResult>, String> {
        self.ensure_simulated()?;
        let mut r = match self.final_result.clone() {
            Some(r) => r,
            None => return Ok(None),
        };
        r.custom_metrics = finalize_metrics(&self.metrics);
        Ok(Some(r))
    }

    fn check_symbol(&self, symbol: &str) -> String {
        let s = symbol.trim();
        if s.is_empty() {
            return self.symbols.first().cloned().unwrap_or_default();
        }
        self.symbols
            .iter()
            .find(|x| x.eq_ignore_ascii_case(s))
            .cloned()
            .unwrap_or_else(|| s.to_ascii_uppercase())
    }
}

impl BacktesterHost for PortfolioCustomHost {
    fn pre_process(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn process_trade_signals(&mut self, bar: usize) -> Result<(), String> {
        if self.done {
            return Err("backtest sudah PostProcess".into());
        }
        let n = self.merged.len();
        if bar >= n {
            return Err(format!("ProcessTradeSignals: bar {bar} di luar jangkauan (BarCount={n})"));
        }
        if self.processed[bar] {
            return Ok(());
        }
        self.processed[bar] = true;
        self.current_bar = bar;
        Ok(())
    }
    fn handle_stops(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn post_process(&mut self) -> Result<(), String> {
        self.ensure_simulated()
    }
    fn cash(&self) -> f64 {
        if let Some(r) = &self.final_result {
            return r.equity_curve.last().map(|p| p.cash).unwrap_or(self.config.initial_cash);
        }
        self.manual_cash
    }
    fn equity(&self) -> f64 {
        if let Some(r) = &self.final_result {
            return r.metrics.final_equity;
        }
        self.config.initial_cash
    }
    fn initial_equity(&self) -> f64 {
        self.config.initial_cash
    }
    fn position_count(&self) -> usize {
        if let Some(r) = &self.final_result {
            r.equity_curve.last().map(|p| if p.position.abs() > 0.0 { 1 } else { 0 }).unwrap_or(0)
        } else {
            self.manual_positions.len()
        }
    }
    fn long_count(&self) -> usize {
        self.manual_positions.values().filter(|p| p.0 > 0.0).count()
    }
    fn short_count(&self) -> usize {
        self.manual_positions.values().filter(|p| p.0 < 0.0).count()
    }
    fn bars(&self) -> usize {
        self.merged.len()
    }
    fn symbols(&self) -> Vec<String> {
        self.symbols.clone()
    }
    fn symbol(&self) -> String {
        self.symbols.join(",")
    }
    fn trades(&self) -> Vec<TradeView> {
        let list = self.final_result.as_ref().map(|r| r.trades.clone()).unwrap_or_default();
        list.iter()
            .map(|t| TradeView {
                symbol: t.symbol.clone().unwrap_or_default(),
                entry_price: t.entry_price,
                exit_price: t.exit_price,
                entry_time: t.entry_ts,
                exit_time: t.exit_ts,
                shares: t.qty,
                pnl: t.pnl,
                commission: t.commission,
                bars_in_trade: t.bars_held,
                is_long: t.side == "long",
                is_open: false,
                reason: t.exit_reason.clone(),
                leg_index: t.leg_index.unwrap_or(1),
            })
            .collect()
    }
    fn open_positions(&self) -> Vec<OpenPosView> {
        // Setelah PostProcess semua posisi ditutup (close_at_end) kecuali dimatikan.
        if let Some(r) = &self.final_result {
            if r.manifest.config.close_at_end {
                return Vec::new();
            }
        }
        Vec::new()
    }
    fn signals(&self) -> Vec<SignalView> {
        let mut out = Vec::new();
        for c in &self.candidates {
            let n = c.signal.entry_long.len();
            for i in 0..n {
                let is_buy = c.signal.entry_long.get(i).copied().unwrap_or(false);
                let is_sell = c.signal.exit_long.get(i).copied().unwrap_or(false);
                let is_short = c.signal.entry_short.get(i).copied().unwrap_or(false);
                let is_cover = c.signal.exit_short.get(i).copied().unwrap_or(false);
                if is_buy || is_sell || is_short || is_cover {
                    let close = self
                        .series
                        .iter()
                        .find(|s| s.symbol.eq_ignore_ascii_case(&c.symbol))
                        .and_then(|s| s.bars.get(i))
                        .map(|b| b.close)
                        .unwrap_or(0.0);
                    out.push(SignalView {
                        symbol: c.symbol.clone(),
                        bar: i,
                        is_buy,
                        is_sell,
                        is_short,
                        is_cover,
                        price: close,
                        score: c.position_score,
                        position_size: 0.0,
                    });
                }
            }
        }
        out
    }
    fn stats(&self) -> StatsView {
        if let Some(r) = &self.final_result {
            let m = &r.metrics;
            return StatsView {
                net_profit: m.realized_pnl,
                car: m.cagr,
                max_drawdown: m.max_drawdown,
                sharpe: m.sharpe.unwrap_or(0.0),
                num_trades: m.trades,
                win_rate: m.win_rate,
                profit_factor: m.profit_factor.unwrap_or(0.0),
                total_return: m.total_return,
                cagr: m.cagr,
                final_equity: m.final_equity,
                initial_equity: m.initial_equity,
                commission: m.total_commission,
                slippage: m.total_slippage,
                exposure: m.exposure,
                ulnar_index: m.ulcer_index.unwrap_or(0.0),
                recovery_factor: m.recovery_factor.unwrap_or(0.0),
                payoff_ratio: m.payoff_ratio.unwrap_or(0.0),
            };
        }
        StatsView {
            initial_equity: self.config.initial_cash,
            final_equity: self.config.initial_cash,
            ..Default::default()
        }
    }
    fn enter_trade(&mut self, symbol: &str, price: f64, shares: f64, round_lot: bool) -> Result<f64, String> {
        let sym_disp = self.check_symbol(symbol);
        let lot = if round_lot && self.instrument.lot_size > 1 {
            self.instrument.lot_size as f64
        } else {
            1.0
        };
        let mut qty = (shares / lot).floor() * lot;
        if qty <= 0.0 || price <= 0.0 {
            return Ok(0.0);
        }
        let allow_shrink = self.config.portfolio.as_ref().map(|p| p.allow_position_shrinking).unwrap_or(false);
        let fill = self.config.slippage.adjust(Side::Buy, price, self.instrument.tick_for_price(price));
        let mut fee = commission_for(&self.config.commission, Side::Buy, fill, qty);
        if fill * qty + fee > self.manual_cash + 1e-6 {
            if !allow_shrink {
                return Ok(0.0);
            }
            while qty > 0.0 {
                fee = commission_for(&self.config.commission, Side::Buy, fill, qty);
                if fill * qty + fee <= self.manual_cash + 1e-6 {
                    break;
                }
                qty -= lot;
            }
            if qty <= 0.0 {
                return Ok(0.0);
            }
        }
        self.manual_cash -= fill * qty + fee;
        self.manual.push(ManualAction {
            bar: self.current_bar,
            kind: ManualActionKind::Enter,
            symbol: sym_disp,
            price,
            shares: qty,
            round_lot,
        });
        Ok(qty)
    }
    fn exit_trade(&mut self, symbol: &str, price: f64, shares: f64) -> Result<f64, String> {
        let sym_disp = self.check_symbol(symbol);
        let held = self
            .manual_positions
            .get(&sym_disp.to_ascii_uppercase())
            .map(|p| p.0)
            .unwrap_or(shares);
        let qty = shares.min(held.max(shares));
        if qty <= 0.0 {
            return Ok(0.0);
        }
        self.manual.push(ManualAction {
            bar: self.current_bar,
            kind: ManualActionKind::Exit,
            symbol: sym_disp,
            price,
            shares: qty,
            round_lot: false,
        });
        Ok(qty)
    }
    fn scale_trade(&mut self, symbol: &str, price: f64, shares: f64) -> Result<f64, String> {
        let filled = self.enter_trade(symbol, price, shares, false)?;
        if filled > 0.0 {
            if let Some(a) = self.manual.last_mut() {
                a.kind = ManualActionKind::Scale;
            }
        }
        Ok(filled)
    }
    fn cancel_pending_orders(&mut self, _symbol: &str) -> Result<usize, String> {
        Ok(0)
    }
    fn add_custom_metric(&mut self, name: &str, value: f64, combine: f64) -> Result<(), String> {
        if name.trim().is_empty() {
            return Err("AddCustomMetric: nama metric tidak boleh kosong".into());
        }
        merge_metric(&mut self.metrics, name.trim(), value, combine);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// Jalankan script custom backtester single-symbol.
#[allow(clippy::too_many_arguments)]
pub fn run_custom_single(
    symbol: &str,
    instrument: &Instrument,
    bars: &[Bar],
    sig: SignalSet,
    strategy: &StrategySelection,
    config: &BacktestConfig,
    data_source: Option<String>,
    adjusted: bool,
    benchmark: Option<&BarSeries>,
    warnings: Vec<String>,
    code: &str,
    params: &std::collections::BTreeMap<String, f64>,
) -> Result<BacktestResult, EngineError> {
    let mut host = SingleCustomHost::new(
        symbol, instrument, bars, sig, strategy, config, data_source, adjusted,
        benchmark.cloned(), warnings,
    );
    let mut run = ab_strategy::RunState::default();
    run.action = 5.0; // actionBacktest
    ab_strategy::formula::eval_formula_custom(code, bars, params, &mut run, &mut host)?;
    if !run.warnings.is_empty() {
        host.warnings = run.warnings;
    }
    host.take_result().ok_or(EngineError::NoData)
}

/// Jalankan script custom backtester portofolio. Mengembalikan None bila script
/// tidak mengemudikan apa pun (fallback engine default).
#[allow(clippy::too_many_arguments)]
pub fn run_custom_portfolio(
    candidates: Vec<SymbolCandidate>,
    series: &[BarSeries],
    instrument: &Instrument,
    strategy: &StrategySelection,
    config: &ab_core::BacktestConfig,
    data_source: Option<String>,
    adjusted: bool,
    benchmark: Option<&BarSeries>,
) -> Result<Option<BacktestResult>, EngineError> {
    let StrategySelection::Formula { code, params } = strategy else {
        return Ok(None);
    };
    let mut host = PortfolioCustomHost::new(
        candidates, series, instrument, strategy, config, data_source, adjusted, benchmark,
    );
    let mut run = ab_strategy::RunState::default();
    run.action = 6.0; // actionPortfolio
    ab_strategy::formula::eval_formula_custom(code, &host.script_bars.clone(), params, &mut run, &mut host)?;
    if !run.warnings.is_empty() {
        host.warnings = run.warnings;
    }
    host.take_result().map_err(|e| EngineError::Strategy(ab_strategy::StrategyError::Formula(e)))
}
