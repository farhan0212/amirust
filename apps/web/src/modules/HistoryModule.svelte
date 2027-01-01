<script lang="ts">
  import type { RunSummary } from '../lib/types';
  import { formatDate, fmtPct, toneClass } from '../lib/format';

  export let runs: RunSummary[] = [];
  export let onLoadRun: (r: RunSummary) => void = () => {};
  export let onRefresh: () => void = () => {};
</script>

<div class="module-page">
  <div class="page-head">
    <div>
      <h2 class="page-title">Riwayat Run</h2>
      <div class="page-sub">Muat ulang hasil backtest yang tersimpan.</div>
    </div>
    <div class="page-head-actions">
      <span class="badge">{runs.length}</span>
      <button class="ghost small" on:click={onRefresh}>Refresh</button>
    </div>
  </div>

  <div class="card">
    <div class="card-head">
      <span class="card-title">Daftar Run</span>
    </div>
    <div class="runs-list runs-list-full">
      {#if runs.length === 0}
        <div class="empty-state">Belum ada run tersimpan.</div>
      {/if}
      {#each runs as r (r.id)}
        <button class="run-item run-item-full" on:click={() => onLoadRun(r)} title="Muat ulang hasil run ini">
          <div class="run-main">
            <div class="run-id">{r.symbol} · {r.strategy}</div>
            <div class="run-meta">{formatDate(r.start_ts)} – {formatDate(r.end_ts)} · {r.trades} trade</div>
          </div>
          <div class="run-side">
            <div class="run-pnl {toneClass(r.total_return)}">{fmtPct(r.total_return)}</div>
            <div class="run-meta">{r.id.slice(0, 12)}</div>
          </div>
        </button>
      {/each}
    </div>
  </div>
</div>

<style>
  .module-page { display:flex; flex-direction:column; gap:14px; min-height:0; }
  .page-head { display:flex; justify-content:space-between; align-items:flex-start; gap:16px; flex-wrap:wrap; }
  .page-title { margin:0; font-size:20px; font-weight:700; color:var(--text); }
  .page-sub { margin-top:4px; color:var(--muted); font-size:12px; }
  .page-head-actions { display:flex; gap:8px; align-items:center; }
  .runs-list-full { max-height: calc(100vh - 220px); overflow:auto; }
  .run-item-full { width:100%; text-align:left; display:flex; justify-content:space-between; gap:12px; align-items:center; }
  .run-main { min-width:0; }
  .run-side { text-align:right; flex:0 0 auto; }
</style>
