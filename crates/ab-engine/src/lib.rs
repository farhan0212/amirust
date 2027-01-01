//! Mesin backtest: simulasi event-driven single-symbol (bar harian) dengan
//! eksekusi anti look-ahead, biaya realistis, ledger kas, dan metrik lengkap.

use ab_core::{
    time, BacktestConfig, Bar, BarSeries, CommissionModel, FillRecord, Instrument, OrderExecutionConfig,
    OrderRecord, OrderState, OrderType, RunManifest, Side, SizingModel, SlippageModel, StrategySelection,
    TimeInForce,
};
use ab_strategy::{SignalSet, StopKind, StopMode, StopSpec, ENGINE_VERSION};
use serde::{Deserialize, Serialize};

pub mod custom;
pub mod execution;
pub mod metrics;
pub mod portfolio;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("data kosong")]
    NoData,
    #[error("strategi: {0}")]
    Strategy(#[from] ab_strategy::StrategyError),
    #[error("modal awal harus > 0")]
    InvalidCapital,
    #[error("konfigurasi portfolio wajib diset (config.portfolio)")]
    MissingPortfolioConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EquityPoint {
    pub ts: i64,
    pub equity: f64,
    /// Drawdown relatif terhadap puncak (<= 0, fraksi).
    pub drawdown: f64,
    pub cash: f64,
    pub position: f64,
    pub close: f64,
    pub benchmark: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Trade {
    pub id: usize,
    /// "long" atau "short"
    pub side: String,
    pub qty: f64,
    pub entry_ts: i64,
    pub exit_ts: i64,
    pub entry_price: f64,
    pub exit_price: f64,
    /// PnL bersih setelah komisi (slippage sudah tercermin di harga entry/exit).
    pub pnl: f64,
    pub pnl_pct: f64,
    pub commission: f64,
    pub slippage: f64,
    pub bars_held: usize,
    pub exit_reason: String,
    /// Kode alasan exit AmiBroker-compatible: 1 regular, 2 max loss, 3 profit target,
    /// 4 trailing, 5 N-bar, 6 ruin. 0 = tidak diketahui (kompatibilitas data lama).
    #[serde(default)]
    pub exit_reason_code: u8,
    /// Simbol asal trade (diisi pada backtest portofolio; None = single-symbol).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// Nomor leg (1-based) saat posisi portofolio punya beberapa leg scaling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leg_index: Option<usize>,
    /// Jumlah leg pada posisi yang ditutup bersama trade ini.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leg_count: Option<usize>,
    /// Harga entry rata-rata tertimbang qty seluruh leg posisi saat ditutup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_entry_price: Option<f64>,
}

/// Statistik agregat per simbol pada backtest portofolio (trade-level).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SymbolStat {
    pub symbol: String,
    pub bars: usize,
    pub start_ts: i64,
    pub end_ts: i64,
    pub trades: usize,
    pub wins: usize,
    pub win_rate: f64,
    pub net_pnl: f64,
    pub profit_factor: Option<f64>,
    pub commission: f64,
    pub slippage: f64,
    pub gross_profit: f64,
    pub gross_loss: f64,
    pub expectancy: f64,
    pub avg_win: Option<f64>,
    pub avg_loss: Option<f64>,
    pub largest_win: Option<f64>,
    pub largest_loss: Option<f64>,
    pub avg_holding_bars: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverlaySeries {
    pub name: String,
    pub values: Vec<Option<f64>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonthlyReturn {
    pub year: i64,
    pub month: i64,
    pub ret: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct YearlyReturn {
    pub year: i64,
    pub ret: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BacktestResult {
    pub manifest: RunManifest,
    pub metrics: metrics::Metrics,
    pub equity_curve: Vec<EquityPoint>,
    pub trades: Vec<Trade>,
    pub monthly_returns: Vec<MonthlyReturn>,
    pub yearly_returns: Vec<YearlyReturn>,
    pub overlays: Vec<OverlaySeries>,
    /// Statistik per simbol (hanya diisi pada backtest portofolio).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbol_stats: Vec<SymbolStat>,
    /// Jumlah kejadian ukuran trade dipotong oleh MaxTraded.
    #[serde(default)]
    pub max_traded_hits: u64,
    /// Total bunga kas yang diterima (InterestRate).
    #[serde(default)]
    pub interest_earned: f64,
    /// Total bunga pinjaman margin yang dibayar.
    #[serde(default)]
    pub interest_charged: f64,
    /// Statistik terpisah All/Long/Short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_metrics: Option<metrics::SplitMetrics>,
    /// Jejak audit order (limit/stop/partial fill). Kosong untuk run lama.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<OrderRecord>,
    /// Metrik kustom hasil AddCustomMetric pada Custom Backtester (G11).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub custom_metrics: std::collections::BTreeMap<String, f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PendingKind {
    OpenLong,
    OpenShort,
    CloseLong,
    CloseShort,
}

impl PendingKind {
    fn is_open(self) -> bool {
        matches!(self, Self::OpenLong | Self::OpenShort)
    }
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    kind: PendingKind,
    hint_pct: Option<f64>,
    hint_amount: Option<f64>,
    /// Jika Some, pending close ini adalah hasil stop ExitAtStop=2 (isi di open bar berikutnya).
    stop_reason: Option<&'static str>,
    /// Jenis order efektif & harga limit/stop (dari formula/config pada bar sinyal).
    order_type: OrderType,
    limit_price: Option<f64>,
    stop_price: Option<f64>,
    /// Bar pertama order eligible dieksekusi.
    target: usize,
    /// Indeks record order di `Sim.orders` dan qty target yang sudah ditetapkan.
    order_id: Option<usize>,
    qty_target: Option<f64>,
    filled_qty: f64,
    /// Masa berlaku: true = tetap pending sampai terisi/batal/expired.
    gtc: bool,
    max_pending_bars: Option<u32>,
}

#[derive(Clone, Debug)]
struct OpenPos {
    qty: f64, // magnitudo positif
    side: Side,
    entry_price: f64,
    entry_ts: i64,
    entry_commission: f64,
    entry_slippage: f64,
    entry_index: usize,
    /// Margin yang ditahan saat entry futures (0 untuk saham biasa).
    margin: f64,
}

struct Sim {
    cfg: BacktestConfig,
    inst: Instrument,
    cash: f64,
    position_qty: f64, // bertanda: >0 long, <0 short
    open: Option<OpenPos>,
    trades: Vec<Trade>,
    total_commission: f64,
    total_slippage: f64,
    allow_position_shrinking: bool,
    max_traded_pct: Option<f64>,
    max_traded_hits: u64,
    settlement_delay_days: usize,
    /// (settle_ts_ms, amount) hasil jual/cover yang belum settle.
    unsettled_cash: Vec<(i64, f64)>,
    early_exit_bars: usize,
    early_exit_days: usize,
    early_exit_fee_pct: f64,
    futures_mode: bool,
    account_margin: f64,
    margin_deposit: f64,
    point_value: f64,
    tick_size: f64,
    min_shares: f64,
    min_pos_value: f64,
    interest_rate_pct: f64,
    commission_mode: Option<u8>,
    interest_earned: f64,
    interest_charged: f64,
    orders: Vec<OrderRecord>,
}

impl Sim {
    fn commission(&self, side: Side, price: f64, qty: f64) -> f64 {
        let model = match self.commission_mode {
            Some(1) => match &self.cfg.commission {
                m @ CommissionModel::Percent { .. } => m.clone(),
                _ => CommissionModel::Percent { buy_pct: 0.15, sell_pct: 0.25, min_fee: 0.0 },
            },
            Some(2) => match &self.cfg.commission {
                m @ CommissionModel::PerShare { .. } => m.clone(),
                _ => CommissionModel::PerShare { per_share: 0.0, min_fee: 0.0 },
            },
            Some(3) => match &self.cfg.commission {
                m @ CommissionModel::Fixed { .. } => m.clone(),
                _ => CommissionModel::Fixed { per_trade: 0.0 },
            },
            _ => self.cfg.commission.clone(),
        };
        model.fee(side, price, qty)
    }

    fn fill_price(&self, side: Side, base: f64) -> f64 {
        let tick = if self.tick_size > 0.0 {
            self.tick_size
        } else {
            self.inst.tick_for_price(base)
        };
        let p = self.cfg.slippage.adjust(side, base, tick);
        if p.is_finite() && p > 0.0 {
            if self.tick_size > 0.0 {
                ab_core::round_to_tick(p, self.tick_size)
            } else {
                p
            }
        } else {
            base
        }
    }

    fn is_flat(&self) -> bool {
        self.position_qty == 0.0
    }

    fn equity_at(&self, price: f64) -> f64 {
        if self.futures_mode {
            if let Some(op) = &self.open {
                let unreal = match op.side {
                    Side::Buy => (price - op.entry_price) * op.qty * self.point_value,
                    Side::Sell => (op.entry_price - price) * op.qty * self.point_value,
                };
                return self.cash + op.margin + unreal;
            }
        }
        self.cash + self.position_qty * price
    }

    fn settle_cash(&mut self, now_ts: i64) {
        if self.unsettled_cash.is_empty() {
            return;
        }
        let mut still = Vec::new();
        for (settle_ts, amt) in self.unsettled_cash.drain(..) {
            if now_ts >= settle_ts {
                self.cash += amt;
            } else {
                still.push((settle_ts, amt));
            }
        }
        self.unsettled_cash = still;
    }

    fn add_settleable_cash(&mut self, amount: f64, trade_ts: i64) {
        if self.settlement_delay_days == 0 || amount <= 0.0 {
            self.cash += amount;
        } else {
            let settle_ts = trade_ts + (self.settlement_delay_days as i64) * 86_400_000;
            self.unsettled_cash.push((settle_ts, amount));
        }
    }

    fn apply_max_traded(&mut self, qty: f64, fill_bar_volume: f64, lot: f64) -> f64 {
        let Some(pct) = self.max_traded_pct else { return qty; };
        if !(pct > 0.0) || !fill_bar_volume.is_finite() || fill_bar_volume <= 0.0 {
            return qty;
        }
        let max_qty = ((fill_bar_volume * pct / 100.0) / lot).floor() * lot;
        let max_qty = max_qty.max(0.0);
        if qty > max_qty + 1e-9 {
            self.max_traded_hits += 1;
            return max_qty;
        }
        qty
    }

    /// Hitung kuantitas (dibulatkan ke lot) untuk membuka posisi.
    fn calc_qty(
        &self,
        fill_price: f64,
        hint_pct: Option<f64>,
        hint_amount: Option<f64>,
    ) -> f64 {
        let lot = if self.futures_mode {
            1.0
        } else if self.inst.lot_size > 0 {
            self.inst.lot_size as f64
        } else {
            1.0
        };
        if fill_price <= 0.0 {
            return 0.0;
        }
        // Prioritas: hint formula (PositionSize) > konfigurasi sizing.
        if let Some(pct) = hint_pct {
            let budget = self.cash * (pct / 100.0).max(0.0);
            return self.qty_from_budget(budget, fill_price, lot);
        }
        if let Some(amount) = hint_amount {
            return self.qty_from_budget(amount.max(0.0), fill_price, lot);
        }
        match &self.cfg.sizing {
            SizingModel::FixedShares { shares } => {
                let s = shares.max(0.0);
                if s >= lot {
                    (s / lot).floor() * lot
                } else {
                    s.floor()
                }
            }
            SizingModel::FixedCapital { amount } => self.qty_from_budget(amount.max(0.0), fill_price, lot),
            SizingModel::PercentEquity { pct } => {
                self.qty_from_budget(self.cash * (pct / 100.0).max(0.0), fill_price, lot)
            }
        }
    }

    fn qty_from_budget(&self, budget: f64, fill_price: f64, lot: f64) -> f64 {
        let mut qty = (budget / fill_price / lot).floor() * lot;
        // Untuk order beli: pastikan total biaya (harga + komisi) <= kas.
        // Asumsi side beli; untuk short pembukaan, kas bertambah sehingga longgar.
        if self.allow_position_shrinking {
            let mut guard = 0;
            while qty > 0.0 && guard < 1_000_000 {
                let fee = self.commission(Side::Buy, fill_price, qty);
                if fill_price * qty + fee <= self.cash + 1e-6 {
                    break;
                }
                qty -= lot;
                guard += 1;
            }
        }
        qty.max(0.0)
    }

    /// Buka posisi atau tambah qty ke posisi existing searah (partial fill lanjutan).
    /// `qty` sudah dalam satuan lot yang benar.
    fn open_position_qty(
        &mut self,
        kind: PendingKind,
        base: f64,
        ts: i64,
        bar_idx: usize,
        qty: f64,
    ) -> bool {
        let (side, sign) = match kind {
            PendingKind::OpenLong => (Side::Buy, 1.0),
            PendingKind::OpenShort => (Side::Sell, -1.0),
            _ => return false,
        };
        if !(qty.is_finite() && qty > 0.0) {
            return false;
        }
        if let Some(op) = &self.open {
            if op.side != side {
                return false;
            }
        }
        let fill = self.fill_price(side, base);
        if !(fill.is_finite() && fill > 0.0) {
            return false;
        }
        let fee = self.commission(side, fill, qty);
        let slip_cost = (fill - base).abs() * qty;
        let margin = if self.futures_mode {
            let per_contract = if self.margin_deposit > 0.0 {
                self.margin_deposit
            } else {
                fill * self.account_margin / 100.0
            };
            per_contract * qty
        } else {
            0.0
        };
        if self.futures_mode {
            let need = margin + fee;
            if need > self.cash + 1e-6 {
                return false;
            }
            self.cash -= need;
        } else if side == Side::Buy {
            let total = fill * qty + fee;
            if total > self.cash + 1e-6 {
                return false;
            }
            self.cash -= total;
        } else {
            let proceeds = fill * qty - fee;
            self.add_settleable_cash(proceeds, ts);
        }
        match self.open.as_mut() {
            Some(op) => {
                // Tambah ke posisi existing: harga entry rata-rata tertimbang.
                let total_qty = op.qty + qty;
                op.entry_price = (op.entry_price * op.qty + fill * qty) / total_qty;
                op.qty = total_qty;
                op.entry_commission += fee;
                op.entry_slippage += slip_cost;
                op.margin += margin;
            }
            None => {
                self.open = Some(OpenPos {
                    qty,
                    side,
                    entry_price: fill,
                    entry_ts: ts,
                    entry_commission: fee,
                    entry_slippage: slip_cost,
                    entry_index: bar_idx,
                    margin,
                });
            }
        }
        self.position_qty = sign * self.open.as_ref().map(|o| o.qty).unwrap_or(0.0);
        self.total_commission += fee;
        self.total_slippage += slip_cost;
        true
    }

    fn close_position(&mut self, base: f64, ts: i64, bar_idx: usize, reason: &str) {
        self.close_position_qty(base, ts, bar_idx, reason, None);
    }

    /// Tutup sebagian (`qty_opt = Some`) atau seluruh posisi. Trade dicatat per
    /// potongan exit; komisi entry dialokasikan proporsional terhadap qty.
    fn close_position_qty(
        &mut self,
        base: f64,
        ts: i64,
        bar_idx: usize,
        reason: &str,
        qty_opt: Option<f64>,
    ) -> f64 {
        let Some(op) = self.open.clone() else {
            return 0.0;
        };
        if self.is_flat() {
            return 0.0;
        }
        let qty = qty_opt.unwrap_or(op.qty).min(op.qty);
        if !(qty.is_finite() && qty > 0.0) {
            return 0.0;
        }
        let frac = (qty / op.qty).clamp(0.0, 1.0);
        let close_side = match op.side {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        };
        let fill = self.fill_price(close_side, base);
        let mut fee = self.commission(close_side, fill, qty);
        let held_bars = bar_idx.saturating_sub(op.entry_index);
        let held_days = ((ts - op.entry_ts) / 86_400_000).max(0) as usize;
        let early = (self.early_exit_bars > 0 && held_bars < self.early_exit_bars)
            || (self.early_exit_days > 0 && held_days < self.early_exit_days);
        if early && self.early_exit_fee_pct > 0.0 {
            let early_fee = fill * qty * self.early_exit_fee_pct / 100.0;
            if early_fee.is_finite() && early_fee > 0.0 {
                fee += early_fee;
            }
        }
        let slip_cost = (fill - base).abs() * qty;
        let gross = if self.futures_mode {
            match op.side {
                Side::Buy => (fill - op.entry_price) * qty * self.point_value,
                Side::Sell => (op.entry_price - fill) * qty * self.point_value,
            }
        } else {
            match op.side {
                Side::Buy => (fill - op.entry_price) * qty,
                Side::Sell => (op.entry_price - fill) * qty,
            }
        };
        if self.futures_mode {
            self.cash += op.margin * frac + gross - fee;
        } else {
            match op.side {
                Side::Buy => {
                    let proceeds = fill * qty - fee;
                    self.add_settleable_cash(proceeds, ts);
                }
                Side::Sell => {
                    self.cash -= fill * qty + fee;
                }
            }
        }
        let entry_commission_part = op.entry_commission * frac;
        let entry_slip_part = op.entry_slippage * frac;
        let commission = entry_commission_part + fee;
        let pnl = gross - commission;
        let denom = op.entry_price * qty;
        let pnl_pct = if denom > 0.0 { pnl / denom } else { 0.0 };
        self.trades.push(Trade {
            id: self.trades.len() + 1,
            side: match op.side {
                Side::Buy => "long".into(),
                Side::Sell => "short".into(),
            },
            qty,
            entry_ts: op.entry_ts,
            exit_ts: ts,
            entry_price: op.entry_price,
            exit_price: fill,
            pnl: finite(pnl),
            pnl_pct: finite(pnl_pct),
            commission: finite(commission),
            slippage: finite(entry_slip_part + slip_cost),
            bars_held: held_bars,
            exit_reason: reason.into(),
            exit_reason_code: exit_reason_code(reason),
            symbol: None,
            leg_index: None,
            leg_count: None,
            avg_entry_price: None,
        });
        self.total_commission += fee;
        self.total_slippage += slip_cost;
        let remain = op.qty - qty;
        if remain <= 1e-9 {
            self.position_qty = 0.0;
            self.open = None;
        } else if let Some(o) = self.open.as_mut() {
            o.qty = remain;
            o.entry_commission -= entry_commission_part;
            o.entry_slippage -= entry_slip_part;
            o.margin -= o.margin * frac;
            self.position_qty = match o.side {
                Side::Buy => o.qty,
                Side::Sell => -o.qty,
            };
        }
        qty
    }

}

fn finite(x: f64) -> f64 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

pub(crate) fn exit_reason_code(reason: &str) -> u8 {
    match reason {
        "stop_loss" | "max_loss" => 2,
        "take_profit" | "profit_target" => 3,
        "trailing_stop" => 4,
        "nbar_stop" => 5,
        "ruin" | "ruin_stop" => 6,
        // regular: signal, end_of_data, scale_out, rotation, dll.
        _ => 1,
    }
}

fn decide(sig: &SignalSet, t: usize, pos_qty: f64) -> Option<PendingKind> {
    if pos_qty == 0.0 {
        if sig.entry_long.get(t).copied().unwrap_or(false) {
            Some(PendingKind::OpenLong)
        } else if sig.entry_short.get(t).copied().unwrap_or(false) {
            Some(PendingKind::OpenShort)
        } else {
            None
        }
    } else if pos_qty > 0.0 {
        if sig.exit_long.get(t).copied().unwrap_or(false) {
            Some(PendingKind::CloseLong)
        } else if sig.directives.reverse_signal_forces_exit && sig.entry_short.get(t).copied().unwrap_or(false) {
            Some(PendingKind::CloseLong)
        } else {
            None
        }
    } else {
        if sig.exit_short.get(t).copied().unwrap_or(false) {
            Some(PendingKind::CloseShort)
        } else if sig.directives.reverse_signal_forces_exit && sig.entry_long.get(t).copied().unwrap_or(false) {
            Some(PendingKind::CloseShort)
        } else {
            None
        }
    }
}

fn hint_at(sig: &SignalSet, t: usize) -> (Option<f64>, Option<f64>) {
    let pct = sig
        .position_pct
        .as_ref()
        .and_then(|v| v.get(t).copied())
        .filter(|x| x.is_finite());
    let amt = sig
        .position_amount
        .as_ref()
        .and_then(|v| v.get(t).copied())
        .filter(|x| x.is_finite());
    (pct, amt)
}

fn delay_index(kind: PendingKind) -> usize {
    match kind {
        PendingKind::OpenLong => 0,
        PendingKind::CloseLong => 1,
        PendingKind::OpenShort => 2,
        PendingKind::CloseShort => 3,
    }
}

/// Harga eksekusi per sisi dari formula (BuyPrice/SellPrice/ShortPrice/CoverPrice),
/// fallback ke harga timing engine bila tidak diset/tidak valid di bar tsb.
/// Jika `bound_bar` Some, harga kustom dijepit ke [Low,High] bar tsb (PriceBoundChecking).
fn resolve_order_config(sig: &SignalSet, cfg: &BacktestConfig) -> OrderExecutionConfig {
    let mut oc = cfg.order_execution.clone().unwrap_or_default();
    let d = &sig.directives;
    if let Some(v) = d.order_type {
        oc.order_type = OrderType::from_code(v as f64).unwrap_or(OrderType::Market);
    }
    if let Some(v) = d.time_in_force {
        oc.time_in_force = if v != 0 { TimeInForce::Gtc } else { TimeInForce::Day };
    }
    if let Some(v) = d.max_volume_pct {
        oc.max_volume_pct = Some(v);
    }
    if let Some(v) = d.min_fill_qty {
        oc.min_fill_qty = Some(v);
    }
    if let Some(v) = d.allow_partial_fills {
        oc.allow_partial_fills = v;
    }
    if let Some(v) = d.max_pending_bars {
        oc.max_pending_bars = Some(v);
    }
    oc
}

fn side_order_arrays(
    sig: &SignalSet,
    kind: PendingKind,
    _idx: usize,
) -> (Option<&Vec<f64>>, Option<&Vec<f64>>, Option<&Vec<f64>>) {
    match kind {
        PendingKind::OpenLong => (
            sig.buy_order_type.as_ref(),
            sig.buy_limit_price.as_ref(),
            sig.buy_stop_price.as_ref(),
        ),
        PendingKind::CloseLong => (
            sig.sell_order_type.as_ref(),
            sig.sell_limit_price.as_ref(),
            sig.sell_stop_price.as_ref(),
        ),
        PendingKind::OpenShort => (
            sig.short_order_type.as_ref(),
            sig.short_limit_price.as_ref(),
            sig.short_stop_price.as_ref(),
        ),
        PendingKind::CloseShort => (
            sig.cover_order_type.as_ref(),
            sig.cover_limit_price.as_ref(),
            sig.cover_stop_price.as_ref(),
        ),
    }
}

fn order_spec_at(
    sig: &SignalSet,
    kind: PendingKind,
    idx: usize,
    oc: &OrderExecutionConfig,
) -> (OrderType, Option<f64>, Option<f64>) {
    let (tarr, larr, sarr) = side_order_arrays(sig, kind, idx);
    let ot = tarr
        .and_then(|v| v.get(idx).copied())
        .and_then(OrderType::from_code)
        .unwrap_or(oc.order_type);
    let limit = larr
        .and_then(|v| v.get(idx).copied())
        .filter(|x| x.is_finite() && *x > 0.0);
    let stop = sarr
        .and_then(|v| v.get(idx).copied())
        .filter(|x| x.is_finite() && *x > 0.0);
    (ot, limit, stop)
}

fn side_of_kind(kind: PendingKind) -> Side {
    match kind {
        PendingKind::OpenLong | PendingKind::CloseShort => Side::Buy,
        PendingKind::OpenShort | PendingKind::CloseLong => Side::Sell,
    }
}

/// Buat `Pending` (order) lengkap dengan record audit di `sim.orders`.
#[allow(clippy::too_many_arguments)]
fn make_pending(
    sim: &mut Sim,
    sig: &SignalSet,
    oc: &OrderExecutionConfig,
    kind: PendingKind,
    hint_pct: Option<f64>,
    hint_amount: Option<f64>,
    stop_reason: Option<&'static str>,
    signal_t: usize,
    target: usize,
    created_ts: i64,
    symbol: Option<String>,
) -> Pending {
    // Order stop ExitAtStop=2 selalu market di open bar berikutnya.
    let (ot, limit, stop) = if stop_reason.is_some() {
        (OrderType::Market, None, None)
    } else {
        order_spec_at(sig, kind, signal_t, oc)
    };
    let purpose = if stop_reason.is_some() {
        "stop"
    } else if kind.is_open() {
        "entry"
    } else {
        "exit"
    };
    let side = match side_of_kind(kind) {
        Side::Buy => "buy",
        Side::Sell => "sell",
    };
    let order_id = sim.orders.len();
    sim.orders.push(OrderRecord {
        id: order_id + 1,
        symbol,
        side: side.into(),
        purpose: purpose.into(),
        order_type: ot,
        state: OrderState::Pending,
        qty: 0.0,
        filled_qty: 0.0,
        limit_price: limit,
        stop_price: stop,
        created_ts,
        last_fill_ts: None,
        avg_fill_price: 0.0,
        fills: Vec::new(),
        reason: String::new(),
    });
    Pending {
        kind,
        hint_pct,
        hint_amount,
        stop_reason,
        order_type: ot,
        limit_price: limit,
        stop_price: stop,
        target,
        order_id: Some(order_id),
        qty_target: None,
        filled_qty: 0.0,
        gtc: oc.time_in_force == TimeInForce::Gtc,
        max_pending_bars: oc.max_pending_bars,
    }
}

fn record_fill(
    sim: &mut Sim,
    order_id: usize,
    ts: i64,
    qty: f64,
    price: f64,
    commission: f64,
    slippage: f64,
    state: OrderState,
) {
    if let Some(o) = sim.orders.get_mut(order_id) {
        o.filled_qty += qty;
        o.last_fill_ts = Some(ts);
        let total = o.filled_qty;
        if total > 0.0 {
            o.avg_fill_price = (o.avg_fill_price * (total - qty) + price * qty) / total;
        }
        o.fills.push(FillRecord { ts, qty, price, commission, slippage });
        if o.filled_qty + 1e-9 >= o.qty {
            o.state = OrderState::Filled;
        } else {
            o.state = state;
        }
    }
}

fn finish_order(sim: &mut Sim, order_id: usize, state: OrderState, reason: &str) {
    if let Some(o) = sim.orders.get_mut(order_id) {
        if o.state != OrderState::Filled {
            o.state = state;
            if !reason.is_empty() {
                o.reason = reason.into();
            }
        }
    }
}

/// Proses satu order pada bar `t`. Mengembalikan `true` bila order tetap
/// pending untuk bar berikutnya (GTC dan belum penuh/expired).
#[allow(clippy::too_many_arguments)]
fn process_order(
    sim: &mut Sim,
    mut p: Pending,
    sig: &SignalSet,
    oc: &OrderExecutionConfig,
    bar: &Bar,
    t: usize,
    price_at_open: bool,
    force_market_open: bool,
) -> Option<Pending> {
    // Cek umur order (GTC).
    if t > p.target {
        if let Some(maxb) = p.max_pending_bars {
            if (t - p.target) as u32 >= maxb {
                if let Some(id) = p.order_id {
                    finish_order(sim, id, OrderState::Expired, "max_pending_bars");
                }
                return None;
            }
        }
    }
    let order_id = p.order_id;
    let side = side_of_kind(p.kind);
    let kind_idx = p.target.max(t);
    let fallback = if force_market_open {
        bar.open
    } else if price_at_open {
        bar.open
    } else {
        bar.close
    };
    let base = if force_market_open {
        if bar.open.is_finite() && bar.open > 0.0 { Some(bar.open) } else { None }
    } else {
        let bound = if sig.directives.price_bound_checking { Some(bar) } else { None };
        let fb = price_for_kind(sig, p.kind, t, fallback, bound);
        if !(fb.is_finite() && fb > 0.0) {
            None
        } else {
            crate::execution::match_price(side, p.order_type, p.limit_price, p.stop_price, bar, fb)
        }
    };
    let Some(base) = base else {
        // Tidak tersentuh di bar ini.
        if p.gtc {
            return Some(p);
        }
        if let Some(id) = order_id {
            finish_order(sim, id, OrderState::Expired, "not_filled");
        }
        return None;
    };
    let _ = kind_idx;

    let lot = if sim.futures_mode {
        1.0
    } else if sim.inst.lot_size > 0 {
        sim.inst.lot_size as f64
    } else {
        1.0
    };
    let mut progressed = false;
    if p.kind.is_open() {
        // Tentukan qty target saat percobaan fill pertama.
        if p.qty_target.is_none() {
            let fill_px = sim.fill_price(side, base);
            let mut target = sim.calc_qty(fill_px, p.hint_pct, p.hint_amount);
            target = sim.apply_max_traded(target, bar.volume, lot);
            if target > 0.0 {
                if sim.min_shares > 0.0 && target < sim.min_shares - 1e-9 {
                    target = 0.0;
                }
                if sim.min_pos_value > 0.0 && fill_px * target < sim.min_pos_value - 1e-9 {
                    target = 0.0;
                }
            }
            if target <= 0.0 {
                if let Some(id) = order_id {
                    finish_order(sim, id, OrderState::Rejected, "qty_tidak_valid_atau_kas_kurang");
                }
                return None;
            }
            p.qty_target = Some(target);
            if let Some(id) = order_id {
                if let Some(o) = sim.orders.get_mut(id) {
                    o.qty = target;
                }
            }
        }
        let target = p.qty_target.unwrap_or(0.0);
        let remaining = (target - p.filled_qty).max(0.0);
        if remaining <= 1e-9 {
            if let Some(id) = order_id {
                finish_order(sim, id, OrderState::Filled, "");
            }
            return None;
        }
        let qty = crate::execution::fill_qty(
            remaining,
            bar.volume,
            oc.max_volume_pct,
            oc.min_fill_qty,
            oc.allow_partial_fills,
            lot,
        );
        if qty > 0.0 && sim.open_position_qty(p.kind, base, bar.ts, t, qty) {
            progressed = true;
            p.filled_qty += qty;
            let fill_px = sim.fill_price(side, base);
            let fee = sim.commission(side, fill_px, qty);
            let slip = (fill_px - base).abs() * qty;
            if let Some(id) = order_id {
                record_fill(
                    sim,
                    id,
                    bar.ts,
                    qty,
                    fill_px,
                    fee,
                    slip,
                    if p.filled_qty + 1e-9 >= target {
                        OrderState::Filled
                    } else {
                        OrderState::PartiallyFilled
                    },
                );
            }
            if p.filled_qty + 1e-9 >= target {
                return None;
            }
        }
    } else {
        // Exit: qty target = qty posisi saat percobaan pertama (kecuali sudah ditetapkan).
        let Some(op) = sim.open.clone() else {
            if let Some(id) = order_id {
                finish_order(sim, id, OrderState::Cancelled, "posisi_sudah_tutup");
            }
            return None;
        };
        if p.qty_target.is_none() {
            p.qty_target = Some(op.qty);
            if let Some(id) = order_id {
                if let Some(o) = sim.orders.get_mut(id) {
                    o.qty = op.qty;
                }
            }
        }
        let target = p.qty_target.unwrap_or(op.qty).min(op.qty);
        let remaining = (target - p.filled_qty).max(0.0);
        if remaining <= 1e-9 {
            if let Some(id) = order_id {
                finish_order(sim, id, OrderState::Filled, "");
            }
            return None;
        }
        let qty = crate::execution::fill_qty(
            remaining,
            bar.volume,
            oc.max_volume_pct,
            oc.min_fill_qty,
            oc.allow_partial_fills,
            lot,
        );
        if qty > 0.0 {
            let reason = p.stop_reason.unwrap_or("signal");
            let closed = if oc.allow_partial_fills {
                sim.close_position_qty(base, bar.ts, t, reason, Some(qty))
            } else {
                sim.close_position(base, bar.ts, t, reason);
                sim.trades.last().map(|tr| tr.qty).unwrap_or(0.0)
            };
            if closed > 0.0 {
                progressed = true;
                p.filled_qty += closed;
                let fill_px = sim.fill_price(side, base);
                let fee = sim.commission(side, fill_px, closed);
                let slip = (fill_px - base).abs() * closed;
                if let Some(id) = order_id {
                    record_fill(
                        sim,
                        id,
                        bar.ts,
                        closed,
                        fill_px,
                        fee,
                        slip,
                        if p.filled_qty + 1e-9 >= target {
                            OrderState::Filled
                        } else {
                            OrderState::PartiallyFilled
                        },
                    );
                }
                if p.filled_qty + 1e-9 >= target {
                    return None;
                }
            }
        }
    }

    let _ = progressed;
    if p.gtc {
        if let Some(maxb) = p.max_pending_bars {
            if (t - p.target) as u32 + 1 >= maxb {
                if let Some(id) = order_id {
                    finish_order(sim, id, OrderState::Expired, "max_pending_bars");
                }
                return None;
            }
        }
        return Some(p);
    }
    // Day: sisa yang belum terisi kedaluwarsa di akhir bar.
    if let Some(id) = order_id {
        let state = if p.filled_qty > 0.0 {
            OrderState::PartiallyFilled
        } else {
            OrderState::Expired
        };
        finish_order(sim, id, state, if p.filled_qty > 0.0 { "sisa_expired" } else { "not_filled" });
        if state == OrderState::PartiallyFilled {
            if let Some(o) = sim.orders.get_mut(id) {
                o.state = OrderState::Expired;
            }
        }
    }
    None
}

fn price_for_kind(sig: &SignalSet, kind: PendingKind, t: usize, fallback: f64, bound_bar: Option<&Bar>) -> f64 {
    let arr = match kind {
        PendingKind::OpenLong => &sig.buy_price,
        PendingKind::CloseLong => &sig.sell_price,
        PendingKind::OpenShort => &sig.short_price,
        PendingKind::CloseShort => &sig.cover_price,
    };
    let raw = match arr.as_ref().and_then(|v| v.get(t).copied()) {
        Some(p) if p.is_finite() && p > 0.0 => p,
        _ => return fallback,
    };
    if let Some(b) = bound_bar {
        let lo = b.low;
        let hi = b.high;
        if lo.is_finite() && hi.is_finite() && lo > 0.0 && hi > 0.0 {
            return raw.clamp(lo.min(hi), lo.max(hi));
        }
    }
    raw
}

/// State ratchet untuk satu trailing stop (satu slot per `StopSpec`).
#[derive(Clone, Debug, Default)]
pub(crate) struct RatchetSlot {
    /// High tertinggi (long) / low terendah (short) sejak entry.
    pub(crate) extreme: f64,
    /// Level stop yang berlaku untuk bar berikutnya (hanya menguat).
    pub(crate) stop: Option<f64>,
    /// True setelah ActivationFloor terpenuhi (atau tanpa floor).
    pub(crate) active: bool,
}

/// State ratchet per posisi terbuka. Disimpan di luar leg agar bertahan saat
/// scale-in/scale-out, dan dibuat baru saat posisi dibuka.
#[derive(Clone, Debug)]
pub(crate) struct RatchetBook {
    pub(crate) side: Side,
    pub(crate) entry: f64,
    pub(crate) entry_index: usize,
    /// Sejajar dengan `sig.directives.stops`; hanya slot trailing yang diisi.
    pub(crate) slots: Vec<RatchetSlot>,
}

/// Jarak stop terakhir yang sudah diketahui SEBELUM bar `index` (tanpa look-ahead).
fn prev_amount(spec: &StopSpec, index: usize) -> Option<f64> {
    for j in (0..index.min(spec.amount.len())).rev() {
        let d = spec.amount[j];
        if d.is_finite() && d > 0.0 {
            return Some(d);
        }
    }
    None
}

/// Level kandidat trailing dari harga ekstrem dan jarak `d`. `None` bila jarak
/// tidak valid (NaN/0 = trailing tidak di-update pada bar itu).
fn trailing_level(spec: &StopSpec, side: Side, extreme: f64, d: f64) -> Option<f64> {
    if !d.is_finite() || d <= 0.0 {
        return None;
    }
    let raw = match (side, spec.mode) {
        (Side::Buy, StopMode::Percent) => extreme * (1.0 - d / 100.0),
        (Side::Sell, StopMode::Percent) => extreme * (1.0 + d / 100.0),
        (Side::Buy, StopMode::Point) => extreme - d,
        (Side::Sell, StopMode::Point) => extreme + d,
        _ => return None,
    };
    if raw.is_finite() && raw > 0.0 { Some(raw) } else { None }
}

impl RatchetBook {
    pub(crate) fn new(sig: &SignalSet, side: Side, entry: f64, entry_index: usize) -> Self {
        let slots = sig
            .directives
            .stops
            .iter()
            .map(|spec| {
                let mut slot = RatchetSlot { extreme: entry, stop: None, active: false };
                if spec.kind == StopKind::Trailing {
                    // Seed stop awal dari jarak yang sudah diketahui sebelum entry.
                    let d0 = if spec.volatile {
                        prev_amount(spec, entry_index)
                    } else {
                        spec.amount.get(entry_index).copied().filter(|x| x.is_finite() && *x > 0.0)
                    };
                    if let Some(d) = d0 {
                        slot.stop = trailing_level(spec, side, entry, d);
                    }
                    let floor = spec.activation_floor.unwrap_or(0.0);
                    slot.active = !(floor > 0.0);
                }
                slot
            })
            .collect();
        RatchetBook { side, entry, entry_index, slots }
    }
}

/// Majukan ratchet di akhir bar `t`: high/low bar `t` dan jarak `amount[t]`
/// dipakai untuk menentukan stop yang berlaku mulai bar `t+1`.
pub(crate) fn advance_ratchet(sig: &SignalSet, book: &mut RatchetBook, bars: &[Bar], t: usize) {
    let Some(bar) = bars.get(t) else { return };
    for (i, spec) in sig.directives.stops.iter().enumerate() {
        if spec.kind != StopKind::Trailing {
            continue;
        }
        let Some(slot) = book.slots.get_mut(i) else { continue };
        match book.side {
            Side::Buy => {
                if bar.high.is_finite() {
                    slot.extreme = slot.extreme.max(bar.high);
                }
            }
            Side::Sell => {
                if bar.low.is_finite() {
                    slot.extreme = slot.extreme.min(bar.low);
                }
            }
        }
        let d = if spec.volatile {
            spec.amount.get(t).copied()
        } else {
            spec.amount.get(book.entry_index).copied()
        };
        // Belum ada seed (mis. indikator warmup di bar entry) -> seed dari entry.
        if slot.stop.is_none() {
            if let Some(d) = d {
                slot.stop = trailing_level(spec, book.side, book.entry, d);
            }
        }
        // Aktivasi: trailing baru ratchet setelah profit mencapai ActivationFloor.
        if !slot.active {
            let floor = spec.activation_floor.unwrap_or(0.0);
            if floor <= 0.0 {
                slot.active = true;
            } else {
                let favorable = match book.side {
                    Side::Buy => slot.extreme - book.entry,
                    Side::Sell => book.entry - slot.extreme,
                };
                let need = match spec.mode {
                    StopMode::Percent => book.entry * floor / 100.0,
                    StopMode::Point => floor,
                    StopMode::Bars => f64::INFINITY,
                };
                if favorable >= need - 1e-12 {
                    slot.active = true;
                }
            }
        }
        if slot.active {
            if let Some(d) = d {
                if let Some(cand) = trailing_level(spec, book.side, slot.extreme, d) {
                    slot.stop = Some(match (slot.stop, book.side) {
                        (Some(prev), Side::Buy) => prev.max(cand),
                        (Some(prev), Side::Sell) => prev.min(cand),
                        (None, _) => cand,
                    });
                }
            }
        }
    }
}

fn ensure_book(
    sig: &SignalSet,
    book: &mut Option<RatchetBook>,
    op: Option<&OpenPos>,
) {
    match op {
        None => *book = None,
        Some(op) => {
            let same = book
                .as_ref()
                .map(|b| b.side == op.side && b.entry_index == op.entry_index)
                .unwrap_or(false);
            if !same {
                *book = Some(RatchetBook::new(sig, op.side, op.entry_price, op.entry_index));
            }
        }
    }
}

fn hold_blocks_exit(sig: &SignalSet, op: &OpenPos, t: usize, bar_ts: i64) -> bool {
    if sig.directives.hold_min_bars > 0 {
        let held = t.saturating_sub(op.entry_index);
        if held < sig.directives.hold_min_bars {
            return true;
        }
    }
    if sig.directives.hold_min_days > 0 {
        let days = ((bar_ts - op.entry_ts) / 86_400_000).max(0) as usize;
        if days < sig.directives.hold_min_days {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StopHit {
    pub fill_price: f64,
    pub reason: &'static str,
    pub code: u8,
    /// true = trigger intrabar tapi isi di open bar berikutnya (ExitAtStop=2).
    pub defer_next_open: bool,
    pub reentry_delay: usize,
}

fn stop_amount(spec: &StopSpec, t: usize, entry_index: usize) -> f64 {
    let idx = if spec.volatile {
        t
    } else {
        entry_index.min(spec.amount.len().saturating_sub(1))
    };
    spec.amount.get(idx).copied().unwrap_or(f64::NAN)
}

fn stop_valid(spec: &StopSpec, held: usize) -> bool {
    if let Some(vf) = spec.valid_from {
        if held < vf {
            return false;
        }
    }
    if let Some(vt) = spec.valid_to {
        if held > vt {
            return false;
        }
    }
    true
}

fn activation_floor_reached(spec: &StopSpec, side: Side, entry: f64, bar: &Bar) -> bool {
    let Some(floor) = spec.activation_floor else {
        return true;
    };
    if floor <= 0.0 {
        return true;
    }
    let favorable = match side {
        Side::Buy => bar.high - entry,
        Side::Sell => entry - bar.low,
    };
    let need = match spec.mode {
        StopMode::Percent => entry * floor / 100.0,
        StopMode::Point => floor,
        StopMode::Bars => return true,
    };
    favorable >= need - 1e-12
}

/// Level harga stop pada bar `t` untuk stop tetap (loss/profit). `None` bila
/// tidak aktif pada bar itu.
fn stop_level(spec: &StopSpec, side: Side, entry: f64, _extreme: f64, t: usize, entry_index: usize) -> Option<f64> {
    let amt = stop_amount(spec, t, entry_index);
    if !amt.is_finite() || amt <= 0.0 {
        return None;
    }
    let raw = match (spec.kind, spec.mode) {
        (StopKind::Loss, StopMode::Percent) => match side {
            Side::Buy => entry * (1.0 - amt / 100.0),
            Side::Sell => entry * (1.0 + amt / 100.0),
        },
        (StopKind::Loss, StopMode::Point) => match side {
            Side::Buy => entry - amt,
            Side::Sell => entry + amt,
        },
        (StopKind::Profit, StopMode::Percent) => match side {
            Side::Buy => entry * (1.0 + amt / 100.0),
            Side::Sell => entry * (1.0 - amt / 100.0),
        },
        (StopKind::Profit, StopMode::Point) => match side {
            Side::Buy => entry + amt,
            Side::Sell => entry - amt,
        },
        _ => return None,
    };
    if raw.is_finite() && raw > 0.0 { Some(raw) } else { None }
}

/// Cek apakah harga stop tersentuh. `protective=true`: stop di bawah (long)
/// atau di atas (short); `false`: target profit.
/// ExitAtStop: 0=cek close, isi close; 1=cek High/Low, isi level/gap open; 2=sama cek 1, defer next open.
fn check_exit(side: Side, protective: bool, level: f64, bar: &Bar, exit_at_stop: u8) -> Option<(f64, bool)> {
    if exit_at_stop == 0 {
        let c = bar.close;
        if !c.is_finite() {
            return None;
        }
        let hit = match (side, protective) {
            (Side::Buy, true) => c <= level,
            (Side::Buy, false) => c >= level,
            (Side::Sell, true) => c >= level,
            (Side::Sell, false) => c <= level,
        };
        return if hit { Some((c, false)) } else { None };
    }
    let defer = exit_at_stop == 2;
    let fill = match (side, protective) {
        (Side::Buy, true) => {
            if bar.open.is_finite() && bar.open <= level {
                Some(bar.open)
            } else if bar.low.is_finite() && bar.low <= level {
                Some(level)
            } else {
                None
            }
        }
        (Side::Buy, false) => {
            if bar.open.is_finite() && bar.open >= level {
                Some(bar.open)
            } else if bar.high.is_finite() && bar.high >= level {
                Some(level)
            } else {
                None
            }
        }
        (Side::Sell, true) => {
            if bar.open.is_finite() && bar.open >= level {
                Some(bar.open)
            } else if bar.high.is_finite() && bar.high >= level {
                Some(level)
            } else {
                None
            }
        }
        (Side::Sell, false) => {
            if bar.open.is_finite() && bar.open <= level {
                Some(bar.open)
            } else if bar.low.is_finite() && bar.low <= level {
                Some(level)
            } else {
                None
            }
        }
    };
    fill.map(|p| (p, defer))
}

fn code_to_kind(code: u8) -> Option<StopKind> {
    match code {
        2 => Some(StopKind::Loss),
        3 => Some(StopKind::Profit),
        4 => Some(StopKind::Trailing),
        5 => Some(StopKind::NBar),
        _ => None,
    }
}

fn kind_reason_code(kind: StopKind) -> (u8, &'static str) {
    match kind {
        StopKind::Loss => (2, "stop_loss"),
        StopKind::Profit => (3, "take_profit"),
        StopKind::Trailing => (4, "trailing_stop"),
        StopKind::NBar => (5, "nbar_stop"),
    }
}

/// Evaluasi semua stop aktif untuk posisi terbuka pada bar `t`.
/// Urutan default: ruin(diluar) → loss → profit → trailing → N-bar,
/// bisa diubah lewat SetStopPrecedence.
pub(crate) fn evaluate_stops(
    sig: &SignalSet,
    op: &OpenPos,
    book: Option<&RatchetBook>,
    bars: &[Bar],
    t: usize,
) -> Option<StopHit> {
    let bar = bars.get(t)?;
    let held = t.saturating_sub(op.entry_index);

    for &code in &sig.directives.stop_precedence {
        let Some(kind) = code_to_kind(code) else { continue; };
        match kind {
            StopKind::Loss | StopKind::Trailing => {
                let mut best: Option<(f64, StopHit)> = None;
                for (i, spec) in sig.directives.stops.iter().enumerate() {
                    if spec.kind != kind {
                        continue;
                    }
                    if !stop_valid(spec, held) {
                        continue;
                    }
                    if spec.activation_floor.unwrap_or(0.0) > 0.0 && !activation_floor_reached(spec, op.side, op.entry_price, bar) {
                        // untuk trailing, aktivasi juga dikontrol state ratchet; untuk fixed stop cek di sini
                        if spec.kind != StopKind::Trailing { continue; }
                    }
                    let (level, is_trailing) = match spec.kind {
                        StopKind::Loss => {
                            let Some(level) = stop_level(spec, op.side, op.entry_price, op.entry_price, t, op.entry_index) else {
                                continue;
                            };
                            (level, false)
                        }
                        StopKind::Trailing => {
                            let Some(book) = book.filter(|b| b.side == op.side) else { continue; };
                            let Some(slot) = book.slots.get(i) else { continue; };
                            if !slot.active { continue; }
                            let Some(level) = slot.stop else { continue; };
                            (level, true)
                        }
                        _ => continue,
                    };
                    let Some((base, defer)) = check_exit(op.side, true, level, bar, spec.exit_at_stop) else {
                        continue;
                    };
                    let (rcode, reason) = if is_trailing { (4u8, "trailing_stop") } else { kind_reason_code(kind) };
                    let hit = StopHit {
                        fill_price: base,
                        reason,
                        code: rcode,
                        defer_next_open: defer,
                        reentry_delay: spec.reentry_delay,
                    };
                    let better = match &best {
                        None => true,
                        Some((bl, _)) => {
                            let cmp = match op.side {
                                Side::Buy => level.total_cmp(bl),
                                Side::Sell => bl.total_cmp(&level),
                            };
                            cmp == std::cmp::Ordering::Greater
                        }
                    };
                    if better { best = Some((level, hit)); }
                }
                if let Some((_, hit)) = best { return Some(hit); }
            }
            StopKind::Profit => {
                let mut bestp: Option<(f64, StopHit)> = None;
                for spec in &sig.directives.stops {
                    if spec.kind != StopKind::Profit { continue; }
                    if !stop_valid(spec, held) { continue; }
                    if spec.activation_floor.unwrap_or(0.0) > 0.0 && !activation_floor_reached(spec, op.side, op.entry_price, bar) {
                        continue;
                    }
                    let Some(level) = stop_level(spec, op.side, op.entry_price, op.entry_price, t, op.entry_index) else { continue; };
                    let Some((base, defer)) = check_exit(op.side, false, level, bar, spec.exit_at_stop) else { continue; };
                    let hit = StopHit { fill_price: base, reason: "take_profit", code: 3, defer_next_open: defer, reentry_delay: spec.reentry_delay };
                    let better = match &bestp {
                        None => true,
                        Some((bl, _)) => match op.side { Side::Buy => level < *bl, Side::Sell => level > *bl },
                    };
                    if better { bestp = Some((level, hit)); }
                }
                if let Some((_, hit)) = bestp { return Some(hit); }
            }
            StopKind::NBar => {
                for spec in &sig.directives.stops {
                    if spec.kind != StopKind::NBar || spec.mode != StopMode::Bars { continue; }
                    if !stop_valid(spec, held) { continue; }
                    let bars_n = stop_amount(spec, t, op.entry_index);
                    if bars_n.is_finite() && bars_n >= 1.0 {
                        if held >= bars_n.round() as usize && bar.close.is_finite() && bar.close > 0.0 {
                            let (fill, _defer) = match spec.exit_at_stop {
                                0 => (bar.close, false),
                                2 => (bar.close, true), // akan diisi open bar berikutnya oleh caller (pakai flag)
                                _ => (bar.close, false),
                            };
                            // NBar: plan tidak spesifik ExitAtStop-nya; default isi di close seperti sebelumnya.
                            // ExitAtStop=2 -> defer ke next open.
                            let _ = fill;
                            return Some(StopHit {
                                fill_price: bar.close,
                                reason: "nbar_stop",
                                code: 5,
                                defer_next_open: spec.exit_at_stop == 2,
                                reentry_delay: spec.reentry_delay,
                            });
                        }
                    }
                }
            }
        }
    }
    None
}

/// Jalankan backtest. `bars` diharapkan sudah difilter ke rentang tanggal yang diminta.
pub fn run_backtest(
    symbol: &str,
    instrument: &Instrument,
    bars: &[Bar],
    strategy: &StrategySelection,
    config: &BacktestConfig,
    data_source: Option<String>,
    adjusted: bool,
    benchmark: Option<&BarSeries>,
) -> Result<BacktestResult, EngineError> {
    run_backtest_with_series(
        symbol, instrument, bars, strategy, config, data_source, adjusted, benchmark, &[],
    )
}

/// Seperti `run_backtest`, dengan deret simbol lain untuk `Foreign`/`SetForeign`/
/// `AddToComposite`/`StaticVar*` (disimpan pada konteks run, tanpa state global).
#[allow(clippy::too_many_arguments)]
pub fn run_backtest_with_series(
    symbol: &str,
    instrument: &Instrument,
    bars: &[Bar],
    strategy: &StrategySelection,
    config: &BacktestConfig,
    data_source: Option<String>,
    adjusted: bool,
    benchmark: Option<&BarSeries>,
    extra_series: &[BarSeries],
) -> Result<BacktestResult, EngineError> {
    if bars.is_empty() {
        return Err(EngineError::NoData);
    }
    if !(config.initial_cash > 0.0) || !config.initial_cash.is_finite() {
        return Err(EngineError::InvalidCapital);
    }
    let n = bars.len();
    let mut foreign_map: std::collections::HashMap<String, BarSeries> = std::collections::HashMap::new();
    foreign_map.insert(
        symbol.trim().to_ascii_uppercase(),
        BarSeries::new(symbol, adjusted, bars.to_vec()),
    );
    for s in extra_series {
        foreign_map
            .entry(s.symbol.trim().to_ascii_uppercase())
            .or_insert_with(|| s.clone());
    }
    let mut run_state = ab_strategy::RunState::default();
    run_state.action = 5.0; // actionBacktest
    if let StrategySelection::Formula { code, params } = strategy {
        let u = code.to_ascii_uppercase();
        let is_custom_single = u.contains("GETBACKTESTEROBJECT")
            && (u.contains("ACTIONBACKTEST")
                || (!u.contains("ACTIONPORTFOLIO") && u.contains("STATUS")));
        if is_custom_single {
            // Evaluasi sinyal/direktif top-level dengan action indicator agar cabang custom dilewati.
            run_state.action = 1.0;
            let sig = ab_strategy::generate_with_ctx(strategy, symbol, bars, Some(&foreign_map), &mut run_state)?;
            let warnings = run_state.warnings.clone();
            return crate::custom::run_custom_single(
                symbol, instrument, bars, sig, strategy, config, data_source, adjusted, benchmark,
                warnings, code, params,
            );
        }
    }
    let sig = ab_strategy::generate_with_ctx(strategy, symbol, bars, Some(&foreign_map), &mut run_state)?;

    // Direktif formula (SetOption/SetTradeDelays/ApplyStop) -> konfigurasi efektif.
    let mut eff_cfg = config.clone();
    let mut eff_inst = instrument.clone();
    if let Some(eq) = sig.directives.initial_equity {
        eff_cfg.initial_cash = eq;
    }
    if let Some(lot) = sig.directives.round_lot_size {
        eff_inst.lot_size = lot;
    }
    if !(eff_cfg.initial_cash > 0.0) || !eff_cfg.initial_cash.is_finite() {
        return Err(EngineError::InvalidCapital);
    }
    let delays: [usize; 4] = match sig.directives.trade_delays {
        Some(d) => d,
        None => match eff_cfg.execution {
            ab_core::ExecutionTiming::SameClose => [0, 0, 0, 0],
            _ => [1, 1, 1, 1],
        },
    };
    let price_at_open = matches!(eff_cfg.execution, ab_core::ExecutionTiming::NextOpen);

    // Default lama single-symbol: selalu shrink (kompatibel). SetOption override bila eksplisit.
    let allow_position_shrinking = sig.directives.allow_position_shrinking.unwrap_or(true);
    let oc = resolve_order_config(&sig, &eff_cfg);

    let mut sim = Sim {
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

    let mut equity_curve: Vec<EquityPoint> = Vec::with_capacity(n);
    let mut schedule: Vec<Vec<Pending>> = (0..n).map(|_| Vec::new()).collect();
    let mut active_orders: Vec<Pending> = Vec::new();
    let mut book: Option<RatchetBook> = None;
    let mut reentry_blocked_until: usize = 0;

    for t in 0..n {
        let bar = &bars[t];
        // Bunga: kas positif mendapat bunga, pinjaman margin dikenai bunga.
        if sim.interest_rate_pct > 0.0 {
            let daily = sim.interest_rate_pct / 100.0 / 252.0;
            let earned = eff_cfg.initial_cash.max(0.0) * daily;
            sim.interest_earned += earned;
            sim.cash += earned;
            if sim.futures_mode && sim.account_margin < 100.0 && !sim.is_flat() {
                let notional = sim.position_qty.abs() * bar.close * sim.point_value;
                let eq = sim.equity_at(bar.close);
                let loan = (notional - eq).max(0.0);
                let charged = loan * daily;
                sim.interest_charged += charged;
                sim.cash -= charged;
            }
        }
        // Settlement: dana jual yang sudah jatuh tempo menjadi tersedia.
        sim.settle_cash(bar.ts);
        // A. Eksekusi order yang jatuh tempo / masih pending pada bar ini.
        let due = std::mem::take(&mut schedule[t]);
        active_orders.extend(due);
        let mut still_active: Vec<Pending> = Vec::new();
        for p in active_orders.drain(..) {
            if p.target > t {
                still_active.push(p);
                continue;
            }
            let is_close = matches!(p.kind, PendingKind::CloseLong | PendingKind::CloseShort);
            let same_bar = sim.open.as_ref().map(|op| op.entry_index == t).unwrap_or(false);
            if is_close && !sig.directives.allow_same_bar_exit && same_bar {
                if let Some(id) = p.order_id {
                    finish_order(&mut sim, id, OrderState::Cancelled, "same_bar_exit_diblokir");
                }
                continue;
            }
            if let Some(rest) = process_order(&mut sim, p, &sig, &oc, bar, t, price_at_open, p.stop_reason.is_some()) {
                still_active.push(rest);
            }
        }
        active_orders = still_active;
        ensure_book(&sig, &mut book, sim.open.as_ref());

        // A2. Cek stop (ApplyStop) secara intraday pada bar ini, termasuk posisi
        //     yang baru dibuka di open bar ini.
        if let Some(op) = sim.open.clone() {
            let hold_block = hold_blocks_exit(&sig, &op, t, bar.ts);
            let same_bar = op.entry_index == t;
            let allow_exit_now = !hold_block && (sig.directives.allow_same_bar_exit || !same_bar);
            if allow_exit_now {
                if let Some(hit) = evaluate_stops(&sig, &op, book.as_ref(), bars, t) {
                    if hit.defer_next_open {
                        // ExitAtStop=2: isi di open bar berikutnya.
                        let target = t + 1;
                        if target < n {
                            let kind = if op.side == Side::Buy { PendingKind::CloseLong } else { PendingKind::CloseShort };
                            let p = make_pending(
                                &mut sim, &sig, &oc, kind, None, None, Some(hit.reason),
                                t, target, bar.ts, None,
                            );
                            schedule[target].push(p);
                        } else {
                            // Tidak ada bar berikutnya: fallback isi di close bar ini.
                            let base = if hit.fill_price.is_finite() && hit.fill_price > 0.0 { hit.fill_price } else { bar.close };
                            sim.close_position(base, bar.ts, t, hit.reason);
                            ensure_book(&sig, &mut book, sim.open.as_ref());
                        }
                    } else if hit.fill_price.is_finite() && hit.fill_price > 0.0 {
                        sim.close_position(hit.fill_price, bar.ts, t, hit.reason);
                        ensure_book(&sig, &mut book, sim.open.as_ref());
                    }
                    if hit.reentry_delay > 0 {
                        reentry_blocked_until = reentry_blocked_until.max(t + hit.reentry_delay + 1);
                    }
                }
            }
        }

        // B. Keputusan sinyal berdasarkan close bar t.
        if let Some(kind) = decide(&sig, t, sim.position_qty) {
            let blocked_entry = kind.is_open() && t < reentry_blocked_until;
            let blocked_hold = if !kind.is_open() {
                sim.open.as_ref().map(|op| hold_blocks_exit(&sig, op, t, bar.ts)).unwrap_or(false)
            } else { false };
            let blocked_same_bar = if !kind.is_open() {
                !sig.directives.allow_same_bar_exit && sim.open.as_ref().map(|op| op.entry_index == t).unwrap_or(false)
            } else { false };
            if !blocked_entry && !blocked_hold && !blocked_same_bar {
                let (pct, amt) = hint_at(&sig, t);
                let delay = delays[delay_index(kind)];
                if delay == 0 {
                    let skip_last = t + 1 >= n && eff_cfg.close_at_end && kind.is_open();
                    if !skip_last {
                        let p = make_pending(
                            &mut sim, &sig, &oc, kind, pct, amt, None, t, t, bar.ts, None,
                        );
                        // delay 0: market fallback di close bar ini.
                        if let Some(rest) = process_order(&mut sim, p, &sig, &oc, bar, t, false, false) {
                            active_orders.push(rest);
                        }
                        ensure_book(&sig, &mut book, sim.open.as_ref());
                    }
                } else {
                    let target = t + delay;
                    if target < n {
                        let p = make_pending(
                            &mut sim, &sig, &oc, kind, pct, amt, None, t, target, bar.ts, None,
                        );
                        schedule[target].push(p);
                    }
                }
            }
        }

        // B2. Posisi yang baru dibuka di close bar ini mulai punya state ratchet,
        //     lalu ratchet dimajukan dengan data bar t untuk berlaku bar t+1.
        ensure_book(&sig, &mut book, sim.open.as_ref());
        if let Some(b) = book.as_mut() {
            let hold = sim.open.as_ref().map(|op| hold_blocks_exit(&sig, op, t, bar.ts)).unwrap_or(false);
            if !hold {
                advance_ratchet(&sig, b, bars, t);
            }
        }

        // Ruin stop: equity <= 0 => paksa keluar (kecuali DisableRuinStop).
        if !sim.is_flat() && !sig.directives.disable_ruin_stop {
            let eq_now = sim.equity_at(bar.close);
            if eq_now <= 0.0 {
                let base = if bar.close.is_finite() && bar.close > 0.0 { bar.close } else { 0.0 };
                if base > 0.0 {
                    sim.close_position(base, bar.ts, t, "ruin");
                    ensure_book(&sig, &mut book, sim.open.as_ref());
                }
            }
        }

        // C. Force close di bar terakhir (opsional).
        if t + 1 == n && eff_cfg.close_at_end && !sim.is_flat() {
            let base = bar.close;
            if base.is_finite() && base > 0.0 {
                sim.close_position(base, bar.ts, t, "end_of_data");
                ensure_book(&sig, &mut book, sim.open.as_ref());
            }
        }

        // D. Tandai ekuitas pada close bar t.
        let unsettled: f64 = sim.unsettled_cash.iter().map(|(_,a)| *a).sum();
        let equity = sim.equity_at(bar.close) + unsettled;
        equity_curve.push(EquityPoint {
            ts: bar.ts,
            equity: finite(equity),
            drawdown: 0.0,
            cash: finite(sim.cash + unsettled),
            position: finite(sim.position_qty),
            close: bar.close,
            benchmark: None,
        });
    }

    // Benchmark alignment (carry-forward close terakhir <= ts).
    let bench_symbol = benchmark.map(|b| b.symbol.clone());
    let bench_hash = benchmark.map(|b| b.content_hash());
    if let Some(bench) = benchmark {
        if !bench.bars.is_empty() {
            let mut idx = 0usize;
            let mut last: Option<f64> = None;
            // cari base: close terakhir <= ts equity pertama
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

    // Drawdown per titik.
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

    let monthly_returns = compute_monthly(&equity_curve, eff_cfg.initial_cash);
    let yearly_returns = compute_yearly(&equity_curve, eff_cfg.initial_cash);

    let mut metrics = metrics::compute_metrics(
        &equity_curve,
        &sim.trades,
        &eff_cfg,
        bench_hash.as_ref().map(|_| benchmark).flatten(),
        sim.total_commission,
        sim.total_slippage,
    );
    metrics.interest_earned = finite(sim.interest_earned);
    metrics.interest_charged = finite(sim.interest_charged);
    let split_metrics = Some(metrics::compute_split_metrics(
        &equity_curve,
        &sim.trades,
        &eff_cfg,
        bench_hash.as_ref().map(|_| benchmark).flatten(),
        sim.total_commission,
        sim.total_slippage,
    ));

    // Overlays dari formula (NaN -> None).
    let overlays: Vec<OverlaySeries> = sig
        .series
        .iter()
        .map(|(name, vals)| OverlaySeries {
            name: name.clone(),
            values: (0..n)
                .map(|i| vals.get(i).copied().filter(|x| x.is_finite()))
                .collect(),
        })
        .collect();

    // Manifest.
    let series_meta = BarSeries {
        symbol: symbol.to_string(),
        timeframe: "1D".into(),
        adjusted,
        bars: bars.to_vec(),
    };
    let bars_hash = series_meta.content_hash();
    let mut manifest = RunManifest {
        id: String::new(),
        created_at: time::now_ms(),
        engine_version: ENGINE_VERSION.into(),
        app_version: APP_VERSION.into(),
        symbol: symbol.to_string(),
        instrument: eff_inst.clone(),
        bars_hash,
        bars_count: n,
        start_ts: bars[0].ts,
        end_ts: bars[n - 1].ts,
        adjusted,
        data_source,
        strategy: strategy.clone(),
        config: eff_cfg.clone(),
        benchmark_symbol: bench_symbol,
        benchmark_hash: bench_hash,
        warnings: run_state.warnings.clone(),
    };
    manifest.id = manifest.compute_id();

    Ok(BacktestResult {
        manifest,
        metrics,
        equity_curve,
        trades: sim.trades,
        monthly_returns,
        yearly_returns,
        overlays,
        symbol_stats: Vec::new(),
        max_traded_hits: sim.max_traded_hits,
        interest_earned: finite(sim.interest_earned),
        interest_charged: finite(sim.interest_charged),
        split_metrics,
        orders: sim.orders,
        custom_metrics: std::collections::BTreeMap::new(),
    })
}

fn compute_monthly(curve: &[EquityPoint], initial: f64) -> Vec<MonthlyReturn> {
    let mut out = Vec::new();
    let mut prev_equity = initial;
    let mut current_key: Option<(i64, i64)> = None;
    let mut last_equity = initial;
    for p in curve {
        let key = time::year_month(p.ts);
        if current_key != Some(key) {
            if let Some((y, m)) = current_key {
                let ret = if prev_equity > 0.0 { last_equity / prev_equity - 1.0 } else { 0.0 };
                out.push(MonthlyReturn { year: y, month: m, ret: finite(ret) });
                prev_equity = last_equity;
            }
            current_key = Some(key);
        }
        last_equity = p.equity;
    }
    if let Some((y, m)) = current_key {
        let ret = if prev_equity > 0.0 { last_equity / prev_equity - 1.0 } else { 0.0 };
        out.push(MonthlyReturn { year: y, month: m, ret: finite(ret) });
    }
    out
}

fn compute_yearly(curve: &[EquityPoint], initial: f64) -> Vec<YearlyReturn> {
    let mut out = Vec::new();
    let mut prev_equity = initial;
    let mut current_year: Option<i64> = None;
    let mut last_equity = initial;
    for p in curve {
        let (y, _) = time::year_month(p.ts);
        if current_year != Some(y) {
            if let Some(py) = current_year {
                let ret = if prev_equity > 0.0 { last_equity / prev_equity - 1.0 } else { 0.0 };
                out.push(YearlyReturn { year: py, ret: finite(ret) });
                prev_equity = last_equity;
            }
            current_year = Some(y);
        }
        last_equity = p.equity;
    }
    if let Some(y) = current_year {
        let ret = if prev_equity > 0.0 { last_equity / prev_equity - 1.0 } else { 0.0 };
        out.push(YearlyReturn { year: y, ret: finite(ret) });
    }
    out
}

/// Helper publik untuk menghitung komisi (dipakai test/CLI).
pub fn commission_for(model: &CommissionModel, side: Side, price: f64, qty: f64) -> f64 {
    model.fee(side, price, qty)
}

/// Helper publik untuk simulasi slippage.
pub fn slippage_adjust(model: &SlippageModel, side: Side, price: f64, tick: f64) -> f64 {
    model.adjust(side, price, tick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_core::{CommissionModel, ExecutionTiming};

    fn bars_from_closes(closes: &[f64]) -> Vec<Bar> {
        closes
            .iter()
            .enumerate()
            .map(|(i, c)| Bar {
                ts: (i as i64) * 86_400_000 + time::parse_date_ms("2020-01-01").unwrap(),
                open: *c,
                high: *c,
                low: *c,
                close: *c,
                volume: 1_000_000.0,
            })
            .collect()
    }

    fn idx() -> Instrument {
        Instrument::idx("TEST")
    }

    #[test]
    fn buy_hold_accounting() {
        let bars = bars_from_closes(&[100.0, 110.0, 120.0]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let res = run_backtest(
            "TEST",
            &idx(),
            &bars,
            &StrategySelection::Builtin { name: "buy_hold".into(), params: serde_json::json!({}) },
            &cfg,
            None,
            false,
            None,
        )
        .unwrap();
        // 1000000 / 100 = 10000 lembar -> 100 lot; beli di open bar 1 (110): 1000000/110=9090 -> 9000 lembar
        // entry 110*9000=990000, sisa kas 10000; exit 120*9000=1080000; final 1090000.
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert_eq!(tr.side, "long");
        assert!(tr.entry_price == 110.0);
        assert!(tr.exit_price == 120.0);
        assert!((res.equity_curve.last().unwrap().equity - 1_090_000.0).abs() < 1e-6);
        assert!((res.metrics.total_return - 0.09).abs() < 1e-9);
    }

    #[test]
    fn commission_and_slippage_make_loss() {
        let bars = bars_from_closes(&[100.0, 100.0, 100.0, 100.0]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::Percent { buy_pct: 0.15, sell_pct: 0.25, min_fee: 0.0 },
            slippage: SlippageModel::Percent { pct: 0.1 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let res = run_backtest(
            "TEST",
            &idx(),
            &bars,
            &StrategySelection::Builtin { name: "buy_hold".into(), params: serde_json::json!({}) },
            &cfg,
            None,
            false,
            None,
        )
        .unwrap();
        assert!(res.trades[0].pnl < 0.0);
        assert!(res.metrics.total_commission > 0.0);
        assert!(res.metrics.total_slippage > 0.0);
        // kas tidak negatif
        assert!(res.equity_curve.iter().all(|p| p.cash >= -1e-6));
    }

    #[test]
    fn no_lookahead_future_change_does_not_affect_past() {
        let mut bars = vec![];
        let base = 100.0;
        let mut p = base;
        for i in 0..60 {
            p *= if i % 3 == 0 { 1.02 } else { 0.995 };
            bars.push(Bar {
                ts: (i as i64) * 86_400_000 + time::parse_date_ms("2020-01-01").unwrap(),
                open: p,
                high: p,
                low: p,
                close: p,
                volume: 1_000_000.0,
            });
        }
        let mut bars2 = bars.clone();
        for b in bars2.iter_mut().skip(40) {
            b.close *= 1.5;
            b.open *= 1.5;
        }
        let strategy = StrategySelection::Builtin {
            name: "sma_cross".into(),
            params: serde_json::json!({"fast": 3, "slow": 7}),
        };
        let cfg = BacktestConfig {
            close_at_end: false,
            benchmark: None,
            execution: ExecutionTiming::NextOpen,
            ..Default::default()
        };
        let a = run_backtest("TEST", &idx(), &bars, &strategy, &cfg, None, false, None).unwrap();
        let b = run_backtest("TEST", &idx(), &bars2, &strategy, &cfg, None, false, None).unwrap();
        for i in 0..40 {
            assert_eq!(a.equity_curve[i].equity, b.equity_curve[i].equity, "bar {i}");
            assert_eq!(a.equity_curve[i].position, b.equity_curve[i].position, "pos {i}");
        }
    }

    #[test]
    fn short_profit_when_price_falls() {
        let bars = bars_from_closes(&[100.0, 100.0, 90.0, 80.0]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let strategy = StrategySelection::Formula {
            code: "Short = Ref(C, 1) == 100 && BarIndex == 1; Cover = C <= 80;".into(),
            params: Default::default(),
        };
        // Formula di atas memakai BarIndex yang tidak didukung DSL; gunakan builtin formula sederhana:
        let _ = strategy;
        let strategy = StrategySelection::Formula {
            code: "Short = C >= 100; Cover = C <= 80;".into(),
            params: Default::default(),
        };
        let res = run_backtest("TEST", &idx(), &bars, &strategy, &cfg, None, false, None).unwrap();
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].side, "short");
        assert!(res.trades[0].pnl > 0.0);
    }

    fn ohlc_bars(rows: &[(f64, f64, f64, f64)]) -> Vec<Bar> {
        rows.iter()
            .enumerate()
            .map(|(i, (o, h, l, c))| Bar {
                ts: time::parse_date_ms("2020-01-01").unwrap() + (i as i64) * 86_400_000,
                open: *o,
                high: *h,
                low: *l,
                close: *c,
                volume: 1_000_000.0,
            })
            .collect()
    }

    fn no_cost_cfg() -> BacktestConfig {
        BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        }
    }

    fn formula(code: &str) -> StrategySelection {
        StrategySelection::Formula {
            code: code.into(),
            params: Default::default(),
        }
    }

    fn run_f(code: &str, bars: &[Bar], cfg: &BacktestConfig) -> BacktestResult {
        run_backtest("TEST", &idx(), bars, &formula(code), cfg, None, false, None).unwrap()
    }

    #[test]
    fn apply_stop_loss_percent_fills_at_stop_price() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),     // bar 0: sinyal Buy
            (100.0, 102.0, 99.0, 101.0),  // bar 1: entry open 100, low 99 > stop 90
            (95.0, 96.0, 85.0, 88.0),     // bar 2: low 85 <= 90 -> fill di 90
            (88.0, 89.0, 87.0, 88.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 10, True);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert_eq!(tr.entry_price, 100.0);
        assert_eq!(tr.exit_price, 90.0);
        assert_eq!(tr.exit_reason, "stop_loss");
        assert_eq!(tr.exit_ts, bars[2].ts);
    }

    #[test]
    fn apply_stop_loss_gap_through_fills_at_open() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 102.0, 99.0, 101.0),
            (85.0, 86.0, 80.0, 81.0), // gap di bawah stop 90 -> fill 85
            (81.0, 82.0, 80.0, 81.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 10);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].exit_price, 85.0);
        assert_eq!(res.trades[0].exit_reason, "stop_loss");
    }

    #[test]
    fn trailing_ratchets_when_distance_widens() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 110.0, 99.0, 108.0), // entry; stop naik ke 110-5=105
            (108.0, 112.0, 106.0, 110.0), // d=30 -> kandidat 82, stop tetap 105
            (106.0, 107.0, 100.0, 101.0), // low 100 <= 105 -> fill 105
            (101.0, 102.0, 100.0, 101.0),
        ]);
        let code = "d = IIf(BarIndex() == 2, 30, 5); Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeTrailing, stopModePoint, d);";
        let mut cfg = no_cost_cfg();
        cfg.close_at_end = false;
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].exit_reason, "trailing_stop");
        assert!((res.trades[0].exit_price - 105.0).abs() < 1e-9, "exit {}", res.trades[0].exit_price);
        assert_eq!(res.trades[0].exit_ts, bars[3].ts);
    }

    #[test]
    fn trailing_uses_previous_bar_distance_no_lookahead() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 110.0, 99.0, 108.0), // entry; stop 110-10=100
            (108.0, 112.0, 104.0, 111.0), // d=1 di bar ini TIDAK boleh mengetatkan stop bar ini
            (105.0, 107.0, 100.0, 101.0), // gap di bawah stop 111 -> fill open 105
            (101.0, 102.0, 100.0, 101.0),
        ]);
        let code = "d = IIf(BarIndex() == 2, 1, 10); Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeTrailing, stopModePoint, d);";
        let mut cfg = no_cost_cfg();
        cfg.close_at_end = false;
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].exit_reason, "trailing_stop");
        assert_eq!(res.trades[0].exit_ts, bars[3].ts, "tidak boleh exit lebih awal di bar 2");
        assert!((res.trades[0].exit_price - 105.0).abs() < 1e-9);
    }

    #[test]
    fn trailing_short_ratchets_down_only() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 90.0, 92.0), // short entry; stop 90+5=95
            (90.0, 94.0, 85.0, 88.0),   // d=30 -> kandidat 115, stop tetap 95
            (92.0, 96.0, 80.0, 81.0),   // high 96 >= 95 -> fill 95
            (81.0, 82.0, 80.0, 81.0),
        ]);
        let code = "d = IIf(BarIndex() == 2, 30, 5); Short = BarIndex() == 0; Cover = 0; Buy = 0; Sell = 0; ApplyStop(stopTypeTrailing, stopModePoint, d);";
        let mut cfg = no_cost_cfg();
        cfg.close_at_end = false;
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].side, "short");
        assert_eq!(res.trades[0].exit_reason, "trailing_stop");
        assert!((res.trades[0].exit_price - 95.0).abs() < 1e-9);
        assert_eq!(res.trades[0].exit_ts, bars[3].ts);
    }

    #[test]
    fn trailing_activation_floor_delays_ratchet() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 108.0, 99.0, 107.0), // fav 8 < floor 10 -> stop tetap seed 95
            (106.0, 115.0, 105.0, 114.0), // fav 15 >= 10 -> aktif, stop 110
            (108.0, 109.0, 100.0, 101.0), // gap di bawah 110 -> fill 108
            (101.0, 102.0, 100.0, 101.0),
        ]);
        // Arg 4..9: ExitAtStop=1(default intrabar), volatile=0, reentry=0, validFrom=0, validTo=0, activationFloor=10.
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeTrailing, stopModePoint, 5, 1, 0, 0, 0, 0, 10);";
        let mut cfg = no_cost_cfg();
        cfg.close_at_end = false;
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].exit_reason, "trailing_stop");
        assert!((res.trades[0].exit_price - 108.0).abs() < 1e-9);
        assert_eq!(res.trades[0].exit_ts, bars[3].ts);
    }

    #[test]
    fn fixed_stop_loss_not_loosened_by_trailing() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 102.0, 99.0, 101.0),
            (101.0, 102.0, 94.0, 96.0), // low 94: loss 95 kena, trailing 81.6 belum
            (96.0, 97.0, 95.0, 96.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 5); ApplyStop(stopTypeTrailing, stopModePercent, 20);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].exit_reason, "stop_loss");
        assert!((res.trades[0].exit_price - 95.0).abs() < 1e-9);
    }

    #[test]
    fn apply_stop_profit_and_trailing() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 99.0, 100.0),
            (101.0, 112.0, 100.0, 111.0), // high 112 >= target 110 -> fill 110
            (111.0, 112.0, 110.0, 111.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeProfit, stopModePercent, 10);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert!((res.trades[0].exit_price - 110.0).abs() < 1e-9);
        assert_eq!(res.trades[0].exit_reason, "take_profit");

        // Trailing 5%: extreme memakai high bar sebelumnya (bar1 high 110) -> stop 104.5.
        let bars2 = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 110.0, 99.0, 108.0),
            (108.0, 109.0, 103.0, 105.0), // low 103 <= 104.5 -> fill 104.5
            (105.0, 106.0, 104.0, 105.0),
        ]);
        let code2 = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeTrailing, stopModePercent, 5);";
        let res2 = run_f(code2, &bars2, &no_cost_cfg());
        assert_eq!(res2.trades.len(), 1);
        assert!((res2.trades[0].exit_price - 104.5).abs() < 1e-9);
        assert_eq!(res2.trades[0].exit_reason, "trailing_stop");
    }

    #[test]
    fn apply_stop_nbar_exits_at_close_after_n_bars() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 99.0, 100.0), // entry bar 1, held 0
            (101.0, 102.0, 100.0, 101.0), // held 1
            (102.0, 103.0, 101.0, 102.0), // held 2 -> nbar exit di close 102
            (103.0, 104.0, 102.0, 103.0),
        ]);
        let mut cfg = no_cost_cfg();
        cfg.close_at_end = false;
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeNBar, stopModeBars, 2);";
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].exit_reason, "nbar_stop");
        assert_eq!(res.trades[0].exit_price, 102.0);
        assert_eq!(res.trades[0].exit_ts, bars[3].ts);
    }

    #[test]
    fn set_trade_delays_controls_execution_bar() {
        let bars = ohlc_bars(&[
            (10.0, 11.0, 9.5, 10.0),
            (11.0, 12.0, 10.5, 11.5),
            (20.0, 22.0, 19.0, 21.0),
            (30.0, 32.0, 29.0, 31.0),
            (40.0, 42.0, 39.0, 41.0),
        ]);
        let cfg = no_cost_cfg();
        // Buy sinyal bar 0 + delay 2 -> fill open bar 2 (20); Sell sinyal bar 2 + delay 1 -> open bar 3 (30).
        let code = "Buy = BarIndex() == 0; Sell = BarIndex() == 2; SetTradeDelays(2, 1, 0, 0);";
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].entry_price, 20.0);
        assert_eq!(res.trades[0].exit_price, 30.0);
        assert_eq!(res.trades[0].entry_ts, bars[2].ts);
        assert_eq!(res.trades[0].exit_ts, bars[3].ts);

        // Delay 0 = eksekusi di close bar sinyal.
        let code0 = "Buy = BarIndex() == 0; Sell = BarIndex() == 2; SetTradeDelays(0, 0, 0, 0);";
        let res0 = run_f(code0, &bars, &cfg);
        assert_eq!(res0.trades.len(), 1);
        assert_eq!(res0.trades[0].entry_price, 10.0);
        assert_eq!(res0.trades[0].exit_price, 21.0);
        assert_eq!(res0.trades[0].exit_ts, bars[2].ts);
    }

    #[test]
    fn set_option_initial_equity_and_round_lot() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (30.0, 30.0, 30.0, 30.0),
            (30.0, 30.0, 30.0, 30.0),
        ]);
        let mut cfg = no_cost_cfg();
        cfg.close_at_end = true;
        let code = r#"Buy = BarIndex() == 0; Sell = 0; SetOption("InitialEquity", 5000000); SetOption("RoundLotSize", 1);"#;
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].qty, 166666.0); // floor(5.000.000 / 30) dengan lot 1
        assert_eq!(res.manifest.config.initial_cash, 5_000_000.0);
        assert_eq!(res.manifest.instrument.lot_size, 1);
        assert!((res.metrics.total_return * 5_000_000.0 - res.trades[0].pnl).abs() < 1e-6);
    }

    #[test]
    fn custom_buy_sell_price_arrays_are_used() {
        let bars = ohlc_bars(&[
            (10.0, 10.5, 9.0, 10.0),   // low[0] = 9
            (15.0, 16.0, 14.0, 15.0),  // entry bar 1
            (20.0, 22.0, 19.0, 21.0),  // sinyal Sell di close bar 2
            (30.0, 35.0, 29.0, 31.0),  // exit bar 3, high 35
            (40.0, 42.0, 39.0, 41.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = BarIndex() == 2; BuyPrice = Ref(Low, 1); SellPrice = High;";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].entry_price, 9.0); // BuyPrice[1] = low[0]
        assert_eq!(res.trades[0].exit_price, 35.0); // SellPrice[3] = high[3]
    }

    #[test]
    fn stop_array_amount_and_short_stops() {
        // Short entry bar 1 @100; stop loss 5% -> level 105; bar 2 high 106 -> fill 105.
        let bars = ohlc_bars(&[
            (100.0, 100.0, 100.0, 100.0),
            (100.0, 101.0, 99.0, 100.0),
            (102.0, 106.0, 101.0, 104.0),
            (104.0, 105.0, 103.0, 104.0),
        ]);
        let code = "Short = BarIndex() == 0; Cover = 0; ApplyStop(stopTypeLoss, stopModePercent, 5);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].side, "short");
        assert!((res.trades[0].exit_price - 105.0).abs() < 1e-9);
        assert_eq!(res.trades[0].exit_reason, "stop_loss");

        // Amount array berbasis ATR: stop loss = 1 * ATR(2) poin di bawah entry.
        let bars2 = ohlc_bars(&[
            (10.0, 11.0, 9.0, 10.0),
            (100.0, 101.0, 99.0, 100.0), // ATR(2) di bar 1.. pakai ATR(1)=2
            (100.0, 100.5, 97.0, 98.0),  // low 97 -> stop di 100-2=98
            (98.0, 99.0, 97.0, 98.0),
        ]);
        let code2 = "Buy = BarIndex() == 0; Sell = 0; atr = ATR(1); ApplyStop(stopTypeLoss, stopModePoint, atr);";
        let res2 = run_f(code2, &bars2, &no_cost_cfg());
        assert_eq!(res2.trades.len(), 1);
        assert_eq!(res2.trades[0].exit_price, 98.0);
        assert_eq!(res2.trades[0].exit_reason, "stop_loss");
    }

    // ---- T0.3: regresi baseline single-symbol (T0.2) ----

    fn load_bbca_bars() -> Vec<Bar> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/BBCA.csv");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("baca {}: {e}", path));
        let mut out = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if i == 0 || line.trim().is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split(',').collect();
            if f.len() < 6 {
                continue;
            }
            out.push(Bar {
                ts: f[0].parse().unwrap(),
                open: f[1].parse().unwrap(),
                high: f[2].parse().unwrap(),
                low: f[3].parse().unwrap(),
                close: f[4].parse().unwrap(),
                volume: f[5].parse().unwrap(),
            });
        }
        out
    }

    #[test]
    fn regression_baseline_bbca_sma_cross() {
        // Baseline (T0.2): 27 trades, final_equity = 111140668.71999572.
        let bars = load_bbca_bars();
        assert_eq!(bars.len(), 1686);
        let instrument = Instrument {
            symbol: "BBCA".into(),
            name: None,
            exchange: "IDX".into(),
            currency: "IDR".into(),
            tz: "Asia/Jakarta".into(),
            lot_size: 100,
            tick_size: 1.0,
            use_idx_tick_bands: true,
        };
        let strategy = StrategySelection::Builtin {
            name: "sma_cross".into(),
            params: serde_json::json!({"fast": 10.0, "slow": 30.0}),
        };
        let cfg = BacktestConfig::default();
        let res = run_backtest(
            "BBCA",
            &instrument,
            &bars,
            &strategy,
            &cfg,
            None,
            true,
            None,
        )
        .unwrap();
        assert_eq!(res.trades.len(), 27, "trade count baseline");
        let fe = res.metrics.final_equity;
        assert!(
            (fe - 111140668.71999572).abs() < 1e-3,
            "final equity baseline: {fe}"
        );
    }

    #[test]
    fn exit_at_stop_0_checks_close_and_fills_close() {
        // Entry open bar1=100, stop loss 10% => level 90.
        // Bar2 close 92 > 90 (tidak kena). Bar3 close 88 <= 90 -> exit di close 88.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 102.0, 99.0, 101.0),
            (95.0, 96.0, 85.0, 92.0),  // low 85 tapi ExitAtStop=0 cek close 92 -> belum kena
            (91.0, 92.0, 80.0, 88.0),  // close 88 <= 90 -> kena, isi di close 88
            (88.0, 89.0, 87.0, 88.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 10, 0);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert_eq!(tr.exit_ts, bars[3].ts);
        assert!((tr.exit_price - 88.0).abs() < 1e-9, "exit {}", tr.exit_price);
        assert_eq!(tr.exit_reason, "stop_loss");
        assert_eq!(tr.exit_reason_code, 2);
    }

    #[test]
    fn exit_at_stop_2_fills_next_bar_open() {
        // ExitAtStop=2: trigger intrabar bar2 (low 85 <= 90) tapi isi di open bar3 = 91.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 102.0, 99.0, 101.0),
            (95.0, 96.0, 85.0, 92.0),  // trigger intrabar
            (91.0, 92.0, 80.0, 88.0),  // isi di open 91
            (88.0, 89.0, 87.0, 88.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 10, 2);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert_eq!(tr.exit_ts, bars[3].ts);
        assert!((tr.exit_price - 91.0).abs() < 1e-9, "exit {}", tr.exit_price);
        assert_eq!(tr.exit_reason, "stop_loss");
        assert_eq!(tr.exit_reason_code, 2);
    }

    #[test]
    fn volatile_false_locks_amount_at_entry_bar() {
        // d=10 di bar entry, lalu 50. Volatile=false => stop tetap 10% (level 90) meski d jadi 50.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 102.0, 99.0, 101.0), // entry
            (95.0, 96.0, 85.0, 92.0),    // low 85 <= 90 (locked) -> hit
            (92.0, 93.0, 91.0, 92.0),
        ]);
        let code = "d = IIf(BarIndex() <= 1, 10, 50); Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, d, 1, 0);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert!((res.trades[0].exit_price - 90.0).abs() < 1e-9);
        assert_eq!(res.trades[0].exit_reason_code, 2);

        // Volatile=true (default) => amount bar2 = 50%, stop level 50, tidak kena.
        let code2 = "d = IIf(BarIndex() <= 1, 10, 50); Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, d, 1, 1);";
        let res2 = run_f(code2, &bars, &no_cost_cfg());
        assert_eq!(res2.trades.len(), 1);
        assert_ne!(res2.trades[0].exit_reason, "stop_loss"); // ditutup end_of_data
    }

    #[test]
    fn valid_from_to_limits_stop_to_bar_offset_range() {
        // Entry bar1. validFrom=2, validTo=3 (bar held).
        // Bar2 held=1 < 2 => stop diabaikan meski low kena.
        // Bar3 held=2 => stop aktif, low 85 <= 90 => exit 90.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 102.0, 99.0, 101.0),
            (95.0, 96.0, 85.0, 92.0),  // held 1, diabaikan
            (95.0, 96.0, 85.0, 92.0),  // held 2, kena
            (92.0, 93.0, 91.0, 92.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 10, 1, 1, 0, 2, 3);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert_eq!(tr.exit_ts, bars[3].ts);
        assert!((tr.exit_price - 90.0).abs() < 1e-9);
        assert_eq!(tr.exit_reason_code, 2);
    }

    #[test]
    fn activation_floor_applies_to_fixed_stop() {
        // Entry 100, loss stop 5% (level 95), activationFloor 10 poin butuh high-entry >= 10.
        // Bar2: high 108 (fav 8) < 10 => stop belum aktif walau low 90.
        // Bar3: high 112 (fav 12) >= 10 => aktif, low 90 <= 95 => exit 95.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 99.0, 100.0), // entry
            (100.0, 108.0, 90.0, 99.0),  // fav 8 < 10, stop belum aktif
            (100.0, 112.0, 90.0, 99.0),  // fav 12 >= 10, aktif -> hit 95
            (99.0, 100.0, 98.0, 99.0),
        ]);
        let code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 5, 1, 1, 0, 0, 0, 10);";
        let mut cfg = no_cost_cfg();
        cfg.close_at_end = false;
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert_eq!(tr.exit_ts, bars[3].ts);
        assert!((tr.exit_price - 95.0).abs() < 1e-9);
        assert_eq!(tr.exit_reason_code, 2);
    }

    #[test]
    fn reentry_delay_blocks_entries_after_stop_hit() {
        // Stop hit di bar2. reentryDelay=2 => bar3,bar4 diblok, bar5 boleh entry.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),   // 0
            (100.0, 102.0, 99.0, 101.0),// 1 entry
            (95.0, 96.0, 85.0, 92.0),   // 2 stop hit
            (100.0, 101.0, 99.0, 100.0),// 3 sinyal buy tapi diblok
            (100.0, 101.0, 99.0, 100.0),// 4 diblok
            (100.0, 101.0, 99.0, 100.0),// 5 boleh entry
            (101.0, 102.0, 100.0, 101.0),
        ]);
        // Buy sinyal selalu true mulai bar0, tapi entry diblok setelah stop.
        let code = "Buy = 1; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 10, 1, 1, 2);";
        let res = run_f(code, &bars, &no_cost_cfg());
        assert!(res.trades.len() >= 2, "trades={}", res.trades.len());
        // Trade pertama exit di bar2 karena stop.
        assert_eq!(res.trades[0].exit_reason_code, 2);
        assert_eq!(res.trades[0].exit_ts, bars[2].ts);
        // Trade kedua entry harus setelah delay (tidak di bar3/4). Entry di bar6 open (sinyal bar5 delay 1).
        assert!(res.trades[1].entry_ts >= bars[5].ts, "entry_ts={} bars5={}", res.trades[1].entry_ts, bars[5].ts);
    }

    #[test]
    fn stop_precedence_changes_which_stop_wins_same_bar() {
        // Entry 100. Profit 10% => 110. Loss 10% => 90.
        // Bar2: high 115 (profit kena) dan low 85 (loss kena) sama-sama.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 102.0, 99.0, 101.0), // entry 100
            (100.0, 115.0, 85.0, 100.0), // keduanya kena
            (100.0, 101.0, 99.0, 100.0),
        ]);
        // Default precedence: loss sebelum profit => stop_loss
        let code_default = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 10); ApplyStop(stopTypeProfit, stopModePercent, 10);";
        let res = run_f(code_default, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert_eq!(res.trades[0].exit_reason, "stop_loss");
        assert_eq!(res.trades[0].exit_reason_code, 2);
        assert!((res.trades[0].exit_price - 90.0).abs() < 1e-9);

        // Ubah precedence: profit sebelum loss => take_profit
        let code_profit_first = "SetStopPrecedence(1, 0, 2, 3); Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 10); ApplyStop(stopTypeProfit, stopModePercent, 10);";
        let res2 = run_f(code_profit_first, &bars, &no_cost_cfg());
        assert_eq!(res2.trades.len(), 1);
        assert_eq!(res2.trades[0].exit_reason, "take_profit");
        assert_eq!(res2.trades[0].exit_reason_code, 3);
        assert!((res2.trades[0].exit_price - 110.0).abs() < 1e-9);
    }

    #[test]
    fn price_bound_checking_clamps_custom_price() {
        let bars = ohlc_bars(&[
            (100.0, 105.0, 95.0, 100.0),
            (100.0, 105.0, 95.0, 100.0),
            (100.0, 105.0, 95.0, 100.0),
        ]);
        let code = r#"
Buy = BarIndex() == 0;
Sell = BarIndex() == 2;
BuyPrice = 200;
SetOption("PriceBoundChecking", 1);
"#;
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert!((res.trades[0].entry_price - 105.0).abs() < 1e-9, "entry={}", res.trades[0].entry_price);
    }

    #[test]
    fn price_bound_checking_default_keeps_custom_price() {
        let bars = ohlc_bars(&[
            (100.0, 105.0, 95.0, 100.0),
            (100.0, 105.0, 95.0, 100.0),
            (100.0, 105.0, 95.0, 100.0),
        ]);
        let code = r#"
Buy = BarIndex() == 0;
Sell = BarIndex() == 2;
BuyPrice = 200;
"#;
        let res = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 1);
        assert!((res.trades[0].entry_price - 200.0).abs() < 1e-9, "entry={}", res.trades[0].entry_price);
    }

    #[test]
    fn allow_same_bar_exit_false_blocks_stop_on_entry_bar() {
        // Entry di bar1 (delay 0). Stop loss 1% terkena di bar1 juga (low jauh di bawah).
        // Dengan AllowSameBarExit default (true) stop boleh keluar di bar yang sama.
        // Dengan false, stop di bar entry diblok.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 80.0, 100.0), // entry bar, low memicu stop
            (100.0, 101.0, 99.0, 100.0),
            (100.0, 101.0, 99.0, 100.0),
        ]);
        let default_code = "Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeLoss, stopModePercent, 1);";
        let r = run_f(default_code, &bars, &no_cost_cfg());
        assert_eq!(r.trades.len(), 1);
        assert_eq!(r.trades[0].entry_ts, bars[1].ts);
        assert_eq!(r.trades[0].exit_ts, bars[1].ts, "default harus boleh same-bar exit");

        let blocked = r#"
SetOption("AllowSameBarExit", 0);
Buy = BarIndex() == 0;
Sell = 0;
ApplyStop(stopTypeLoss, stopModePercent, 1);
"#;
        let r2 = run_f(blocked, &bars, &no_cost_cfg());
        assert_eq!(r2.trades.len(), 1);
        assert!(r2.trades[0].exit_ts > bars[1].ts, "same-bar exit harus diblok; exit_ts={}", r2.trades[0].exit_ts);
    }

    #[test]
    fn hold_min_bars_blocks_signal_exit() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 99.0, 100.0), // entry
            (101.0, 102.0, 100.0, 101.0), // exit signal tapi masih hold
            (102.0, 103.0, 101.0, 102.0), // exit signal, hold selesai
            (103.0, 104.0, 102.0, 103.0),
        ]);
        let code = r#"
Buy = BarIndex() == 0;
Sell = BarIndex() >= 1;
SetOption("HoldMinBars", 2);
"#;
        let r = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(r.trades.len(), 1);
        // entry di bar1, hold 2 bar => boleh exit mulai bar3
        assert_eq!(r.trades[0].entry_ts, bars[1].ts);
        assert!(r.trades[0].exit_ts >= bars[3].ts, "exit terlalu cepat: {}", r.trades[0].exit_ts);
    }

    #[test]
    fn reverse_signal_forces_exit_when_enabled() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 99.0, 100.0),
            (101.0, 102.0, 100.0, 101.0),
            (102.0, 103.0, 101.0, 102.0),
        ]);
        // Tanpa opsi: short signal tidak menutup long (karena engine single-symbol long-only sederhana?).
        let code_off = r#"
Buy = BarIndex() == 0;
Sell = 0;
Short = BarIndex() == 1;
Cover = 0;
"#;
        let r0 = run_f(code_off, &bars, &no_cost_cfg());
        // default (false) - long tetap terbuka sampai end
        assert_eq!(r0.trades.len(), 1);
        assert_eq!(r0.trades[0].exit_reason, "end_of_data");

        let code_on = r#"
SetOption("ReverseSignalForcesExit", 1);
Buy = BarIndex() == 0;
Sell = 0;
Short = BarIndex() == 1;
Cover = 0;
"#;
        let r1 = run_f(code_on, &bars, &no_cost_cfg());
        assert_eq!(r1.trades.len(), 1);
        assert_eq!(r1.trades[0].exit_reason, "signal");
        assert!(r1.trades[0].exit_ts <= bars[2].ts);
    }

    #[test]
    fn max_traded_caps_quantity_by_volume() {
        let mut bars = ohlc_bars(&[
            (100.0, 105.0, 95.0, 100.0),
            (100.0, 105.0, 95.0, 100.0),
            (100.0, 105.0, 95.0, 100.0),
        ]);
        // volume bar1 = 1000 lembar, MaxTraded=10% => maks 100 lembar.
        for b in &mut bars { b.volume = 1000.0; }
        let code = r#"
SetOption("MaxTraded", 10);
SetOption("InitialEquity", 1000000);
Buy = BarIndex() == 0;
Sell = BarIndex() == 2;
"#;
        let r = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(r.trades.len(), 1);
        assert!((r.trades[0].qty - 100.0).abs() < 1e-9, "qty={}", r.trades[0].qty);
        assert_eq!(r.max_traded_hits, 1);
    }

    #[test]
    fn early_exit_fee_added_to_commission() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 99.0, 100.0), // entry
            (100.0, 101.0, 99.0, 100.0), // exit cepat (held 1 bar)
            (100.0, 101.0, 99.0, 100.0),
        ]);
        let code = r#"
SetOption("EarlyExitBars", 5);
SetOption("EarlyExitFee", 2);
Buy = BarIndex() == 0;
Sell = BarIndex() == 1;
"#;
        let r = run_f(code, &bars, &no_cost_cfg());
        assert_eq!(r.trades.len(), 1);
        // exit value 100*qty, fee 2% = 2 per share * qty
        let expected_fee = 100.0 * r.trades[0].qty * 0.02;
        assert!((r.trades[0].commission - expected_fee).abs() < 1e-6, "comm={} expected={}", r.trades[0].commission, expected_fee);
    }

    #[test]
    fn settlement_delay_blocks_reentry_until_settled() {
        // Lot 1 supaya kas pas-pasan mudah diuji.
        // Day0 buy, Day1 sell (proceeds settle +2 hari kalender => Day3).
        // Day2 buy harus gagal (belum settle). Day4 buy boleh.
        let bars = ohlc_bars(&[
            (100.0, 101.0, 99.0, 100.0), // d0
            (100.0, 101.0, 99.0, 100.0), // d1
            (100.0, 101.0, 99.0, 100.0), // d2
            (100.0, 101.0, 99.0, 100.0), // d3
            (100.0, 101.0, 99.0, 100.0), // d4
            (100.0, 101.0, 99.0, 100.0), // d5
        ]);
        let code = r#"
SetOption("SettlementDelay", 2);
SetOption("InitialEquity", 1000);
SetOption("RoundLotSize", 1);
SetOption("AllowPositionShrinking", 0);
PositionSize = -100;
Buy = BarIndex() == 0 OR BarIndex() == 2 OR BarIndex() == 4;
Sell = BarIndex() == 1;
"#;
        let r = run_f(code, &bars, &no_cost_cfg());
        // trade1: buy d0 sell d1. reentry d2 gagal (belum settle). d4 bisa.
        assert!(r.trades.len() >= 1, "trades={:?}", r.trades.iter().map(|t|(t.entry_ts,t.exit_ts,t.exit_reason.clone())).collect::<Vec<_>>());
        // pastikan tidak ada entry di d2 (bar index 2)
        let has_entry_d2 = r.trades.iter().any(|t| t.entry_ts == bars[2].ts);
        assert!(!has_entry_d2, "tidak boleh entry saat kas belum settle: {:?}", r.trades.iter().map(|t|(t.entry_ts,t.exit_ts)).collect::<Vec<_>>());
    }

    #[test]
    fn disable_ruin_stop_prevents_forced_ruin_exit() {
        // Price collapses to near-zero making equity <= 0.
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 99.0, 100.0), // entry
            (1.0, 1.0, 0.5, 0.5),       // collapse
            (1.0, 1.0, 0.5, 0.5),
        ]);
        let code_default = r#"
Buy = BarIndex() == 0;
Sell = 0;
"#;
        let r = run_f(code_default, &bars, &no_cost_cfg());
        // default ruin stop may trigger
        assert_eq!(r.trades.len(), 1);

        let code_disabled = r#"
SetOption("DisableRuinStop", 1);
Buy = BarIndex() == 0;
Sell = 0;
"#;
        let r2 = run_f(code_disabled, &bars, &no_cost_cfg());
        assert_eq!(r2.trades.len(), 1);
        // with ruin disabled, should exit by end_of_data (not ruin)
        assert_eq!(r2.trades[0].exit_reason, "end_of_data");
    }

    #[test]
    fn futures_pnl_uses_point_value_and_tick() {
        let bars = ohlc_bars(&[
            (10.0, 10.0, 10.0, 10.0),
            (100.0, 101.0, 99.0, 100.0),
            (102.0, 103.0, 101.0, 102.0),
            (102.0, 103.0, 101.0, 102.0),
        ]);
        let code = r#"
SetOption("FuturesMode", 1);
SetOption("PointValue", 100);
SetOption("TickSize", 0.5);
SetOption("AccountMargin", 10);
Buy = BarIndex() == 0;
Sell = BarIndex() == 1;
"#;
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            sizing: SizingModel::FixedShares { shares: 1.0 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert_eq!(tr.entry_price, 100.0);
        assert_eq!(tr.exit_price, 102.0);
        // (102-100) * 1 kontrak * 100 = 200
        assert!((tr.pnl - 200.0).abs() < 1e-6, "pnl={}", tr.pnl);
        assert!((res.equity_curve.last().unwrap().equity - 1_000_200.0).abs() < 1e-6);
    }

    #[test]
    fn interest_earned_one_year() {
        let bars = bars_from_closes(&vec![100.0; 252]);
        let code = r#"
SetOption("InterestRate", 10);
Buy = 0;
Sell = 0;
"#;
        let cfg = BacktestConfig {
            initial_cash: 100_000_000.0,
            commission: CommissionModel::None,
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let res = run_f(code, &bars, &cfg);
        // 252 bar * (100.000.000 * 10% / 252) = 10.000.000
        assert!((res.metrics.interest_earned - 10_000_000.0).abs() < 1e-2, "earned={}", res.metrics.interest_earned);
        assert!((res.equity_curve.last().unwrap().equity - 110_000_000.0).abs() < 1e-2);
    }

    #[test]
    fn interest_charged_on_margin_loan() {
        let bars = bars_from_closes(&vec![100.0; 20]);
        let code = r#"
SetOption("FuturesMode", 1);
SetOption("AccountMargin", 10);
SetOption("InterestRate", 10);
Buy = BarIndex() == 0;
Sell = 0;
"#;
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            sizing: SizingModel::FixedShares { shares: 100_000.0 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert!(res.metrics.interest_charged > 0.0, "charged={}", res.metrics.interest_charged);
        assert!(res.interest_charged > 0.0);
    }

    #[test]
    fn account_margin_100_does_not_change_regular_stock() {
        let bars = bars_from_closes(&[100.0, 105.0, 110.0, 115.0]);
        let code_a = "Buy = BarIndex() == 0; Sell = 0;";
        let code_b = "SetOption(\"AccountMargin\", 100); Buy = BarIndex() == 0; Sell = 0;";
        let cfg = no_cost_cfg();
        let a = run_f(code_a, &bars, &cfg);
        let b = run_f(code_b, &bars, &cfg);
        assert_eq!(a.trades.len(), b.trades.len());
        assert!((a.equity_curve.last().unwrap().equity - b.equity_curve.last().unwrap().equity).abs() < 1e-9);
    }

    #[test]
    fn min_shares_and_min_pos_value_reject_small_entry() {
        let bars = bars_from_closes(&[100.0, 100.0, 100.0]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            sizing: SizingModel::FixedShares { shares: 100.0 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let r1 = run_f("SetOption(\"MinShares\", 1000); Buy = BarIndex() == 0; Sell = 0;", &bars, &cfg);
        assert_eq!(r1.trades.len(), 0);
        let r2 = run_f("SetOption(\"MinPosValue\", 1000000000); Buy = BarIndex() == 0; Sell = 0;", &bars, &cfg);
        assert_eq!(r2.trades.len(), 0);
    }

    #[test]
    fn commission_mode_selects_model() {
        let bars = bars_from_closes(&[100.0, 100.0, 100.0]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::Fixed { per_trade: 999.0 },
            sizing: SizingModel::FixedShares { shares: 100.0 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        // CommissionMode 1 -> paksa Percent default 0.15%/0.25%: notional 10.000 -> 15 + 25 = 40
        let res = run_f("SetOption(\"CommissionMode\", 1); Buy = BarIndex() == 0; Sell = 0;", &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        assert!((res.trades[0].commission - 40.0).abs() < 1e-6, "comm={}", res.trades[0].commission);
    }

    #[test]
    fn setoption_futures_mode_parsed() {
        let bars = bars_from_closes(&[100.0, 100.0]);
        let res = run_f("SetOption(\"FuturesMode\", 1); Buy = 0; Sell = 0;", &bars, &no_cost_cfg());
        assert_eq!(res.trades.len(), 0);
    }

    fn bars_ohlcv(rows: &[(f64, f64, f64, f64, f64)]) -> Vec<Bar> {
        let base = time::parse_date_ms("2020-01-01").unwrap();
        rows.iter().enumerate().map(|(i, r)| Bar {
            ts: base + (i as i64) * 86_400_000,
            open: r.0, high: r.1, low: r.2, close: r.3, volume: r.4,
        }).collect()
    }

    #[test]
    fn limit_order_fills_at_limit_or_open_price_improvement() {
        let bars = bars_ohlcv(&[
            (100.0, 100.0, 100.0, 100.0, 1_000_000.0),
            (100.0, 105.0, 95.0, 102.0, 1_000_000.0),
            (102.0, 103.0, 101.0, 102.0, 1_000_000.0),
        ]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            sizing: SizingModel::FixedShares { shares: 100.0 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        // Sinyal bar 0, dieksekusi bar 1; limit 98 kena low 95 -> isi di 98.
        let code = "Buy = BarIndex() == 0; BuyOrderType = 1; BuyLimitPrice = 98; Sell = BarIndex() == 1;";
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert!((tr.entry_price - 98.0).abs() < 1e-9, "entry={}", tr.entry_price);
        assert!((tr.exit_price - 102.0).abs() < 1e-9);
        assert!((tr.pnl - 400.0).abs() < 1e-6, "pnl={}", tr.pnl);
        assert_eq!(res.orders.len(), 2);
        assert_eq!(res.orders[0].order_type, OrderType::Limit);
        assert_eq!(res.orders[0].state, OrderState::Filled);
        assert_eq!(res.orders[0].limit_price, Some(98.0));
    }

    #[test]
    fn limit_order_not_touched_expires_without_trade() {
        let bars = bars_ohlcv(&[
            (100.0, 100.0, 100.0, 100.0, 1_000_000.0),
            (100.0, 102.0, 99.0, 101.0, 1_000_000.0),
            (101.0, 102.0, 100.0, 101.0, 1_000_000.0),
        ]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            sizing: SizingModel::FixedShares { shares: 100.0 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let code = "Buy = BarIndex() == 0; BuyOrderType = 1; BuyLimitPrice = 98; Sell = 0;";
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 0);
        assert_eq!(res.orders.len(), 1);
        assert_eq!(res.orders[0].state, OrderState::Expired);
        assert_eq!(res.orders[0].reason, "not_filled");
        assert!(res.orders[0].fills.is_empty());
    }

    #[test]
    fn partial_fill_gtc_fills_across_bars_and_expires_sell_remainder() {
        let bars = bars_ohlcv(&[
            (100.0, 100.0, 100.0, 100.0, 10_000.0),
            (100.0, 102.0, 99.0, 101.0, 10_000.0), // fill 1000 (10% x 10.000), limit 101, open 100 -> 100
            (101.0, 103.0, 100.0, 102.0, 10_000.0), // sisa 500, low 100 <= 101, open 101 -> 101
            (102.0, 104.0, 101.0, 103.0, 100_000.0), // exit market open 102 (cap 10% = 10.000 cukup)
        ]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            sizing: SizingModel::FixedShares { shares: 1500.0 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let code = "SetOption(\"AllowPartialFills\", 1); SetOption(\"MaxVolumePercent\", 10); \
                    SetOption(\"TimeInForce\", 1); \
                    Buy = BarIndex() == 0; BuyOrderType = 1; BuyLimitPrice = 101; \
                    Sell = BarIndex() == 2;";
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 1);
        let tr = &res.trades[0];
        assert!((tr.qty - 1500.0).abs() < 1e-9);
        let avg = (100.0 * 1000.0 + 101.0 * 500.0) / 1500.0;
        assert!((tr.entry_price - avg).abs() < 1e-6, "entry={}", tr.entry_price);
        assert!((tr.exit_price - 102.0).abs() < 1e-9, "exit={}", tr.exit_price);
        assert!((tr.pnl - (102.0 - avg) * 1500.0).abs() < 1e-3, "pnl={}", tr.pnl);
        let o = &res.orders[0];
        assert_eq!(o.state, OrderState::Filled);
        assert_eq!(o.qty, 1500.0);
        assert_eq!(o.filled_qty, 1500.0);
        assert_eq!(o.fills.len(), 2);
        assert_eq!(o.fills[0].qty, 1000.0);
        assert_eq!(o.fills[1].qty, 500.0);
    }

    #[test]
    fn gtc_order_expires_after_max_pending_bars() {
        let bars = bars_ohlcv(&[
            (100.0, 100.0, 100.0, 100.0, 10_000.0),
            (100.0, 102.0, 99.0, 101.0, 10_000.0),
            (101.0, 102.0, 100.0, 101.0, 10_000.0),
            (101.0, 102.0, 100.0, 101.0, 10_000.0),
        ]);
        let cfg = BacktestConfig {
            initial_cash: 1_000_000.0,
            commission: CommissionModel::None,
            sizing: SizingModel::FixedShares { shares: 100.0 },
            close_at_end: true,
            benchmark: None,
            ..Default::default()
        };
        let code = "SetOption(\"TimeInForce\", 1); SetOption(\"MaxPendingBars\", 2); \
                    Buy = BarIndex() == 0; BuyOrderType = 1; BuyLimitPrice = 50; Sell = 0;";
        let res = run_f(code, &bars, &cfg);
        assert_eq!(res.trades.len(), 0);
        assert_eq!(res.orders.len(), 1);
        assert_eq!(res.orders[0].state, OrderState::Expired);
        assert_eq!(res.orders[0].reason, "max_pending_bars");
    }
}
