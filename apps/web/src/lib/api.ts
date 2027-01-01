import type {
  BacktestResult,
  BarPayload,
  FormulaParam,
  FormulaTemplate,
  GridResult,
  IndicatorLine,
  MonteCarloMethod,
  MonteCarloResult,
  Objective,
  ParamRange,
  PortfolioConfig,
  PortfolioResult,
  RunSummary,
  StrategyDescriptor,
  SymbolInfo,
  WalkForwardConfig,
  WalkForwardResult,
} from './types';

async function api<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch('/api' + path, {
    headers: { 'Content-Type': 'application/json' },
    ...init,
  });
  if (!res.ok) {
    let msg = res.statusText;
    try {
      const j = await res.json();
      if (j?.error) msg = j.error;
    } catch {
      /* ignore */
    }
    throw new Error(msg);
  }
  return (await res.json()) as T;
}

export const getSymbols = () => api<SymbolInfo[]>('/symbols');

export const getBars = (symbol: string) => api<BarPayload>(`/bars/${encodeURIComponent(symbol)}`);

export const fetchSymbol = (symbol: string, adjusted: boolean) =>
  api<{ ok: boolean; symbol: string; meta: SymbolInfo }>('/symbols/fetch', {
    method: 'POST',
    body: JSON.stringify({ symbol, adjusted }),
  });

export const importCsv = (symbol: string, csv: string, adjusted: boolean) =>
  api<{ ok: boolean; symbol: string; bars: number; skipped: number; warnings: string[]; meta: SymbolInfo }>(
    '/symbols/import',
    { method: 'POST', body: JSON.stringify({ symbol, csv, adjusted }) },
  );

export const deleteSymbol = (symbol: string) =>
  api<{ ok: boolean }>(`/symbols/${encodeURIComponent(symbol)}`, { method: 'DELETE' });

export const getIndicators = (symbol: string, indicators: { name: string; period?: number; period2?: number }[]) =>
  api<{ symbol: string; lines: IndicatorLine[] }>('/indicators', {
    method: 'POST',
    body: JSON.stringify({ symbol, indicators }),
  });

export const getStrategies = () =>
  api<{ strategies: StrategyDescriptor[]; formula_templates: FormulaTemplate[] }>('/strategies');

export const getFormulaParams = (code: string) =>
  api<{ params: FormulaParam[] }>('/formula/params', {
    method: 'POST',
    body: JSON.stringify({ code }),
  });

export interface BacktestPayload {
  symbol: string;
  strategy: any;
  config: any;
  start_date?: string | null;
  end_date?: string | null;
}

export const runBacktest = (payload: BacktestPayload) =>
  api<BacktestResult>('/backtest', { method: 'POST', body: JSON.stringify(payload) });

export interface PortfolioBacktestPayload {
  symbols: string[];
  strategy: any;
  config: any;
  portfolio: PortfolioConfig;
  start_date?: string | null;
  end_date?: string | null;
}

export const runBacktestPortfolio = (payload: PortfolioBacktestPayload) =>
  api<PortfolioResult>('/backtest-portfolio', { method: 'POST', body: JSON.stringify(payload) });

export const getRuns = () => api<{ runs: RunSummary[] }>('/runs');

export const getRun = (id: string) => api<BacktestResult>(`/runs/${encodeURIComponent(id)}`);

export interface OptimizePayload extends BacktestPayload {
  param_ranges: ParamRange[];
  objective: Objective;
  min_trades?: number;
  max_combinations?: number;
}

export const runOptimize = (payload: OptimizePayload) =>
  api<GridResult>('/optimize', { method: 'POST', body: JSON.stringify(payload) });

export interface WalkForwardPayload extends BacktestPayload {
  param_ranges: ParamRange[];
  wf: WalkForwardConfig;
}

export const runWalkForward = (payload: WalkForwardPayload) =>
  api<WalkForwardResult>('/walkforward', { method: 'POST', body: JSON.stringify(payload) });

export interface MonteCarloPayload {
  runs?: number;
  seed?: number;
  method?: MonteCarloMethod;
  horizon_days?: number | null;
}

export const runMonteCarlo = (runId: string, payload: MonteCarloPayload) =>
  api<MonteCarloResult>(`/runs/${encodeURIComponent(runId)}/montecarlo`, {
    method: 'POST',
    body: JSON.stringify(payload),
  });

export const exportUrl = (runId: string, format: 'html' | 'pdf' | 'csv' | 'orders_csv' | 'equity_csv' | 'json') =>
  `/api/runs/${encodeURIComponent(runId)}/export?format=${format}`;