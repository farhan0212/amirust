//! Loop portofolio multi-simulasi per bar (G1, T1.3).
//!
//! Jalur ini opt-in lewat `BacktestConfig.portfolio` (Some = loop portofolio).
//! Desain (dipilih, dicatat di README):
//! - Kalender = gabungan timestamp semua simbol (sorted, dedup).
//! - Per bar `t`: tandai posisi ke pasar (harga terakhir milik simbol), proses
//!   exit yang jatuh tempo (order due, stop/N-bar via `evaluate_stops`), lalu
//!   kumpulkan entry yang jatuh tempo, urutkan kandidat (score/PositionScore,
//!   tie-break urutan universe), pilih yang muat slot (`max_open_positions`,
//!   `max_open_long/short`, `max_ranked`, rotasi), lalu execute entry.
//! - Exit diproses dulu; entry boleh memakai slot yang dibebaskan exit di
//!   bar yang sama.
//! - Indeks exit/stop/N-bar dihitung pada seri simbol masing-masing (Opsi A).
//! - Ukuran posisi: budget dari ekuitas portofolio saat itu (hint
//!   `PositionSize`/`position_pct`/`position_amount` jika ada, else sizing
//!   model); cek kas untuk buy (tanpa `AllowPositionShrinking` entry
//!   ditolak bila tidak cukup).

use ab_core::{time, Bar, BarSeries, ExecutionTiming, Instrument, PortfolioConfig, RunManifest, Side, SizingModel, StrategySelection};
use ab_strategy::{SignalSet, SymbolCandidate};
use std::collections::HashMap;
use super::{
    EngineError, EquityPoint, BacktestResult, OverlaySeries, SymbolStat, Trade,
    PendingKind, OpenPos, finite, decide, hint_at, delay_index, price_for_kind,
    evaluate_stops, compute_monthly, compute_yearly,
    RatchetBook, advance_ratchet,
};

// ---------------------------------------------------------------------------
// Data lokal
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct SymPending {
    kind: PendingKind,
    hint_pct: Option<f64>,
    hint_amount: Option<f64>,
    target: usize,
    scale_in: bool,
    scale_out: bool,
    stop_reason: Option<&'static str>,
}

struct SymState {
    symbol: String,
    bars: Vec<Bar>,
    sig: SignalSet,
    pend: Vec<SymPending>,
    pos: Option<OpenPos>,
    /// State ratchet per posisi (bertahan saat scale-in/out, reset saat flat).
    book: Option<RatchetBook>,
    delays: [usize; 4],
}

#[derive(Clone)]
struct EntryCandidate {
    symbol: String,
    kind: PendingKind,
    score: f64,
    hint_pct: Option<f64>,
    hint_amount: Option<f64>,
    target: usize,
    scale_in: bool,
}

// ---------------------------------------------------------------------------
// Helpers indeks/kalender
// ---------------------------------------------------------------------------

fn find_index(bars: &[Bar], ts: i64) -> Option<usize> {
    let i = bars.partition_point(|b| b.ts < ts);
    if i < bars.len() && bars[i].ts == ts {
        Some(i)
    } else {
        None
    }
}

/// Bar terakhir dengan `ts <= t`; harga terakhir (close, fallback open).
fn mark_price(bars: &[Bar], ts: i64) -> Option<f64> {
    let i = bars.partition_point(|b| b.ts <= ts);
    if i == 0 {
        return None;
    }
    let b = &bars[i - 1];
    if b.close.is_finite() && b.close > 0.0 {
        Some(b.close)
    } else if b.open.is_finite() && b.open > 0.0 {
        Some(b.open)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// PortSim: kas bersama + posisi per simbol
// ---------------------------------------------------------------------------

struct PortSim {
    cfg: ab_core::BacktestConfig,
    inst: Instrument,
    cash: f64,
    positions: HashMap<String, Vec<OpenPos>>,
    trades: Vec<Trade>,
    total_commission: f64,
    total_slippage: f64,
    allow_position_shrinking: bool,
    max_traded_pct: Option<f64>,
    max_traded_hits: u64,
    settlement_delay_days: usize,
    unsettled_cash: Vec<(i64, f64)>,
    early_exit_bars: usize,
    early_exit_days: usize,
    early_exit_fee_pct: f64,
}

impl PortSim {
    fn new(cfg: ab_core::BacktestConfig, inst: Instrument, cash: f64, allow_position_shrinking: bool) -> Self {
        Self {
            cfg,
            inst,
            cash,
            positions: HashMap::new(),
            trades: Vec::new(),
            total_commission: 0.0,
            total_slippage: 0.0,
            allow_position_shrinking,
            max_traded_pct: None,
            max_traded_hits: 0,
            settlement_delay_days: 0,
            unsettled_cash: Vec::new(),
            early_exit_bars: 0,
            early_exit_days: 0,
            early_exit_fee_pct: 0.0,
        }
    }

    fn commission(&self, side: Side, price: f64, qty: f64) -> f64 {
        self.cfg.commission.fee(side, price, qty)
    }

    fn fill_price(&self, side: Side, base: f64) -> f64 {
        let tick = self.inst.tick_for_price(base);
        let p = self.cfg.slippage.adjust(side, base, tick);
        if p.is_finite() && p > 0.0 {
            p
        } else {
            base
        }
    }

    fn lot(&self) -> f64 {
        if self.inst.lot_size > 0 {
            self.inst.lot_size as f64
        } else {
            1.0
        }
    }

    /// Qty dari budget (tanpa guard kas). Caller memastikan kas cukup
    /// (atau menentukan reject/shrink).
    fn qty_from_budget(&self, budget: f64, fill_price: f64, lot: f64) -> f64 {
        if !(budget.is_finite() && budget > 0.0) || !(fill_price > 0.0) || !(lot > 0.0) {
            return 0.0;
        }
        ((budget / fill_price / lot).floor()) * lot
    }

    /// Buka posisi/leg untuk `symbol`. Bila sudah ada posisi searah (scaling),
    /// leg ditambahkan; posisi arah berlawanan ditolak. `budget_base` = ekuitas
    /// portofolio saat itu; hint (position_pct/amount) mengubah budget.
    fn open_position(
        &mut self,
        symbol: &str,
        kind: PendingKind,
        base: f64,
        ts: i64,
        bar_idx: usize,
        hint_pct: Option<f64>,
        hint_amount: Option<f64>,
        budget_base: f64,
    ) -> bool {
        let (side, _sign) = match kind {
            PendingKind::OpenLong => (Side::Buy, 1.0),
            PendingKind::OpenShort => (Side::Sell, -1.0),
            _ => return false,
        };
        if let Some(legs) = self.positions.get(symbol) {
            if legs.iter().any(|l| l.side != side) {
                return false;
            }
        }
        if !(base.is_finite() && base > 0.0) {
            return false;
        }
        let fill = self.fill_price(side, base);
        if !(fill.is_finite() && fill > 0.0) {
            return false;
        }
        // Qty: hint (position_pct/amount) > sizing model (FixedShares tetap).
        let lot = self.lot();
        let mut qty = match (hint_pct, hint_amount) {
            (Some(p), _) => self.qty_from_budget(budget_base * (p / 100.0).max(0.0), fill, lot),
            (None, Some(a)) => self.qty_from_budget(a.max(0.0), fill, lot),
            (None, None) => match &self.cfg.sizing {
                SizingModel::FixedShares { shares } => {
                    let s = shares.max(0.0);
                    if s >= lot {
                        (s / lot).floor() * lot
                    } else {
                        s.floor()
                    }
                }
                SizingModel::FixedCapital { amount } => {
                    self.qty_from_budget(amount.max(0.0), fill, lot)
                }
                SizingModel::PercentEquity { pct } => {
                    self.qty_from_budget(budget_base * (pct / 100.0).max(0.0), fill, lot)
                }
            },
        };
        if qty <= 0.0 {
            return false;
        }
        // Kas check untuk buy: total biaya (harga + komisi) harus <= kas.
        // Default (allow_position_shrinking=false): tolak entry bila tidak cukup.
        // allow_position_shrinking=true: potong qty ke kas tersedia (dibulatkan lot).
        if side == Side::Buy {
            let fee_full = self.commission(Side::Buy, fill, qty);
            if fill * qty + fee_full > self.cash + 1e-6 {
                if !self.allow_position_shrinking {
                    return false;
                }
                loop {
                    let fee = self.commission(Side::Buy, fill, qty);
                    if fill * qty + fee <= self.cash + 1e-6 {
                        break;
                    }
                    if qty <= lot {
                        return false; // tidak ada qty yang cukup
                    }
                    qty = (qty - lot).max(0.0);
                    if qty <= 0.0 {
                        return false;
                    }
                }
            }
        }
        let fee = self.commission(side, fill, qty);
        let slip_cost = (fill - base).abs() * qty;
        if side == Side::Buy {
            let total = fill * qty + fee;
            if total > self.cash + 1e-6 {
                return false;
            }
            self.cash -= total;
        } else {
            self.cash += fill * qty - fee;
        }
        self.positions
            .entry(symbol.to_string())
            .or_default()
            .push(OpenPos {
                qty,
                side,
                entry_price: fill,
                entry_ts: ts,
                entry_commission: fee,
                entry_slippage: slip_cost,
                entry_index: bar_idx,
            });
        true
    }

    /// Tutup seluruh leg posisi `symbol` pada fill `base` di bar `bar_idx`.
    /// Setiap leg dicatat sebagai satu trade; total PnL = jumlah PnL leg
    /// (setara harga entry rata-rata tertimbang).
    fn close_position(&mut self, symbol: &str, base: f64, ts: i64, bar_idx: usize, reason: &str) {
        let Some(legs) = self.positions.remove(symbol) else {
            return;
        };
        let active_legs: Vec<OpenPos> = legs.into_iter().filter(|op| op.qty != 0.0).collect();
        let leg_count = active_legs.len();
        if leg_count == 0 {
            return;
        }
        let total_qty: f64 = active_legs.iter().map(|op| op.qty).sum();
        let avg_entry_price = if total_qty > 0.0 {
            active_legs.iter().map(|op| op.entry_price * op.qty).sum::<f64>() / total_qty
        } else {
            0.0
        };
        for (li, op) in active_legs.into_iter().enumerate() {
            let close_side = match op.side {
                Side::Buy => Side::Sell,
                Side::Sell => Side::Buy,
            };
            let fill = self.fill_price(close_side, base);
            let qty = op.qty;
            let fee = self.commission(close_side, fill, qty);
            let slip_cost = (fill - base).abs() * qty;
            match op.side {
                Side::Buy => {
                    self.cash += fill * qty - fee;
                }
                Side::Sell => {
                    self.cash -= fill * qty + fee;
                }
            }
            let gross = match op.side {
                Side::Buy => (fill - op.entry_price) * qty,
                Side::Sell => (op.entry_price - fill) * qty,
            };
            let commission = op.entry_commission + fee;
            let pnl = gross - commission;
            let denom = op.entry_price * qty;
            let pnl_pct = if denom > 0.0 { pnl / denom } else { 0.0 };
            self.trades.push(Trade {
                id: self.trades.len() + 1,
                side: if op.side == Side::Buy { "long".into() } else { "short".into() },
                qty,
                entry_ts: op.entry_ts,
                exit_ts: ts,
                entry_price: op.entry_price,
                exit_price: fill,
                pnl: finite(pnl),
                pnl_pct: finite(pnl_pct),
                commission: finite(commission),
                slippage: finite(op.entry_slippage + slip_cost),
                bars_held: bar_idx.saturating_sub(op.entry_index),
                exit_reason: reason.into(),
                exit_reason_code: super::exit_reason_code(reason),
                symbol: Some(symbol.to_string()),
                leg_index: Some(li + 1),
                leg_count: Some(leg_count),
                avg_entry_price: Some(finite(avg_entry_price)),
            });
            self.total_commission += fee;
            self.total_slippage += slip_cost;
        }
    }

    /// Posisi agregat simbol: harga entry rata-rata tertimbang qty, qty total.
    fn aggregate(&self, symbol: &str) -> Option<OpenPos> {
        let legs = self.positions.get(symbol)?;
        if legs.is_empty() {
            return None;
        }
        let qty: f64 = legs.iter().map(|l| l.qty).sum();
        if qty <= 0.0 {
            return None;
        }
        let entry_price = legs.iter().map(|l| l.entry_price * l.qty).sum::<f64>() / qty;
        let entry_commission: f64 = legs.iter().map(|l| l.entry_commission).sum();
        let entry_slippage: f64 = legs.iter().map(|l| l.entry_slippage).sum();
        let entry_ts = legs.iter().map(|l| l.entry_ts).min().unwrap_or(0);
        let entry_index = legs.iter().map(|l| l.entry_index).min().unwrap_or(0);
        Some(OpenPos {
            qty,
            side: legs[0].side,
            entry_price,
            entry_ts,
            entry_commission,
            entry_slippage,
            entry_index,
        })
    }

    fn open_symbol_count(&self) -> usize {
        self.positions.values().filter(|l| !l.is_empty()).count()
    }

    fn side_symbol_count(&self, side: Side) -> usize {
        self.positions
            .values()
            .filter(|l| l.first().map(|p| p.side == side).unwrap_or(false))
            .count()
    }
}

fn sync_pos(sim: &PortSim, st: &mut SymState) {
    st.pos = sim.aggregate(&st.symbol);
    match &st.pos {
        None => st.book = None,
        Some(op) => {
            // Hanya buat state baru saat posisi baru dibuka; scale-in mempertahankan
            // level ratchet yang sudah ada.
            if st.book.is_none() {
                st.book = Some(RatchetBook::new(&st.sig, op.side, op.entry_price, op.entry_index));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Kebutuhan loop
// ---------------------------------------------------------------------------

fn current_equity(sim: &PortSim, states: &[SymState], t: i64) -> f64 {
    let mut eq = sim.cash;
    for (sym, legs) in &sim.positions {
        let Some(st) = states.iter().find(|s| &s.symbol == sym) else {
            continue;
        };
        if let Some(mark) = mark_price(&st.bars, t) {
            for op in legs {
                let sign = if op.side == Side::Buy { 1.0 } else { -1.0 };
                eq += sign * op.qty * mark;
            }
        }
    }
    eq
}

fn score_of(score_map: &HashMap<String, f64>, symbol: &str) -> f64 {
    score_map.get(symbol).copied().unwrap_or(1.0)
}

fn global_rank(symbol: &str, score_map: &HashMap<String, f64>, symbol_order: &[String]) -> usize {
    let mut all: Vec<&String> = symbol_order.iter().collect();
    all.sort_by(|a, b| {
        score_of(score_map, b)
            .partial_cmp(&score_of(score_map, a))
            .unwrap()
            .then(
                symbol_order
                    .iter()
                    .position(|x| x == *a)
                    .unwrap_or(usize::MAX)
                    .cmp(&symbol_order.iter().position(|x| x == *b).unwrap_or(usize::MAX)),
            )
    });
    all.iter().position(|s| s.as_str() == symbol).unwrap_or(usize::MAX) + 1
}

fn is_raw_multi_like(mode: ab_core::BacktestMode) -> bool {
    matches!(
        mode,
        ab_core::BacktestMode::Raw
            | ab_core::BacktestMode::RawMulti
            | ab_core::BacktestMode::Raw2
            | ab_core::BacktestMode::Raw2Multi
    )
}

fn select_entries(
    cands: &[EntryCandidate],
    pc: &PortfolioConfig,
    sim: &PortSim,
    symbol_order: &[String],
) -> Vec<usize> {
    // Urutkan: score turun; tie-break urutan universe. Jika
    // separate_long_short_rank, long dan short terpisah (long dulu).
    let mut order: Vec<usize> = (0..cands.len()).collect();
    let sym_rank = |s: &str| symbol_order.iter().position(|x| x == s).unwrap_or(usize::MAX);
    if pc.separate_long_short_rank {
        order.sort_by(|&a, &b| {
            let ka = if matches!(cands[a].kind, PendingKind::OpenLong) { 0 } else { 1 };
            let kb = if matches!(cands[b].kind, PendingKind::OpenLong) { 0 } else { 1 };
            ka.cmp(&kb).then_with(|| {
                cands[b]
                    .score
                    .partial_cmp(&cands[a].score)
                    .unwrap()
                    .then(sym_rank(&cands[a].symbol).cmp(&sym_rank(&cands[b].symbol)))
            })
        });
    } else {
        order.sort_by(|&a, &b| {
            cands[b]
                .score
                .partial_cmp(&cands[a].score)
                .unwrap()
                .then(sym_rank(&cands[a].symbol).cmp(&sym_rank(&cands[b].symbol)))
        });
    }
    if let Some(m) = pc.max_ranked {
        order.truncate(m);
    }
    let mut selected: Vec<usize> = Vec::new();
    let mut n_long = sim.side_symbol_count(Side::Buy);
    let mut n_short = sim.side_symbol_count(Side::Sell);
    for i in order {
        if sim.open_symbol_count() + selected.len() >= pc.max_open_positions {
            break;
        }
        match cands[i].kind {
            PendingKind::OpenLong => {
                if let Some(m) = pc.max_open_long {
                    if n_long >= m {
                        break;
                    }
                }
            }
            PendingKind::OpenShort => {
                if let Some(m) = pc.max_open_short {
                    if n_short >= m {
                        break;
                    }
                }
            }
            _ => {}
        }
        selected.push(i);
        match cands[i].kind {
            PendingKind::OpenLong => n_long += 1,
            PendingKind::OpenShort => n_short += 1,
            _ => {}
        }
    }
    selected
}

// ---------------------------------------------------------------------------
// Eksekusi pendings / entry
// ---------------------------------------------------------------------------

fn exec_due_close(sim: &mut PortSim, st: &SymState, p: &SymPending, e: usize, price_at_open: bool) {
    let fallback = if p.stop_reason.is_some() {
        // ExitAtStop=2: isi di open bar berikutnya.
        st.bars[e].open
    } else if price_at_open {
        st.bars[e].open
    } else {
        st.bars[e].close
    };
    let base = if p.stop_reason.is_some() {
        // Stop defer: gunakan open bar target (jangan pakai BuyPrice/SellPrice override).
        fallback
    } else {
        let bound = if st.sig.directives.price_bound_checking { st.bars.get(e) } else { None };
        price_for_kind(&st.sig, p.kind, e, fallback, bound)
    };
    if !(base.is_finite() && base > 0.0) {
        return;
    }
    if st.pos.is_some() {
        let reason = p.stop_reason.unwrap_or(if p.scale_out { "scale_out" } else { "signal" });
        sim.close_position(&st.symbol, base, st.bars[e].ts, e, reason);
    }
}

fn execute_entry(
    sim: &mut PortSim,
    states: &mut Vec<SymState>,
    cand: &EntryCandidate,
    t: i64,
    price_at_open: bool,
    allow_pyramiding: bool,
) {
    let Some(si) = states.iter().position(|s| s.symbol == cand.symbol) else {
        return;
    };
    if cand.scale_in {
        // Scale-in hanya boleh bila simbol sudah punya posisi searah.
        if states[si].pos.is_none() {
            return;
        }
    } else if states[si].pos.is_some() && !allow_pyramiding {
        // Regular/Rotational: entry baru hanya untuk simbol yang flat.
        // RawMulti: entry pada simbol yang sudah punya posisi menambah leg.
        return;
    }
    let k = cand.target;
    let Some(bar_k) = states[si].bars.get(k) else {
        return;
    };
    let fallback = if price_at_open { bar_k.open } else { bar_k.close };
    let bound = if states[si].sig.directives.price_bound_checking { states[si].bars.get(k) } else { None };
    let base = price_for_kind(&states[si].sig, cand.kind, k, fallback, bound);
    if !(base.is_finite() && base > 0.0) {
        return;
    }
    let eq = current_equity(sim, states, t);
    let ok = sim.open_position(
        &states[si].symbol,
        cand.kind,
        base,
        bar_k.ts,
        k,
        cand.hint_pct,
        cand.hint_amount,
        eq,
    );
    if ok {
        sync_pos(sim, &mut states[si]);
    }
}

// ---------------------------------------------------------------------------
// Statistik per simbol (trade-level)
// ---------------------------------------------------------------------------

fn compute_symbol_stats(states: &[SymState], trades: &[Trade]) -> Vec<SymbolStat> {
    let mut out = Vec::with_capacity(states.len());
    for st in states {
        let ts: Vec<&Trade> = trades
            .iter()
            .filter(|t| t.symbol.as_deref() == Some(st.symbol.as_str()))
            .collect();
        let n = ts.len();
        let wins: Vec<f64> = ts.iter().filter(|t| t.pnl > 0.0).map(|t| t.pnl).collect();
        let losses: Vec<f64> = ts.iter().filter(|t| t.pnl < 0.0).map(|t| t.pnl).collect();
        let gross_profit: f64 = wins.iter().sum();
        let gross_loss: f64 = losses.iter().sum::<f64>().abs();
        let net_pnl: f64 = ts.iter().map(|t| t.pnl).sum();
        let commission: f64 = ts.iter().map(|t| t.commission).sum();
        let slippage: f64 = ts.iter().map(|t| t.slippage).sum();
        let mean = |xs: &[f64]| -> Option<f64> {
            if xs.is_empty() {
                None
            } else {
                let v = xs.iter().sum::<f64>() / xs.len() as f64;
                if v.is_finite() { Some(v) } else { None }
            }
        };
        let mut largest_win: Option<f64> = None;
        let mut largest_loss: Option<f64> = None;
        for t in &ts {
            largest_win = Some(largest_win.map_or(t.pnl, |x: f64| x.max(t.pnl)));
            largest_loss = Some(largest_loss.map_or(t.pnl, |x: f64| x.min(t.pnl)));
        }
        let avg_holding_bars = if n > 0 {
            ts.iter().map(|t| t.bars_held as f64).sum::<f64>() / n as f64
        } else {
            0.0
        };
        out.push(SymbolStat {
            symbol: st.symbol.clone(),
            bars: st.bars.len(),
            start_ts: st.bars.first().map(|b| b.ts).unwrap_or(0),
            end_ts: st.bars.last().map(|b| b.ts).unwrap_or(0),
            trades: n,
            wins: wins.len(),
            win_rate: if n > 0 { wins.len() as f64 / n as f64 } else { 0.0 },
            net_pnl: finite(net_pnl),
            profit_factor: if gross_loss > 1e-12 {
                Some(gross_profit / gross_loss)
            } else {
                None
            },
            commission: finite(commission),
            slippage: finite(slippage),
            gross_profit: finite(gross_profit),
            gross_loss: finite(gross_loss),
            expectancy: if n > 0 { finite(net_pnl / n as f64) } else { 0.0 },
            avg_win: mean(&wins),
            avg_loss: mean(&losses),
            largest_win,
            largest_loss,
            avg_holding_bars: finite(avg_holding_bars),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

pub fn run_backtest_portfolio(
    candidates: Vec<SymbolCandidate>,
    series: &[BarSeries],
    instrument: &Instrument,
    strategy: &StrategySelection,
    config: &ab_core::BacktestConfig,
    data_source: Option<String>,
    adjusted: bool,
    benchmark: Option<&BarSeries>,
) -> Result<BacktestResult, EngineError> {
    let pc = config
        .portfolio
        .as_ref()
        .ok_or(EngineError::MissingPortfolioConfig)?;
    if candidates.is_empty() {
        return Err(EngineError::NoData);
    }
    // Index series per symbol.
    let mut series_map: HashMap<&str, &BarSeries> = HashMap::new();
    for s in series {
        series_map.insert(s.symbol.as_str(), s);
    }
    // Score map (PositionScore) dari kandidat.
    let mut score_map: HashMap<String, f64> = HashMap::new();
    for c in &candidates {
        score_map.insert(c.symbol.clone(), c.position_score);
    }
    // AllowPositionShrinking: default dari PortfolioConfig (false); SetOption formula override bila ada.
    let mut allow_position_shrinking = pc.allow_position_shrinking;
    for c in &candidates {
        if let Some(v) = c.signal.directives.allow_position_shrinking {
            allow_position_shrinking = v;
        }
    }
    // Build states.
    let mut states: Vec<SymState> = Vec::new();
    for c in candidates {
        let Some(s) = series_map.get(c.symbol.as_str()) else {
            return Err(EngineError::NoData);
        };
        if s.bars.is_empty() {
            return Err(EngineError::NoData);
        }
        let delays: [usize; 4] = match c.signal.directives.trade_delays {
            Some(d) => d,
            None => match config.execution {
                ExecutionTiming::SameClose => [0, 0, 0, 0],
                _ => [1, 1, 1, 1],
            },
        };
        states.push(SymState {
            symbol: c.symbol.clone(),
            bars: s.bars.clone(),
            sig: c.signal,
            pend: Vec::new(),
            pos: None,
            book: None,
            delays,
        });
    }
    let symbol_order: Vec<String> = states.iter().map(|s| s.symbol.clone()).collect();
    // Initial cash (config, overridden by SetOption InitialEquity).
    let mut eff_cfg = config.clone();
    for st in &states {
        if let Some(eq) = st.sig.directives.initial_equity {
            eff_cfg.initial_cash = eq;
        }
    }
    let initial_cash = eff_cfg.initial_cash;
    if !(initial_cash > 0.0) || !initial_cash.is_finite() {
        return Err(EngineError::InvalidCapital);
    }
    let mut sim = PortSim::new(eff_cfg.clone(), instrument.clone(), initial_cash, allow_position_shrinking);
    // Kalender gabungan.
    let mut merged: Vec<i64> = Vec::new();
    for st in &states {
        for b in &st.bars {
            if !merged.contains(&b.ts) {
                merged.push(b.ts);
            }
        }
    }
    merged.sort();
    merged.dedup();
    let price_at_open = matches!(config.execution, ExecutionTiming::NextOpen);

    let mut equity_curve: Vec<EquityPoint> = Vec::new();

    for t in merged.clone() {
        // Fase A: proses tiap simbol yang punya bar di t.
        let mut entry_cands: Vec<EntryCandidate> = Vec::new();
        for si in 0..states.len() {
            let st = &states[si];
            let Some(e) = find_index(&st.bars, t) else {
                continue;
            };
            // 1) Eksekusi pendings yang jatuh tempo di e.
            let mut due: Vec<SymPending> = Vec::new();
            states[si].pend.retain(|p| {
                if p.target == e {
                    due.push(p.clone());
                    false
                } else {
                    true
                }
            });
            for p in due {
                if matches!(p.kind, PendingKind::OpenLong | PendingKind::OpenShort) {
                    // Entry yang jatuh tempo di t -> kandidat.
                    entry_cands.push(EntryCandidate {
                        symbol: states[si].symbol.clone(),
                        kind: p.kind,
                        score: score_of(&score_map, &states[si].symbol),
                        hint_pct: p.hint_pct,
                        hint_amount: p.hint_amount,
                        target: p.target,
                        scale_in: p.scale_in,
                    });
                } else {
                    exec_due_close(&mut sim, &states[si], &p, e, price_at_open);
                    // close_position sudah menghapus seluruh leg posisi simbol.
                    sync_pos(&sim, &mut states[si]);
                }
            }
            // 2) Stop / N-bar pada bar e (hanya bila posisi terbuka).
            if states[si].pos.is_some() {
                if let Some(op) = states[si].pos.clone() {
                    if let Some(hit) = evaluate_stops(&states[si].sig, &op, states[si].book.as_ref(), &states[si].bars, e) {
                        if hit.defer_next_open {
                            let target = e + 1;
                            if target < states[si].bars.len() {
                                states[si].pend.push(SymPending {
                                    kind: if op.side == Side::Buy { PendingKind::CloseLong } else { PendingKind::CloseShort },
                                    hint_pct: None,
                                    hint_amount: None,
                                    target,
                                    scale_in: false,
                                    scale_out: false,
                                    stop_reason: Some(hit.reason),
                                });
                            } else {
                                sim.close_position(&states[si].symbol, hit.fill_price, states[si].bars[e].ts, e, hit.reason);
                                sync_pos(&sim, &mut states[si]);
                            }
                        } else if hit.fill_price.is_finite() && hit.fill_price > 0.0 {
                            sim.close_position(&states[si].symbol, hit.fill_price, states[si].bars[e].ts, e, hit.reason);
                            sync_pos(&sim, &mut states[si]);
                        }
                        // Catatan: reentry_delay stop di portofolio belum diblokir di level scheduler global
                        // (Fase 2 lanjutan bisa menambah state per-simbol). Single-symbol sudah didukung.
                    }
                }
            }
            // 3) Decide sinyal pada bar e (memakai posisi sesudah langkah 1-2).
            let pos_qty = states[si]
                .pos
                .as_ref()
                .map(|op| if op.side == Side::Buy { op.qty } else { -op.qty })
                .unwrap_or(0.0);
            let mut scale_in = false;
            let mut scale_out = false;
            let mut pending_kind = decide(&states[si].sig, e, pos_qty);
            if pending_kind.is_none() && states[si].pos.is_some() {
                let want_out = states[si]
                    .sig
                    .scale_out
                    .as_ref()
                    .and_then(|v| v.get(e))
                    .copied()
                    .unwrap_or(false);
                let want_in = states[si]
                    .sig
                    .scale_in
                    .as_ref()
                    .and_then(|v| v.get(e))
                    .copied()
                    .unwrap_or(false);
                if want_out {
                    pending_kind = Some(if pos_qty > 0.0 {
                        PendingKind::CloseLong
                    } else {
                        PendingKind::CloseShort
                    });
                    scale_out = true;
                } else if want_in {
                    pending_kind = Some(if pos_qty > 0.0 {
                        PendingKind::OpenLong
                    } else {
                        PendingKind::OpenShort
                    });
                    scale_in = true;
                } else if is_raw_multi_like(pc.backtest_mode) {
                    // RawMulti: sinyal entry searah pada posisi yang sudah ada = tambah leg.
                    let entry_same = if pos_qty > 0.0 {
                        states[si].sig.entry_long.get(e).copied().unwrap_or(false)
                    } else {
                        states[si].sig.entry_short.get(e).copied().unwrap_or(false)
                    };
                    if entry_same {
                        pending_kind = Some(if pos_qty > 0.0 {
                            PendingKind::OpenLong
                        } else {
                            PendingKind::OpenShort
                        });
                        // bukan scale_in eksplisit; pyramiding via sinyal entry biasa (RawMulti)
                    }
                }
            }
            if let Some(kind) = pending_kind {
                let (pct, amt) = hint_at(&states[si].sig, e);
                let delay = states[si].delays[delay_index(kind)];
                if delay == 0 {
                    // Eksekusi segera di bar e.
                    let fallback = if price_at_open { states[si].bars[e].open } else { states[si].bars[e].close };
                    let bound = if states[si].sig.directives.price_bound_checking { states[si].bars.get(e) } else { None };
                    let base = price_for_kind(&states[si].sig, kind, e, fallback, bound);
                    if !(base.is_finite() && base > 0.0) {
                        continue;
                    }
                    match kind {
                        PendingKind::OpenLong | PendingKind::OpenShort => {
                            let allow_pyramiding = is_raw_multi_like(pc.backtest_mode);
                            let dominated = if scale_in {
                                states[si].pos.is_none()
                            } else {
                                states[si].pos.is_some() && !allow_pyramiding
                            };
                            if !dominated {
                                let eq = current_equity(&sim, &states, t);
                                let ok = sim.open_position(
                                    &states[si].symbol,
                                    kind,
                                    base,
                                    states[si].bars[e].ts,
                                    e,
                                    pct,
                                    amt,
                                    eq,
                                );
                                if ok {
                                    sync_pos(&sim, &mut states[si]);
                                }
                            }
                        }
                        _ => {
                            if states[si].pos.is_some() {
                                let reason = if scale_out { "scale_out" } else { "signal" };
                                sim.close_position(&states[si].symbol, base, states[si].bars[e].ts, e, reason);
                            }
                            sync_pos(&sim, &mut states[si]);
                        }
                    }
                } else {
                    let target = e + delay;
                    if target < states[si].bars.len() {
                        states[si].pend.push(SymPending {
                            kind,
                            hint_pct: pct,
                            hint_amount: amt,
                            target,
                            scale_in,
                            scale_out,
                            stop_reason: None,
                        });
                    }
                }
            }
        }

        // Fase B: urutkan & pilih entry baru (tanpa scale-in), lalu execute.
        // Scale-in menambah leg pada simbol yang sudah punya posisi sehingga
        // tidak memakai slot `max_open_positions` baru.
        let allow_pyramiding = is_raw_multi_like(pc.backtest_mode);
        let rotational = pc.rotational || pc.backtest_mode == ab_core::BacktestMode::Rotational;
        let mut normal_cands: Vec<EntryCandidate> = Vec::new();
        let mut scale_cands: Vec<EntryCandidate> = Vec::new();
        for c in &entry_cands {
            if c.scale_in {
                scale_cands.push(c.clone());
            } else if allow_pyramiding && sim.positions.contains_key(&c.symbol) {
                // RawMulti: entry pada simbol yang sudah punya posisi = tambah leg
                // (tidak memakai slot baru), sama perlakuannya dengan scale-in.
                scale_cands.push(c.clone());
            } else {
                normal_cands.push(c.clone());
            }
        }
        let selected = select_entries(&normal_cands, pc, &sim, &symbol_order);
        let mut selected_set: Vec<bool> = vec![false; normal_cands.len()];
        for &i in &selected {
            selected_set[i] = true;
            let cand = normal_cands[i].clone();
            execute_entry(&mut sim, &mut states, &cand, t, price_at_open, allow_pyramiding);
        }
        // Rotational: kandidat terpilih-yang-tidak-muat-slot boleh menggantikan
        // posisi terburuk yang dipegang (exit lalu entry di bar yang sama).
        if rotational {
            // Bangun daftar kandidat yang belum dieksekusi, urut rank (skor turun).
            let mut remaining: Vec<usize> = (0..normal_cands.len()).filter(|i| !selected_set[*i]).collect();
            remaining.sort_by(|&a, &b| {
                normal_cands[b]
                    .score
                    .partial_cmp(&normal_cands[a].score)
                    .unwrap()
                    .then(symbol_order.iter().position(|x| x == &normal_cands[a].symbol).unwrap_or(usize::MAX)
                        .cmp(&symbol_order.iter().position(|x| x == &normal_cands[b].symbol).unwrap_or(usize::MAX)))
            });
            for ci in remaining {
                let cand = &normal_cands[ci];
                // Cek worst_rank_held (batas peringkat terburuk yang masih boleh dipegang).
                let rank = global_rank(&cand.symbol, &score_map, &symbol_order);
                if let Some(limit) = pc.worst_rank_held {
                    if rank > limit {
                        continue;
                    }
                }
                if sim.positions.contains_key(&cand.symbol) {
                    continue; // sudah dipegang
                }
                if sim.open_symbol_count() < pc.max_open_positions {
                    // slot masih ada (kasus aneh) - coba masuk
                    execute_entry(&mut sim, &mut states, cand, t, price_at_open, allow_pyramiding);
                    continue;
                }
                // Cari posisi held terburuk (skor terendah) yang lebih buruk dari kandidat.
                let mut worst_sym: Option<String> = None;
                let mut worst_score: f64 = f64::INFINITY;
                let mut worst_order: usize = usize::MAX;
                for (sym, _) in &sim.positions {
                    let sc = score_of(&score_map, sym);
                    let ord = symbol_order.iter().position(|x| x == sym).unwrap_or(usize::MAX);
                    let is_worse = sc < worst_score || (sc == worst_score && ord > worst_order);
                    if is_worse {
                        worst_score = sc;
                        worst_order = ord;
                        worst_sym = Some(sym.clone());
                    }
                }
                let Some(wsym) = worst_sym else { continue; };
                // Ganti hanya bila kandidat lebih baik dari yang terburuk.
                let cand_ord = symbol_order.iter().position(|x| x == &cand.symbol).unwrap_or(usize::MAX);
                let better = cand.score > worst_score
                    || (cand.score == worst_score && cand_ord < worst_order);
                if !better {
                    continue;
                }
                // Exit posisi terburuk di bar yang sama, lalu entry kandidat.
                let Some(wi) = states.iter().position(|s| s.symbol == wsym) else { continue; };
                let Some(we) = find_index(&states[wi].bars, t) else { continue; };
                let wbar = &states[wi].bars[we];
                let wbase = if price_at_open { wbar.open } else { wbar.close };
                if wbase.is_finite() && wbase > 0.0 {
                    sim.close_position(&wsym, wbase, wbar.ts, we, "rotation");
                    sync_pos(&sim, &mut states[wi]);
                    execute_entry(&mut sim, &mut states, cand, t, price_at_open, allow_pyramiding);
                }
            }
        }
        for cand in &scale_cands {
            execute_entry(&mut sim, &mut states, cand, t, price_at_open, allow_pyramiding);
        }

        // Majukan ratchet semua posisi dengan data bar t (berlaku mulai bar berikutnya).
        for st in states.iter_mut() {
            let Some(e) = find_index(&st.bars, t) else { continue };
            if st.pos.is_some() {
                if let Some(b) = st.book.as_mut() {
                    advance_ratchet(&st.sig, b, &st.bars, e);
                }
            }
        }

        // Titik ekuitas setelah bar t.
        let eq = current_equity(&sim, &states, t);
        let pos_total: f64 = sim
            .positions
            .values()
            .flat_map(|legs| legs.iter())
            .map(|op| if op.side == Side::Buy { op.qty } else { -op.qty })
            .sum();
        let close = states
            .first()
            .and_then(|st| mark_price(&st.bars, t));
        equity_curve.push(EquityPoint {
            ts: t,
            equity: finite(eq),
            drawdown: 0.0,
            cash: finite(sim.cash),
            position: finite(pos_total),
            close: close.unwrap_or(0.0),
            benchmark: None,
        });
    }

    // Force close di akhir (close_at_end) untuk posisi yang masih terbuka.
    if eff_cfg.close_at_end {
        for si in 0..states.len() {
            if states[si].pos.is_some() {
                let k = states[si].bars.len() - 1;
                let base = if price_at_open {
                    states[si].bars[k].open
                } else {
                    states[si].bars[k].close
                };
                sim.close_position(&states[si].symbol, base, states[si].bars[k].ts, k, "end_of_data");
                sync_pos(&sim, &mut states[si]);
            }
        }
    }

    // Benchmark alignment (carry-forward close terakhir <= ts), seperti single-symbol.
    let bench_symbol = benchmark.map(|b| b.symbol.clone());
    let bench_hash = benchmark.map(|b| b.content_hash());
    if let Some(bench) = benchmark {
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
                        p.benchmark = Some(initial_cash * l / b);
                    }
                }
            }
        }
    }

    // Drawdown per titik (sama seperti single-symbol).
    let mut peak = f64::NEG_INFINITY;
    for p in equity_curve.iter_mut() {
        if p.equity > peak {
            peak = p.equity;
        }
        p.drawdown = if peak > 0.0 {
            finite((p.equity / peak - 1.0).min(0.0))
        } else {
            0.0
        };
    }

    let monthly_returns = compute_monthly(&equity_curve, initial_cash);
    let yearly_returns = compute_yearly(&equity_curve, initial_cash);
    let metrics = super::metrics::compute_metrics(
        &equity_curve,
        &sim.trades,
        &eff_cfg,
        benchmark,
        sim.total_commission,
        sim.total_slippage,
    );

    // Overlays dari deret variabel per simbol.
    let mut overlays: Vec<OverlaySeries> = Vec::new();
    for st in &states {
        for (name, vals) in &st.sig.series {
            let n = st.bars.len();
            overlays.push(OverlaySeries {
                name: name.clone(),
                values: (0..n)
                    .map(|i| vals.get(i).copied().filter(|x| x.is_finite()))
                    .collect(),
            });
        }
    }

    // Manifest.
    let first = &states[0];
    let series_meta = BarSeries {
        symbol: first.symbol.clone(),
        timeframe: "1D".into(),
        adjusted,
        bars: first.bars.clone(),
    };
    let bars_hash = series_meta.content_hash();
    let mut manifest = RunManifest {
        id: String::new(),
        created_at: time::now_ms(),
        engine_version: ab_strategy::ENGINE_VERSION.into(),
        app_version: crate::APP_VERSION.into(),
        symbol: symbol_order.join(","),
        instrument: instrument.clone(),
        bars_hash,
        bars_count: states.iter().map(|s| s.bars.len()).sum(),
        start_ts: merged.first().copied().unwrap_or(0),
        end_ts: merged.last().copied().unwrap_or(0),
        adjusted,
        data_source,
        strategy: strategy.clone(),
        config: eff_cfg.clone(),
        benchmark_symbol: bench_symbol,
        benchmark_hash: bench_hash,
    };
    manifest.id = manifest.compute_id();
    let symbol_stats = compute_symbol_stats(&states, &sim.trades);

    Ok(BacktestResult {
        manifest,
        metrics,
        equity_curve,
        trades: sim.trades,
        monthly_returns,
        yearly_returns,
        overlays,
        symbol_stats,
        max_traded_hits: sim.max_traded_hits,
    })
}
