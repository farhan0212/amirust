<script lang="ts">
  import type { EquityPoint } from '../lib/types';

  export let curve: EquityPoint[] = [];

  $: n = curve.length;
  $: minDd = n ? Math.min(...curve.map((p) => p.drawdown), 0) : 0;
  $: range = Math.abs(minDd) || 0.01;
  $: linePath = n
    ? curve
        .map((p, i) => {
          const x = (i / (n - 1 || 1)) * 1000;
          const y = 8 + (p.drawdown / minDd) * 88;
          return `${i === 0 ? 'M' : 'L'}${x.toFixed(1)},${(112 - (Math.abs(p.drawdown) / range) * 96).toFixed(1)}`;
        })
        .join(' ')
    : '';
  $: areaPath = n ? `M0,112 L${linePath.slice(1)} L1000,112 Z` : '';
  let hoverIdx: number | null = null;

  function onMove(e: MouseEvent) {
    if (!n) return;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const rel = Math.min(Math.max((e.clientX - rect.left) / rect.width, 0), 1);
    hoverIdx = Math.round(rel * (n - 1));
  }
  $: hoverPoint = hoverIdx !== null && n ? curve[Math.min(hoverIdx, n - 1)] : null;
</script>

<div class="dd-wrap">
  {#if n}
    <div class="dd-tooltip mono">
      {#if hoverPoint}
        <span class="muted">{new Date(hoverPoint.ts).toLocaleDateString('id-ID')}</span>
        <span class="neg">{(hoverPoint.drawdown * 100).toFixed(2)}%</span>
      {:else}
        <span class="muted">Max DD {(minDd * 100).toFixed(2)}%</span>
      {/if}
    </div>
    <svg class="dd-svg" viewBox="0 0 1000 116" preserveAspectRatio="none" on:mousemove={onMove} on:mouseleave={() => (hoverIdx = null)}>
      <defs>
        <linearGradient id="ddg" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="rgba(244,63,94,0.10)" />
          <stop offset="100%" stop-color="rgba(244,63,94,0.45)" />
        </linearGradient>
      </defs>
      <path d={areaPath} fill="url(#ddg)" />
      <path d={linePath} fill="none" stroke="#f43f5e" stroke-width="1.6" vector-effect="non-scaling-stroke" />
      {#if hoverPoint && hoverIdx !== null}
        <line
          x1={(hoverIdx / (n - 1 || 1)) * 1000}
          x2={(hoverIdx / (n - 1 || 1)) * 1000}
          y1="0"
          y2="116"
          stroke="rgba(148,163,184,0.4)"
          stroke-width="1"
          vector-effect="non-scaling-stroke"
        />
      {/if}
    </svg>
  {:else}
    <div class="empty-state" style="padding:40px 8px">Belum ada kurva drawdown.</div>
  {/if}
</div>

<style>
  .dd-tooltip {
    display: flex;
    gap: 8px;
    font-size: 11px;
    padding: 2px 2px 4px;
    min-height: 18px;
  }
</style>