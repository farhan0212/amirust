export interface Bar {
  ts: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
}

export interface Instrument {
  symbol: string;
  name?: string | null;
  exchange: string;
  currency: string;
  tz: string;
  lot_size: number;
  tick_size: number;
  use_idx_tick_bands: boolean;
}

export interface SymbolInfo {
  symbol: string;
  bars: number;
  start_ts: number;
  end_ts: number;
  adjusted: boolean;
  source: string;
  updated_at: number;
}

export interface ParamSpec {
  name: string;
  label: string;
  default: number;
  min: number;
  max: number;
  step: number;
  integer: boolean;
}

export interface StrategyDescriptor {
  name: string;
  label: string;
  description: string;
  params: ParamSpec[];
}

export interface FormulaTemplate {
  name: string;
  code: string;
}

export interface FormulaParam {
  name: string;
  default: number;
  min: number;
  max: number;
  step: number;
}

export interface EquityPoint {
  ts: number;
  equity: number;
  drawdown: number;
  cash: number;
  position: number;
  close: number;
  benchmark: number | null;
}

export interface Trade {
  id: number;
  side: string;
  qty: number;
  entry_ts: number;
  exit_ts: number;
  entry_price: number;
  exit_price: number;
  pnl: number;
  pnl_pct: number;
  commission: number;
  slippage: number;
  bars_held: number;
  exit_reason: string;
  symbol?: string | null;
  leg_index?: number | null;
  leg_count?: number | null;
  avg_entry_price?: number | null;
}

export interface OverlaySeries {
  name: string;
  values: (number | null)[];
}

export interface MonthlyReturn {
  year: number;
  month: number;
  ret: number;
}

export interface YearlyReturn {
  year: number;
  ret: number;
}

export interface Metrics {
  initial_equity: number;
  final_equity: number;
  total_return: number;
  cagr: number;
  volatility: number;
  sharpe: number | null;
  sortino: number | null;
  calmar: number | null;
  max_drawdown: number;
  max_drawdown_duration_bars: number;
  max_drawdown_start_ts: number | null;
  max_drawdown_end_ts: number | null;
  recovery_ts: number | null;
  exposure: number;
  turnover: number;
  trades: number;
  win_rate: number;
  profit_factor: number | null;
  expectancy: number;
  avg_win: number | null;
  avg_loss: number | null;
  largest_win: number | null;
  largest_loss: number | null;
  avg_holding_bars: number;
  total_commission: number;
  total_slippage: number;
  realized_pnl: number;
  benchmark_return: number | null;
  alpha: number | null;
  beta: number | null;
  correlation: number | null;
  risk_free_rate: number;
}

export interface Manifest {
  id: string;
  created_at: number;
  engine_version: string;
  app_version: string;
  symbol: string;
  instrument: Instrument;
  bars_hash: string;
  bars_count: number;
  start_ts: number;
  end_ts: number;
  adjusted: boolean;
  data_source: string | null;
  strategy: any;
  config: any;
  benchmark_symbol: string | null;
  benchmark_hash: string | null;
}

export interface OrderRecord {
  id: number;
  symbol?: string | null;
  side: string;
  purpose: string;
  order_type: string;
  state: string;
  qty: number;
  filled_qty: number;
  limit_price?: number | null;
  stop_price?: number | null;
  created_ts: number;
  last_fill_ts?: number | null;
  avg_fill_price: number;
  fills: { ts: number; qty: number; price: number; commission: number; slippage: number }[];
  reason: string;
}

export interface BacktestResult {
  manifest: Manifest;
  metrics: Metrics;
  equity_curve: EquityPoint[];
  trades: Trade[];
  monthly_returns: MonthlyReturn[];
  yearly_returns: YearlyReturn[];
  overlays: OverlaySeries[];
  orders?: OrderRecord[];
  custom_metrics?: Record<string, number>;
}

export interface PortfolioConfig {
  max_open_positions: number;
  max_open_long: number | null;
  max_open_short: number | null;
  worst_rank_held: number | null;
  max_ranked: number | null;
  separate_long_short_rank: boolean;
  rotational: boolean;
  backtest_mode: 'regular' | 'raw' | 'raw_multi' | 'raw2' | 'raw2_multi' | 'rotational';
  allow_position_shrinking?: boolean;
}

export interface PortfolioSymbolStat {
  symbol: string;
  bars: number;
  start_ts: number;
  end_ts: number;
  trades: number;
  wins: number;
  win_rate: number;
  net_pnl: number;
  profit_factor: number | null;
  commission: number;
  slippage: number;
  gross_profit: number;
  gross_loss: number;
  expectancy: number;
  avg_win: number | null;
  avg_loss: number | null;
  largest_win: number | null;
  largest_loss: number | null;
  avg_holding_bars: number;
}

export interface PortfolioResult extends BacktestResult {
  symbol_stats: PortfolioSymbolStat[];
  skipped_symbols: string[];
}

export interface IndicatorLine {
  key: string;
  label: string;
  kind: string;
  period: number;
  color?: string;
  values: (number | null)[];
}

export interface IndicatorConfig {
  id: string;
  kind: 'sma' | 'ema' | 'bollinger';
  label: string;
  period: number;
  enabled: boolean;
  color: string;
}

export interface RunSummary {
  id: string;
  created_at: number;
  symbol: string;
  strategy: string;
  total_return: number;
  cagr: number;
  max_drawdown: number;
  trades: number;
  initial_cash: number;
}

export interface BarPayload {
  symbol: string;
  instrument: Instrument;
  adjusted: boolean;
  source: string;
  bars: Bar[];
}

export interface StrategyPayload {
  strategies: StrategyDescriptor[];
  formula_templates: FormulaTemplate[];
}

export type Objective =
  | 'total_return'
  | 'cagr'
  | 'sharpe'
  | 'sortino'
  | 'calmar'
  | 'profit_factor'
  | 'expectancy'
  | 'final_equity'
  | `custom:${string}`;

export interface ParamRange {
  name: string;
  start: number;
  end: number;
  step: number;
}

export interface SummaryMetrics {
  total_return: number;
  cagr: number;
  sharpe: number | null;
  sortino: number | null;
  calmar: number | null;
  max_drawdown: number;
  trades: number;
  win_rate: number;
  profit_factor: number | null;
  expectancy: number;
  final_equity: number;
  volatility: number;
  exposure: number;
}

export interface GridCell {
  params: Record<string, number>;
  score: number | null;
  eligible: boolean;
  metrics: SummaryMetrics;
}

export interface GridResult {
  symbol: string;
  strategy: string;
  objective: Objective;
  param_names: string[];
  cells: GridCell[];
  best: GridCell | null;
  total_combinations: number;
  evaluated: number;
  skipped: number;
  notes: string[];
  elapsed_ms: number;
  bars_count: number;
  start_ts: number;
  end_ts: number;
  min_trades: number;
  engine?: string;
  runs?: number;
  max_eval?: number;
  engine_options?: Record<string, number>;
}

export interface WalkForwardConfig {
  in_sample_bars: number;
  out_sample_bars: number;
  step_bars?: number | null;
  anchored: boolean;
  objective: Objective;
  min_trades: number;
  max_combinations: number;
}

export interface WalkForwardWindow {
  index: number;
  is_start_ts: number;
  is_end_ts: number;
  oos_start_ts: number;
  oos_end_ts: number;
  is_bars: number;
  oos_bars: number;
  best_params: Record<string, number>;
  is_score: number | null;
  is_metrics: SummaryMetrics;
  oos_metrics: SummaryMetrics;
  oos_efficiency: number | null;
}

export interface WalkForwardResult {
  symbol: string;
  strategy: string;
  objective: Objective;
  param_names: string[];
  config: WalkForwardConfig;
  windows: WalkForwardWindow[];
  combined_metrics: Metrics;
  equity_curve: EquityPoint[];
  trades: Trade[];
  oos_efficiency: number | null;
  elapsed_ms: number;
  evaluated_combinations: number;
  skipped_combinations: number;
}

export type MonteCarloMethod = 'daily_returns' | 'trade_bootstrap';

export interface Percentiles {
  p5: number;
  p25: number;
  p50: number;
  p75: number;
  p95: number;
  mean: number;
}

export interface HistBin {
  lo: number;
  hi: number;
  count: number;
}

export interface MonteCarloResult {
  method: MonteCarloMethod;
  runs: number;
  seed: number;
  horizon: number;
  initial_equity: number;
  total_return: Percentiles;
  max_drawdown: Percentiles;
  final_equity: Percentiles;
  prob_profit: number;
  prob_drawdown_gt_20: number;
  prob_drawdown_gt_30: number;
  observed_total_return: number;
  observed_max_drawdown: number;
  observed_trades: number;
  total_return_hist: HistBin[];
  max_drawdown_hist: HistBin[];
}