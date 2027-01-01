<script lang="ts">
  import type { SymbolInfo } from '../lib/types';
  import { formatDate } from '../lib/format';

  export let symbols: SymbolInfo[] = [];
  export let activeSymbol = '';
  export let universe: string[] = [];
  export let runMode: 'single' | 'portfolio' = 'single';

  export let onSelectSymbol: (sym: string) => void = () => {};
  export let onToggleUniverse: (sym: string) => void = () => {};
  export let onSelectAllVisible: (syms: string[]) => void = () => {};
  export let onClearVisible: (syms: string[]) => void = () => {};
  export let onFetch: (symbol: string, adjusted: boolean) => void = () => {};
  export let onOpenImport: () => void = () => {};
  export let fetching = false;
  export let onGoChart: (sym: string) => void = () => {};
  export let onGoBacktest: (sym: string) => void = () => {};

  let filter = '';
  let fetchSymbolInput = '';
  let fetchAdjusted = true;

  $: q = filter.trim().toUpperCase();
  $: filtered = q ? symbols.filter((s) => s.symbol.includes(q)) : symbols;
  $: visibleSyms = filtered.map((s) => s.symbol);
  $: selectedVisibleCount = visibleSyms.filter((s) => universe.includes(s)).length;
  $: allVisibleSelected = visibleSyms.length > 0 && selectedVisibleCount === visibleSyms.length;
  $: someVisibleSelected = selectedVisibleCount > 0 && !allVisibleSelected;

  function onMasterChange(e: Event) {
    const checked = (e.currentTarget as HTMLInputElement).checked;
    if (checked) onSelectAllVisible(visibleSyms);
    else onClearVisible(visibleSyms);
  }

  function submitFetch() {
    const sym = fetchSymbolInput.trim();
    if (!sym) return;
    onFetch(sym, fetchAdjusted);
    fetchSymbolInput = '';
  }
</script>

<div class="module-page">
  <div class="page-head">
    <div>
      <h2 class="page-title">Watchlist IDX</h2>
      <div class="page-sub">Pilih simbol untuk chart/backtest. Centang untuk memasukkan ke universe portofolio.</div>
    </div>
    <div class="page-head-actions">
      <span class="badge blue">{symbols.length} simbol</span>
      <span class="badge {universe.length ? 'green' : ''}">{universe.length} dipilih</span>
    </div>
  </div>

  <div class="module-grid-2">
    <div class="card">
      <div class="card-head">
        <span class="card-title">Daftar Simbol</span>
        <div style="display:flex; gap:8px; align-items:center;">
          <label class="check" style="font-size:12px; color:var(--text2);" title="Pilih semua simbol yang sedang tampil">
            <input type="checkbox" checked={allVisibleSelected} indeterminate={someVisibleSelected} on:change={onMasterChange} />
            Pilih semua {q ? `(${visibleSyms.length} hasil)` : `(${symbols.length})`}
          </label>
          {#if selectedVisibleCount > 0}
            <button class="ghost small" on:click={() => onClearVisible(visibleSyms)}>Kosongkan</button>
          {/if}
        </div>
      </div>

      <div style="padding:10px 12px; border-bottom:1px solid var(--border-soft); display:flex; gap:8px; align-items:center;">
        <input
          placeholder="Cari kode… (mis. BBCA, BB)"
          bind:value={filter}
          style="max-width:320px;"
        />
        <span class="muted" style="font-size:11px;">{filtered.length} tampil</span>
        <div style="margin-left:auto; display:flex; gap:8px; align-items:center;">
          <span class="muted" style="font-size:11px;">Mode:</span>
          <span class="badge {runMode === 'portfolio' ? 'blue' : ''}">{runMode === 'portfolio' ? 'Portofolio' : 'Single'}</span>
        </div>
      </div>

      <div class="watchlist watchlist-tall">
        {#if symbols.length === 0}
          <div class="empty-state" style="padding:14px 10px">Belum ada data. Ambil dari Yahoo atau impor CSV.</div>
        {:else if filtered.length === 0}
          <div class="empty-state" style="padding:14px 10px">Tidak ada simbol cocok dengan "{filter}".</div>
        {/if}
        {#each filtered as s (s.symbol)}
          <div class="sym-row" class:active={s.symbol === activeSymbol}>
            <input
              type="checkbox"
              checked={universe.includes(s.symbol)}
              on:click|stopPropagation={() => onToggleUniverse(s.symbol)}
              title="Masukkan/keluarkan dari universe portofolio"
              style="margin:0 2px 0 0; flex:0 0 auto;"
            />
            <button class="sym-main" on:click={() => onSelectSymbol(s.symbol)} title="Jadikan simbol aktif">
              <span class="sym-code">{s.symbol}</span>
              <span class="sym-meta">
                {s.bars.toLocaleString('id-ID')} bar<br />
                {formatDate(s.end_ts).slice(0, 4)} · {s.adjusted ? 'adj' : 'raw'}
              </span>
            </button>
            <div class="sym-actions">
              <button class="ghost small" on:click={() => onGoChart(s.symbol)} title="Buka chart">Chart</button>
            </div>
          </div>
        {/each}
      </div>
    </div>

    <div style="display:flex; flex-direction:column; gap:14px;">
      <div class="card">
        <div class="card-head">
          <span class="card-title">Simbol Aktif</span>
        </div>
        <div style="padding:14px;">
          {#if activeSymbol}
            <div style="font-size:22px; font-weight:700; color:var(--text);">{activeSymbol}</div>
            <div class="muted" style="margin-top:6px;">Dipakai untuk chart dan backtest single.</div>
            <div style="display:flex; gap:8px; margin-top:12px;">
              <button class="primary" on:click={() => onGoChart(activeSymbol)}>Buka Chart</button>
              <button on:click={() => onGoBacktest(activeSymbol)}>Ke Backtest</button>
            </div>
          {:else}
            <div class="muted">Belum ada simbol dipilih.</div>
          {/if}
        </div>
      </div>

      <div class="card">
        <div class="card-head">
          <span class="card-title">Universe Portofolio</span>
          <span class="badge">{universe.length}</span>
        </div>
        <div style="padding:12px 14px;">
          <div class="formula-hint" style="margin-bottom:8px;">
            Simbol yang dicentang masuk ke universe. Backtest portofolio butuh minimal 2 simbol.
          </div>
          <div style="display:flex; flex-wrap:wrap; gap:5px; min-height:28px;">
            {#if universe.length === 0}
              <span class="muted" style="font-size:11px;">Belum ada simbol dipilih.</span>
            {/if}
            {#each universe.slice(0, 60) as sym (sym)}
              <span class="badge blue">{sym}</span>
            {/each}
            {#if universe.length > 60}
              <span class="badge">+{universe.length - 60} lagi</span>
            {/if}
          </div>
          {#if universe.length > 0}
            <div style="margin-top:10px; display:flex; gap:8px;">
              <button class="ghost small" on:click={() => onClearVisible(symbols.map((s) => s.symbol))}>Kosongkan semua</button>
              <button class="small" on:click={() => onGoBacktest(activeSymbol || universe[0])}>Ke Backtest</button>
            </div>
          {/if}
        </div>
      </div>

      <div class="card">
        <div class="card-head">
          <span class="card-title">Ambil / Impor Data</span>
        </div>
        <div style="padding:12px 14px; display:flex; flex-direction:column; gap:10px;">
          <div>
            <div class="field-label" style="margin-bottom:6px;">Ambil dari Yahoo (.JK)</div>
            <div class="row">
              <input placeholder="mis. BBCA" bind:value={fetchSymbolInput} on:keydown={(e) => e.key === 'Enter' && submitFetch()} />
              <button class="primary" style="padding:7px 10px; white-space:nowrap;" on:click={submitFetch} disabled={fetching}>
                {#if fetching}<span class="spinner"></span>{:else}Ambil{/if}
              </button>
            </div>
          </div>
          <label class="check"><input type="checkbox" bind:checked={fetchAdjusted} /> Adjusted (total return)</label>
          <div>
            <button class="ghost small" on:click={onOpenImport}>Impor CSV…</button>
          </div>
          <div class="formula-hint">Benchmark: <code>IHSG</code> (^JKSE). Simbol lain otomatis diberi sufiks <code>.JK</code>.</div>
        </div>
      </div>
    </div>
  </div>
</div>

<style>
  .module-page { display:flex; flex-direction:column; gap:14px; min-height:0; }
  .page-head { display:flex; justify-content:space-between; align-items:flex-start; gap:16px; flex-wrap:wrap; }
  .page-title { margin:0; font-size:20px; font-weight:700; color:var(--text); }
  .page-sub { margin-top:4px; color:var(--muted); font-size:12px; }
  .page-head-actions { display:flex; gap:8px; align-items:center; }
  .module-grid-2 { display:grid; grid-template-columns: minmax(0, 1.5fr) minmax(320px, 0.9fr); gap:14px; align-items:start; }
  .watchlist-tall { max-height: calc(100vh - 280px); overflow:auto; }
  .sym-main { all:unset; cursor:pointer; display:flex; align-items:center; justify-content:space-between; gap:10px; flex:1; min-width:0; }
  .sym-actions { display:flex; gap:4px; margin-left:8px; }
  .field-label { font-size:11px; color:var(--muted); font-weight:600; text-transform:uppercase; letter-spacing:.04em; }
  @media (max-width: 980px) { .module-grid-2 { grid-template-columns: 1fr; } .watchlist-tall { max-height: 50vh; } }
</style>
