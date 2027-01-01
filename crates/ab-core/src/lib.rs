//! Tipe & utilitas inti AmiRust: bar, instrumen, waktu, konfigurasi backtest,
//! dan manifest run untuk reproduksibilitas.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod time {
    //! Utilitas tanggal sederhana (tanpa dependensi eksternal).
    //! Semua timestamp harian disimpan sebagai epoch milidetik UTC pukul 00:00.

    /// Konversi tanggal sipil (y, m, d) menjadi jumlah hari sejak 1970-01-01.
    pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    }

    /// Konversi jumlah hari sejak epoch menjadi (y, m, d).
    pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
        let z = z + 719468;
        let era = if z >= 0 { z } else { z - 146096 } / 146097;
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        (y, m, d)
    }

    /// Parse tanggal fleksibel: `YYYY-MM-DD`, `YYYY/MM/DD`, `DD/MM/YYYY`,
    /// `DD-MM-YYYY`, `YYYYMMDD`, atau dengan komponen waktu di belakangnya.
    /// Mengembalikan epoch milidetik (UTC 00:00) atau `None` jika tidak valid.
    pub fn parse_date_ms(input: &str) -> Option<i64> {
        let s = input.trim().trim_matches('"').trim();
        let date_part = s.split([' ', 'T']).next()?;
        let nums: Vec<i64> = date_part
            .split(|c: char| c == '-' || c == '/' || c == '.')
            .filter(|p| !p.is_empty())
            .map(|p| p.parse::<i64>().ok())
            .collect::<Option<Vec<_>>>()?;

        let (y, m, d) = match nums.as_slice() {
            [y, m, d] => {
                if *y > 9999 || *y < 100 {
                    // format DD/MM/YYYY atau DD-MM-YYYY
                    (*d, *m, *y)
                } else {
                    (*y, *m, *d)
                }
            }
            _ => {
                let compact: String = date_part.chars().filter(|c| c.is_ascii_digit()).collect();
                if compact.len() == 8 {
                    let y: i64 = compact[0..4].parse().ok()?;
                    let m: i64 = compact[4..6].parse().ok()?;
                    let d: i64 = compact[6..8].parse().ok()?;
                    (y, m, d)
                } else {
                    return None;
                }
            }
        };
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1900..=2200).contains(&y) {
            return None;
        }
        Some(days_from_civil(y, m, d) * 86_400_000)
    }

    /// Format epoch milidetik menjadi `YYYY-MM-DD` (UTC).
    pub fn format_date(ts_ms: i64) -> String {
        let days = ts_ms.div_euclid(86_400_000);
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// (tahun, bulan 1..12) dari epoch milidetik.
    pub fn year_month(ts_ms: i64) -> (i64, i64) {
        let days = ts_ms.div_euclid(86_400_000);
        let (y, m, _) = civil_from_days(days);
        (y, m)
    }

    /// Epoch sekarang dalam milidetik.
    pub fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

/// Aturan tick size IDX berdasarkan pita harga.
pub fn idx_tick_size(price: f64) -> f64 {
    let p = price.abs();
    if p < 200.0 {
        1.0
    } else if p < 500.0 {
        2.0
    } else if p < 2_000.0 {
        5.0
    } else if p < 5_000.0 {
        10.0
    } else {
        25.0
    }
}

/// Bulatkan harga ke tick terdekat (minimal satu tick).
pub fn round_to_tick(price: f64, tick: f64) -> f64 {
    if tick <= 0.0 || !price.is_finite() {
        return price;
    }
    ((price / tick).round() * tick).max(tick)
}

/// Satu bar OHLCV harian. `ts` = epoch milidetik UTC pukul 00:00 tanggal bursa.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Bar {
    pub ts: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// Deret bar beserta metadata simbol & mode adjustment.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BarSeries {
    pub symbol: String,
    pub timeframe: String,
    pub adjusted: bool,
    pub bars: Vec<Bar>,
}

impl BarSeries {
    pub fn new(symbol: impl Into<String>, adjusted: bool, bars: Vec<Bar>) -> Self {
        Self {
            symbol: symbol.into(),
            timeframe: "1D".into(),
            adjusted,
            bars,
        }
    }

    /// Hash SHA-256 kanonik atas bar (untuk run manifest).
    pub fn content_hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.symbol.as_bytes());
        for b in &self.bars {
            h.update(b.ts.to_le_bytes());
            for v in [b.open, b.high, b.low, b.close, b.volume] {
                h.update(v.to_bits().to_le_bytes());
            }
        }
        hex(&h.finalize())
    }

    pub fn closes(&self) -> Vec<f64> {
        self.bars.iter().map(|b| b.close).collect()
    }

    /// Filter rentang tanggal inklusif (opsional).
    pub fn filter_range(&self, start: Option<i64>, end: Option<i64>) -> Self {
        let bars = self
            .bars
            .iter()
            .filter(|b| start.map_or(true, |s| b.ts >= s) && end.map_or(true, |e| b.ts <= e))
            .copied()
            .collect();
        Self {
            bars,
            ..self.clone()
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex(&h.finalize())
}

/// Instrumen yang diperdagangkan. Default mengikuti aturan IDX.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Instrument {
    pub symbol: String,
    pub name: Option<String>,
    pub exchange: String,
    pub currency: String,
    pub tz: String,
    pub lot_size: u32,
    /// Tick size dasar; harga aktual dapat memakai pita tick IDX.
    pub tick_size: f64,
    pub use_idx_tick_bands: bool,
}

impl Instrument {
    pub fn idx(symbol: impl Into<String>) -> Self {
        Self {
            symbol: symbol.into(),
            name: None,
            exchange: "IDX".into(),
            currency: "IDR".into(),
            tz: "Asia/Jakarta".into(),
            lot_size: 100,
            tick_size: 1.0,
            use_idx_tick_bands: true,
        }
    }

    pub fn tick_for_price(&self, price: f64) -> f64 {
        if self.use_idx_tick_bands {
            idx_tick_size(price)
        } else {
            self.tick_size
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionTiming {
    /// Sinyal di close bar t dieksekusi di open bar t+1 (default, anti look-ahead).
    NextOpen,
    /// Sinyal di close bar t dieksekusi di close bar t+1.
    NextClose,
    /// Sinyal di close bar t dieksekusi di close bar t (dapat mengandung bias; dilabeli di UI).
    SameClose,
}

impl Default for ExecutionTiming {
    fn default() -> Self {
        Self::NextOpen
    }
}

/// Satu tier komisi bertingkat. `threshold` dibandingkan dengan nilai transaksi
/// (notional) atau jumlah lembar bila `threshold_is_shares = true`.
/// `min`/`max` adalah nominal rupiah.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct CommissionTier {
    #[serde(default)]
    pub threshold: f64,
    #[serde(default)]
    pub per_trade: f64,
    #[serde(default)]
    pub per_share: f64,
    #[serde(default)]
    pub pct: f64,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub threshold_is_shares: bool,
}

impl CommissionTier {
    fn fee(&self, notional: f64, qty: f64) -> f64 {
        let mut f = self.per_trade + qty * self.per_share + notional * self.pct / 100.0;
        if let Some(m) = self.min {
            f = f.max(m);
        }
        if let Some(m) = self.max {
            f = f.min(m);
        }
        f.max(0.0)
    }
}

/// Model komisi. Persentase dalam persen (0.15 = 0,15%).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CommissionModel {
    None,
    Percent {
        buy_pct: f64,
        sell_pct: f64,
        #[serde(default)]
        min_fee: f64,
    },
    Fixed {
        per_trade: f64,
    },
    PerShare {
        per_share: f64,
        #[serde(default)]
        min_fee: f64,
    },
    /// Komisi bertingkat: maksimal 5 tier + default. Tier dengan `threshold`
    /// tertinggi yang terpenuhi dipakai (tier urut naik); jika tidak ada, `default`.
    Tiered {
        #[serde(default)]
        tiers: Vec<CommissionTier>,
        #[serde(default)]
        default: CommissionTier,
    },
}

impl Default for CommissionModel {
    fn default() -> Self {
        // Preset IDX default: beli 0,15%, jual 0,25%.
        Self::Percent {
            buy_pct: 0.15,
            sell_pct: 0.25,
            min_fee: 0.0,
        }
    }
}

impl CommissionModel {
    pub fn fee(&self, side: Side, price: f64, qty: f64) -> f64 {
        let notional = price * qty;
        let f = match self {
            Self::None => 0.0,
            Self::Percent {
                buy_pct,
                sell_pct,
                min_fee,
            } => {
                let pct = match side {
                    Side::Buy => *buy_pct,
                    Side::Sell => *sell_pct,
                };
                (notional * pct / 100.0).max(*min_fee)
            }
            Self::Fixed { per_trade } => *per_trade,
            Self::PerShare {
                per_share,
                min_fee,
            } => (qty * per_share).max(*min_fee),
            Self::Tiered { tiers, default } => {
                // Pilih tier dengan threshold tertinggi yang terpenuhi (tier
                // diharapkan urut naik); jika tidak ada, pakai default.
                let mut chosen: Option<&CommissionTier> = None;
                for t in tiers.iter().take(5) {
                    let met = if t.threshold_is_shares {
                        qty >= t.threshold
                    } else {
                        notional >= t.threshold
                    };
                    if met {
                        chosen = Some(t);
                    }
                }
                chosen.unwrap_or(default).fee(notional, qty)
            }
        };
        f.max(0.0)
    }
}

/// Model slippage. Persentase dalam persen (0.1 = 0,1%); bps dalam basis poin.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SlippageModel {
    None,
    Percent { pct: f64 },
    Ticks { ticks: f64 },
    Bps { bps: f64 },
}

impl Default for SlippageModel {
    fn default() -> Self {
        Self::None
    }
}

impl SlippageModel {
    /// Geser harga fill merugikan sisi order.
    pub fn adjust(&self, side: Side, price: f64, tick: f64) -> f64 {
        let delta = match self {
            Self::None => 0.0,
            Self::Percent { pct } => price * pct / 100.0,
            Self::Ticks { ticks } => ticks * tick,
            Self::Bps { bps } => price * bps / 10_000.0,
        };
        match side {
            Side::Buy => price + delta,
            Side::Sell => (price - delta).max(0.0),
        }
    }
}

/// Model ukuran posisi. Untuk formula AFL-like, `PositionSize` dapat menimpa ini.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SizingModel {
    FixedShares { shares: f64 },
    FixedCapital { amount: f64 },
    PercentEquity { pct: f64 },
}

impl Default for SizingModel {
    fn default() -> Self {
        Self::PercentEquity { pct: 100.0 }
    }
}

/// Mode backtest untuk jalur portofolio (G1/G2).
/// Hanya `Regular`, `RawMulti`, dan `Rotational` wajib berfungsi pada fase ini;
/// `Raw`, `Raw2`, dan `Raw2Multi` boleh diperlakukan sama dengan `RawMulti`
/// (dicatat di README).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BacktestMode {
    Regular,
    Raw,
    #[serde(alias = "rawmulti")]
    RawMulti,
    Raw2,
    #[serde(alias = "raw2multi")]
    Raw2Multi,
    Rotational,
}

impl Default for BacktestMode {
    fn default() -> Self {
        Self::Regular
    }
}

/// Konfigurasi portofolio multi-simulasi (G1). Semua field opsional dengan
/// default yang sama dengan perilaku single-symbol.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PortfolioConfig {
    /// Maksimal total posisi yang dapat dipegang sekaligus (default 1).
    #[serde(default = "default_max_open_positions")]
    pub max_open_positions: usize,
    /// Batas posisi long (None = tidak dibatasi).
    #[serde(default)]
    pub max_open_long: Option<usize>,
    /// Batas posisi short (None = tidak dibatasi).
    #[serde(default)]
    pub max_open_short: Option<usize>,
    /// Peringkat terburuk yang masih boleh dipegang (None = semua).
    #[serde(default)]
    pub worst_rank_held: Option<usize>,
    /// Batas jumlah kandidat yang boleh dipilih (None = tidak dibatasi).
    #[serde(default)]
    pub max_ranked: Option<usize>,
    /// Long dan short memakai urutan ranking terpisah (default false).
    #[serde(default)]
    pub separate_long_short_rank: bool,
    /// Mode rotasi: hanya posisi peringkat terbaik yang boleh dipegang.
    #[serde(default)]
    pub rotational: bool,
    /// Mode backtest (default Regular).
    #[serde(default)]
    pub backtest_mode: BacktestMode,
    /// Izinkan pemotongan qty ke kas tersedia saat entry (default false = tolak entry bila kas tidak cukup).
    #[serde(default)]
    pub allow_position_shrinking: bool,
}

fn default_max_open_positions() -> usize {
    1
}

impl Default for PortfolioConfig {
    fn default() -> Self {
        Self {
            max_open_positions: 1,
            max_open_long: None,
            max_open_short: None,
            worst_rank_held: None,
            max_ranked: None,
            separate_long_short_rank: false,
            rotational: false,
            backtest_mode: BacktestMode::default(),
            allow_position_shrinking: false,
        }
    }
}

/// Jenis order eksekusi (T1.1). Default `Market` = perilaku lama.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    Market,
    Limit,
    Stop,
    StopLimit,
}

impl Default for OrderType {
    fn default() -> Self {
        Self::Market
    }
}

impl OrderType {
    pub fn from_code(code: f64) -> Option<Self> {
        if !code.is_finite() {
            return None;
        }
        match code.round() as i64 {
            0 => Some(Self::Market),
            1 => Some(Self::Limit),
            2 => Some(Self::Stop),
            3 => Some(Self::StopLimit),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Market => "market",
            Self::Limit => "limit",
            Self::Stop => "stop",
            Self::StopLimit => "stop_limit",
        }
    }
}

/// Masa berlaku order pending.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TimeInForce {
    /// Hanya berlaku pada bar pertama yang eligible; sisa/expired dibatalkan.
    Day,
    /// Berlaku sampai terisi penuh, dibatalkan, atau melewati `max_pending_bars`.
    Gtc,
}

impl Default for TimeInForce {
    fn default() -> Self {
        Self::Day
    }
}

/// Status order pada `OrderRecord`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OrderState {
    Pending,
    PartiallyFilled,
    Filled,
    Cancelled,
    Expired,
    Rejected,
}

impl OrderState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::PartiallyFilled => "partially_filled",
            Self::Filled => "filled",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
            Self::Rejected => "rejected",
        }
    }
}

/// Konfigurasi eksekusi order realistis (opt-in). Semua field `#[serde(default)]`.
/// `None` pada `BacktestConfig.order_execution` = perilaku market lama persis.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OrderExecutionConfig {
    /// Jenis order default semua sisi (dapat ditimpa per-sisi oleh formula).
    #[serde(default)]
    pub order_type: OrderType,
    /// Masa berlaku order non-market.
    #[serde(default)]
    pub time_in_force: TimeInForce,
    /// Batas partisipasi volume bar dalam persen (None/100 = tanpa batas).
    #[serde(default)]
    pub max_volume_pct: Option<f64>,
    /// Minimum lembar yang boleh terisi dalam satu fill (di bawah ini tidak terisi).
    #[serde(default)]
    pub min_fill_qty: Option<f64>,
    /// Izinkan partial fill (default false = qty penuh atau tidak terisi).
    #[serde(default)]
    pub allow_partial_fills: bool,
    /// Batas umur order pending dalam bar sejak bar pertama eligible.
    #[serde(default)]
    pub max_pending_bars: Option<u32>,
}

impl Default for OrderExecutionConfig {
    fn default() -> Self {
        Self {
            order_type: OrderType::Market,
            time_in_force: TimeInForce::Day,
            max_volume_pct: None,
            min_fill_qty: None,
            allow_partial_fills: false,
            max_pending_bars: None,
        }
    }
}

/// Satu eksekusi (sebagian/seluruh) dari sebuah order.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FillRecord {
    pub ts: i64,
    pub qty: f64,
    pub price: f64,
    pub commission: f64,
    pub slippage: f64,
}

/// Jejak audit order (market/limit/stop/stop-limit) untuk UI, laporan, replay.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OrderRecord {
    pub id: usize,
    /// Simbol (diisi pada backtest portofolio; None = single-symbol).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// "buy" atau "sell" (sisi eksekusi order).
    pub side: String,
    /// "entry", "exit", "scale_in", "scale_out", "stop", "rotation", "end_of_data".
    pub purpose: String,
    pub order_type: OrderType,
    pub state: OrderState,
    /// Qty yang diminta (total target order).
    pub qty: f64,
    pub filled_qty: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_price: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_price: Option<f64>,
    pub created_ts: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fill_ts: Option<i64>,
    #[serde(default)]
    pub avg_fill_price: f64,
    #[serde(default)]
    pub fills: Vec<FillRecord>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// Konfigurasi backtest lengkap. Default = preset IDX (modal Rp 100 juta, fee IDX).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BacktestConfig {
    #[serde(default = "default_cash")]
    pub initial_cash: f64,
    #[serde(default)]
    pub commission: CommissionModel,
    #[serde(default)]
    pub slippage: SlippageModel,
    #[serde(default)]
    pub sizing: SizingModel,
    #[serde(default)]
    pub execution: ExecutionTiming,
    #[serde(default = "default_true")]
    pub close_at_end: bool,
    /// Simbol benchmark (default IHSG / ^JKSE).
    #[serde(default)]
    pub benchmark: Option<String>,
    /// Tingkat bebas risiko tahunan (desimal, 0.0 = 0%).
    #[serde(default)]
    pub risk_free_rate: f64,
    /// Batas awal/akhir (epoch ms) dapat dikirim langsung dari server setelah parse tanggal.
    #[serde(default)]
    pub start: Option<i64>,
    #[serde(default)]
    pub end: Option<i64>,
    /// Konfigurasi portofolio multi-simulasi (None = jalur single-symbol).
    #[serde(default)]
    pub portfolio: Option<PortfolioConfig>,
    /// Konfigurasi order realistis (limit/stop/partial fill). None = market lama.
    #[serde(default)]
    pub order_execution: Option<OrderExecutionConfig>,
}

fn default_cash() -> f64 {
    100_000_000.0
}
fn default_true() -> bool {
    true
}

impl Default for BacktestConfig {
    fn default() -> Self {
        Self {
            initial_cash: default_cash(),
            commission: CommissionModel::default(),
            slippage: SlippageModel::default(),
            sizing: SizingModel::default(),
            execution: ExecutionTiming::default(),
            close_at_end: true,
            benchmark: Some("IHSG".into()),
            risk_free_rate: 0.0,
            start: None,
            end: None,
            portfolio: None,
            order_execution: None,
        }
    }
}

/// Pilihan strategi: bawaan (nama + parameter) atau formula AFL-like.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StrategySelection {
    Builtin {
        name: String,
        #[serde(default)]
        params: serde_json::Value,
    },
    Formula {
        code: String,
        /// Nilai parameter `Optimize()`/`Param()` yang dipakai saat evaluasi.
        /// Kosong = pakai nilai default di formula. Disimpan di manifest agar
        /// hasil optimasi reproducible.
        #[serde(default)]
        params: std::collections::BTreeMap<String, f64>,
    },
}

impl StrategySelection {
    pub fn label(&self) -> String {
        match self {
            Self::Builtin { name, .. } => name.clone(),
            Self::Formula { .. } => "formula".into(),
        }
    }
}

/// Manifest run untuk reproduksibilitas.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunManifest {
    pub id: String,
    pub created_at: i64,
    pub engine_version: String,
    pub app_version: String,
    pub symbol: String,
    pub instrument: Instrument,
    pub bars_hash: String,
    pub bars_count: usize,
    pub start_ts: i64,
    pub end_ts: i64,
    pub adjusted: bool,
    pub data_source: Option<String>,
    pub strategy: StrategySelection,
    pub config: BacktestConfig,
    pub benchmark_symbol: Option<String>,
    pub benchmark_hash: Option<String>,
    /// Peringatan diagnostik formula (mis. Foreign simbol tidak ditemukan).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl RunManifest {
    pub fn compute_id(&self) -> String {
        let basis = serde_json::json!({
            "engine_version": self.engine_version,
            "symbol": self.symbol,
            "bars_hash": self.bars_hash,
            "strategy": self.strategy,
            "config": self.config,
            "benchmark_hash": self.benchmark_hash,
        });
        sha256_hex(basis.to_string().as_bytes())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    // Test T1.1 (diharapkan): BacktestMode + PortfolioConfig + field portfolio
    // pada BacktestConfig, dengan default yang membuat config lama tetap jalan.

    #[test]
    fn backtest_mode_default_is_regular() {
        assert_eq!(BacktestMode::default(), BacktestMode::Regular);
    }

    #[test]
    fn backtest_mode_serde_accepts_ui_and_legacy_names() {
        let ui: BacktestMode = serde_json::from_str("\"raw_multi\"").unwrap();
        assert_eq!(ui, BacktestMode::RawMulti);
        let legacy: BacktestMode = serde_json::from_str("\"rawmulti\"").unwrap();
        assert_eq!(legacy, BacktestMode::RawMulti);
        let ui2: BacktestMode = serde_json::from_str("\"raw2_multi\"").unwrap();
        assert_eq!(ui2, BacktestMode::Raw2Multi);
        let legacy2: BacktestMode = serde_json::from_str("\"raw2multi\"").unwrap();
        assert_eq!(legacy2, BacktestMode::Raw2Multi);
        assert_eq!(serde_json::to_string(&BacktestMode::RawMulti).unwrap(), "\"raw_multi\"");
        assert_eq!(serde_json::to_string(&BacktestMode::Rotational).unwrap(), "\"rotational\"");
    }

    #[test]
    fn portfolio_config_defaults() {
        let p = PortfolioConfig::default();
        assert_eq!(p.max_open_positions, 1);
        assert_eq!(p.max_open_long, None);
        assert_eq!(p.max_open_short, None);
        assert_eq!(p.worst_rank_held, None);
        assert_eq!(p.max_ranked, None);
        assert!(!p.separate_long_short_rank);
        assert!(!p.rotational);
        assert_eq!(p.backtest_mode, BacktestMode::Regular);
        assert!(!p.allow_position_shrinking);
    }

    #[test]
    fn old_backtest_config_without_portfolio_still_deserializes() {
        let json = r#"{
            "initial_cash": 100000000,
            "commission": {"type": "percent", "buy_pct": 0.15, "sell_pct": 0.25, "min_fee": 0},
            "slippage": {"type": "none"},
            "sizing": {"type": "percent_equity", "pct": 100.0},
            "execution": "next_open",
            "close_at_end": true,
            "benchmark": "IHSG",
            "risk_free_rate": 0.0,
            "start": null,
            "end": null
        }"#;
        let cfg: BacktestConfig = serde_json::from_str(json).unwrap();
        assert!(cfg.portfolio.is_none());
        // round-trip tanpa field portfolio
        let out = serde_json::to_string(&cfg).unwrap();
        let cfg2: BacktestConfig = serde_json::from_str(&out).unwrap();
        assert!(cfg2.portfolio.is_none());
    }

    #[test]
    fn portfolio_config_round_trip() {
        let p = PortfolioConfig {
            max_open_positions: 2,
            max_open_long: Some(1),
            max_open_short: None,
            worst_rank_held: Some(3),
            max_ranked: Some(5),
            separate_long_short_rank: true,
            rotational: false,
            backtest_mode: BacktestMode::RawMulti,
            allow_position_shrinking: true,
        };
        let json = serde_json::to_string(&p).unwrap();
        let p2: PortfolioConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(p, p2);
        // Partial (field kosong) juga boleh dibaca: semua default.
        let p3: PortfolioConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(p3, PortfolioConfig::default());
    }

    #[test]
    fn tiered_commission_picks_first_matching_tier() {
        let model = CommissionModel::Tiered {
            tiers: vec![
                CommissionTier { threshold: 0.0, pct: 0.1, ..Default::default() },
                CommissionTier { threshold: 1_000_000.0, pct: 0.2, ..Default::default() },
            ],
            default: CommissionTier { per_trade: 5.0, ..Default::default() },
        };
        // notional 500.000 -> tier 1: 0.1% = 500
        assert!((model.fee(Side::Buy, 100.0, 5_000.0) - 500.0).abs() < 1e-9);
        // notional 2.000.000 -> tier 2: 0.2% = 4000
        assert!((model.fee(Side::Buy, 100.0, 20_000.0) - 4_000.0).abs() < 1e-9);
    }

    #[test]
    fn tiered_commission_applies_min_and_max() {
        let model = CommissionModel::Tiered {
            tiers: vec![CommissionTier {
                threshold: 0.0,
                pct: 0.1,
                min: Some(100.0),
                max: Some(1_000.0),
                ..Default::default()
            }],
            default: CommissionTier::default(),
        };
        // notional 50.000 -> 0.1% = 50 < min 100 -> 100
        assert!((model.fee(Side::Buy, 100.0, 500.0) - 100.0).abs() < 1e-9);
        // notional 5.000.000 -> 0.1% = 5000 > max 1000 -> 1000
        assert!((model.fee(Side::Buy, 100.0, 50_000.0) - 1_000.0).abs() < 1e-9);
    }

    #[test]
    fn tiered_commission_by_shares() {
        let model = CommissionModel::Tiered {
            tiers: vec![
                CommissionTier { threshold: 0.0, per_share: 0.01, threshold_is_shares: true, ..Default::default() },
                CommissionTier { threshold: 1_000.0, per_share: 0.02, threshold_is_shares: true, ..Default::default() },
            ],
            default: CommissionTier::default(),
        };
        // qty 500 -> tier 1: 5
        assert!((model.fee(Side::Buy, 100.0, 500.0) - 5.0).abs() < 1e-9);
        // qty 2000 -> tier 2: 40
        assert!((model.fee(Side::Buy, 100.0, 2_000.0) - 40.0).abs() < 1e-9);
    }

    #[test]
    fn tiered_commission_serde_roundtrip() {
        let model = CommissionModel::Tiered {
            tiers: vec![CommissionTier { threshold: 0.0, pct: 0.15, min: Some(1.0), ..Default::default() }],
            default: CommissionTier { per_trade: 2.0, ..Default::default() },
        };
        let json = serde_json::to_string(&model).unwrap();
        let back: CommissionModel = serde_json::from_str(&json).unwrap();
        assert_eq!(model, back);
        // model lama tetap terbaca
        let old: CommissionModel =
            serde_json::from_str(r#"{"type":"percent","buy_pct":0.15,"sell_pct":0.25}"#).unwrap();
        assert_eq!(old, CommissionModel::Percent { buy_pct: 0.15, sell_pct: 0.25, min_fee: 0.0 });
    }

    #[test]
    fn backtest_config_with_portfolio_round_trip() {
        let cfg = BacktestConfig {
            portfolio: Some(PortfolioConfig {
                max_open_positions: 3,
                ..Default::default()
            }),
            ..Default::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let cfg2: BacktestConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(cfg2.portfolio.unwrap().max_open_positions, 3);
    }
}
