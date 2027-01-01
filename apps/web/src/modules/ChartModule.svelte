<script lang="ts">
  import CandleChart from '../components/CandleChart.svelte';
  import type { Bar, IndicatorConfig, IndicatorLine, Instrument, Trade } from '../lib/types';

  export let activeSymbol = '';
  export let instrument: Instrument | null = null;
  export let bars: Bar[] = [];
  export let barsAdjusted = true;
  export let barsSource = '';
  export let loadingBars = false;
  export let indCfg: IndicatorConfig[] = [];
  export let overlayLines: IndicatorLine[] = [];
  export let formulaLines: { name: string; points: { time: number; value: number }[] }[] = [];
  export let chartTrades: Trade[] = [];
  export let selectedTradeId: number | null = null;
  export let onToggleIndicator: (c: IndicatorConfig) => void = () => {};

  let chartRef: any;
  export function focusTrade(tr: Trade) {
    chartRef?.focusTrade?.(tr);
  }
  export function resetZoom() {
    chartRef?.resetZoom?.();
  }
</script>

<div class="module-page">
  <div class="page-head">
    <div>
      <h2 class="page-title">Chart</h2>
      <div class="page-sub">Grafik harga harian, overlay indikator, dan penanda trade.</div>
    </div>
    <div class="page-head-actions">
      {#if activeSymbol}<span class="badge blue">{activeSymbol}</span>{/if}
      <span class="badge">{bars.length.toLocaleString('id-ID')} bar</span>
    </div>
  </div>

  <div class="card chart-card">
    <div class="chart-toolbar">
      <div style="display:flex; align-items:center; gap:8px; min-width:0;">
        <span class="sym-title">{activeSymbol || '—'}</span>
        {#if instrument}
          <span class="badge blue">{instrument.exchange}</span>
          <span class="badge">{instrument.currency}</span>
        {/if}
        {#if barsAdjusted}<span class="badge green">ADJ</span>{:else}<span class="badge amber">RAW</span>{/if}
        {#if instrument?.name}<span class="sym-name" title={instrument.name}>{instrument.name}</span>{/if}
      </div>

      <div class="ind-toggles">
        {#each indCfg as c (c.id)}
          <button class="ind-chip" class:active={c.enabled} on:click={() => onToggleIndicator(c)} title="Tampilkan/sembunyikan {c.label}">
            <span class="ind-swatch" style="background:{c.color}"></span>
            {c.label}
          </button>
        {/each}
        <button class="ghost small" on:click={resetZoom} title="Reset zoom">Fit</button>
      </div>
    </div>

    {#if loadingBars}
      <div class="chart-host" style="display:grid; place-items:center; color:var(--muted); min-height:520px;">
        <span><span class="spinner" style="border-color:rgba(148,163,184,.35); border-top-color:#38bdf8;"></span> Memuat bar…</span>
      </div>
    {:else}
      <CandleChart
        bind:this={chartRef}
        {bars}
        overlays={overlayLines}
        {formulaLines}
        trades={chartTrades}
        {selectedTradeId}
        chartHeight={520}
        emptyMessage="Pilih simbol di Watchlist, atau ambil/impor data IDX dulu."
      />
    {/if}

    <div class="chart-footnote">
      {#if chartTrades.length}
        <span class="legend-chip"><span class="ind-swatch" style="background:#fbbf24"></span> Trade terpilih</span>
        {#if formulaLines.length}
          <span>Garis overlay: {formulaLines.map((o) => o.name).join(', ')}</span>
        {/if}
        <span>Klik baris trade di modul Hasil untuk fokus ke chart.</span>
      {:else}
        <span>Seret/zoom chart dengan mouse. Crosshair menampilkan OHLCV.</span>
      {/if}
      <span style="margin-left:auto;">Sumber: {barsSource || '—'} · {bars.length.toLocaleString('id-ID')} bar harian</span>
    </div>
  </div>
</div>

<style>
  .module-page { display:flex; flex-direction:column; gap:14px; min-height:0; }
  .page-head { display:flex; justify-content:space-between; align-items:flex-start; gap:16px; flex-wrap:wrap; }
  .page-title { margin:0; font-size:20px; font-weight:700; color:var(--text); }
  .page-sub { margin-top:4px; color:var(--muted); font-size:12px; }
  .page-head-actions { display:flex; gap:8px; align-items:center; }
</style>
