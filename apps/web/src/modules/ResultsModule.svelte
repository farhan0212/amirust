<script lang="ts">
  import ResultsPanel from '../components/ResultsPanel.svelte';
  import EquityChart from '../components/EquityChart.svelte';
  import DrawdownChart from '../components/DrawdownChart.svelte';
  import type { BacktestResult, StrategyDescriptor, Trade } from '../lib/types';
  import { fmtCompactIdr, fmtPct, fmtPctPlain, toneClass } from '../lib/format';

  export let result: BacktestResult | null = null;
  export let selectedTradeId: number | null = null;
  export let basePayload: any = null;
  export let strategyDesc: StrategyDescriptor | undefined = undefined;
  export let strategyMode = '';
  export let onSelectTrade: (tr: Trade) => void = () => {};
  export let onApplyParams: (params: Record<string, number>) => void = () => {};
</script>

<div class="module-page">
  <div class="page-head">
    <div>
      <h2 class="page-title">Hasil</h2>
      <div class="page-sub">Ringkasan, trade, statistik per simbol, dan analisis robustness (optimasi / walk-forward / monte carlo).</div>
    </div>
    <div class="page-head-actions">
      {#if result}
        <span class="badge blue">{result.metrics.trades} trade</span>
        <span class="badge {result.metrics.total_return >= 0 ? 'green' : 'red'}">{fmtPct(result.metrics.total_return)}</span>
      {:else}
        <span class="badge">Belum ada hasil</span>
      {/if}
    </div>
  </div>

  <div class="mini-charts">
    <div class="card">
      <div class="mini-head">
        <span class="title">Kurva Ekuitas {result?.manifest.benchmark_symbol ? `vs ${result.manifest.benchmark_symbol}` : ''}</span>
        {#if result}
          <span class="val mono">{fmtCompactIdr(result.metrics.final_equity)} <span class={toneClass(result.metrics.total_return)}>{fmtPct(result.metrics.total_return)}</span></span>
        {/if}
      </div>
      {#if result}
        <EquityChart curve={result.equity_curve} />
      {:else}
        <div class="empty-state" style="padding:44px 12px">Kurva ekuitas muncul setelah backtest dijalankan.</div>
      {/if}
    </div>
    <div class="card">
      <div class="mini-head">
        <span class="title">Drawdown (Underwater)</span>
        {#if result}
          <span class="val mono neg">{fmtPctPlain(result.metrics.max_drawdown)}</span>
        {/if}
      </div>
      {#if result}
        <DrawdownChart curve={result.equity_curve} />
      {:else}
        <div class="empty-state" style="padding:44px 12px">Belum ada data drawdown.</div>
      {/if}
    </div>
  </div>

  <ResultsPanel
    {result}
    {selectedTradeId}
    {onSelectTrade}
    {basePayload}
    {strategyDesc}
    {strategyMode}
    {onApplyParams}
  />
</div>

<style>
  .module-page { display:flex; flex-direction:column; gap:14px; min-height:0; }
  .page-head { display:flex; justify-content:space-between; align-items:flex-start; gap:16px; flex-wrap:wrap; }
  .page-title { margin:0; font-size:20px; font-weight:700; color:var(--text); }
  .page-sub { margin-top:4px; color:var(--muted); font-size:12px; }
  .page-head-actions { display:flex; gap:8px; align-items:center; }
</style>
