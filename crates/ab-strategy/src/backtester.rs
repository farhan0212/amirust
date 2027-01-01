//! Antarmuka Custom Backtester Interface (G11): host engine menyediakan objek
//! Backtester/Trade/OpenPos/Signal/Stats kepada interpreter formula.

#[derive(Clone, Debug, Default)]
pub struct TradeView {
    pub symbol: String,
    pub entry_price: f64,
    pub exit_price: f64,
    pub entry_time: i64,
    pub exit_time: i64,
    pub shares: f64,
    pub pnl: f64,
    pub commission: f64,
    pub bars_in_trade: usize,
    pub is_long: bool,
    pub is_open: bool,
    pub reason: String,
    pub leg_index: usize,
}

#[derive(Clone, Debug, Default)]
pub struct OpenPosView {
    pub symbol: String,
    pub shares: f64,
    pub price: f64,
    pub entry_price: f64,
    pub pnl: f64,
    pub is_long: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SignalView {
    pub symbol: String,
    pub bar: usize,
    pub is_buy: bool,
    pub is_sell: bool,
    pub is_short: bool,
    pub is_cover: bool,
    pub price: f64,
    pub score: f64,
    pub position_size: f64,
}

#[derive(Clone, Debug, Default)]
pub struct StatsView {
    pub net_profit: f64,
    pub car: f64,
    pub max_drawdown: f64,
    pub sharpe: f64,
    pub num_trades: usize,
    pub win_rate: f64,
    pub profit_factor: f64,
    pub total_return: f64,
    pub cagr: f64,
    pub final_equity: f64,
    pub initial_equity: f64,
    pub commission: f64,
    pub slippage: f64,
    pub exposure: f64,
    pub ulnar_index: f64,
    pub recovery_factor: f64,
    pub payoff_ratio: f64,
}

/// Implementasi host di ab-engine. Semua method mengembalikan Result<_, String>
/// agar error runtime dapat dilaporkan dengan baris/kolom oleh interpreter.
pub trait BacktesterHost {
    fn pre_process(&mut self) -> Result<(), String>;
    fn process_trade_signals(&mut self, bar: usize) -> Result<(), String>;
    fn handle_stops(&mut self) -> Result<(), String>;
    fn post_process(&mut self) -> Result<(), String>;

    fn cash(&self) -> f64;
    fn equity(&self) -> f64;
    fn initial_equity(&self) -> f64;
    fn position_count(&self) -> usize;
    fn long_count(&self) -> usize;
    fn short_count(&self) -> usize;
    fn bars(&self) -> usize;
    fn symbols(&self) -> Vec<String>;
    fn symbol(&self) -> String;

    fn trades(&self) -> Vec<TradeView>;
    fn open_positions(&self) -> Vec<OpenPosView>;
    fn signals(&self) -> Vec<SignalView>;
    fn stats(&self) -> StatsView;

    fn enter_trade(
        &mut self,
        symbol: &str,
        price: f64,
        shares: f64,
        round_lot: bool,
    ) -> Result<f64, String>;
    fn exit_trade(&mut self, symbol: &str, price: f64, shares: f64) -> Result<f64, String>;
    fn scale_trade(&mut self, symbol: &str, price: f64, shares: f64) -> Result<f64, String>;
    fn cancel_pending_orders(&mut self, symbol: &str) -> Result<usize, String>;
    fn add_custom_metric(&mut self, name: &str, value: f64, combine: f64) -> Result<(), String>;
}
