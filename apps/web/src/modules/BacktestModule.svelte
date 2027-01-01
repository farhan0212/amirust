<script lang="ts">
  import type { PortfolioConfig, StrategyDescriptor } from '../lib/types';

  export let runMode: 'single' | 'portfolio' = 'single';
  export let activeSymbol = '';
  export let universe: string[] = [];
  export let canRun = false;
  export let running = false;

  export let strategies: StrategyDescriptor[] = [];
  export let formulaTemplates: {name:string; code:string}[] = [];
  export let strategyMode = 'sma_cross';
  export let strategyParams: Record<string, number> = {};
  export let formulaCode = '';
  export let formulaError = '';

  export let config: any;
  export let pfMaxPositions = 4;
  export let pfMaxLong: number | null = null;
  export let pfMaxShort: number | null = null;
  export let pfWorstRankHeld: number | null = null;
  export let pfMaxRanked: number | null = null;
  export let pfSeparateRank = false;
  export let pfRotational = false;
  export let pfBacktestMode: string = 'regular';
  export let pfAllowPositionShrinking = true;
  export let universeInput = '';

  export let onRun: () => void = () => {};
  export let onChooseStrategy: (name: string) => void = () => {};
  export let onFormulaInput: () => void = () => {};
  export let onApplyTemplate: (name: string) => void = () => {};
  export let onAddUniverseInput: () => void = () => {};
  export let onRemoveUniverse: (sym: string) => void = () => {};
  export let onSetRunMode: (mode: 'single' | 'portfolio') => void = () => {};
  export let onClearUniverse: () => void = () => {};
  export let onSetParam: (name: string, value: number) => void = () => {};

  $: activeStrategyDesc = strategies.find((s) => s.name === strategyMode);

  function setParam(name: string, value: number) {
    onSetParam(name, value);
  }
</script>

<div class="module-page">
  <div class="page-head">
    <div>
      <h2 class="page-title">Backtest</h2>
      <div class="page-sub">Atur strategi, universe, modal, dan eksekusi lalu jalankan backtest.</div>
    </div>
    <div class="page-head-actions">
      <span class="badge {runMode === 'portfolio' ? 'blue' : ''}">{runMode === 'portfolio' ? `Portofolio (${universe.length})` : `Single: ${activeSymbol || '—'}`}</span>
      <button class="primary" style="padding:8px 16px; display:flex; gap:8px; align-items:center;" on:click={onRun} disabled={running || !canRun}>
        {#if running}<span class="spinner"></span>{/if}
        {running ? 'Menghitung…' : runMode === 'portfolio' ? '▶ Jalankan Portofolio' : '▶ Jalankan Backtest'}
      </button>
    </div>
  </div>

  <div class="backtest-layout">
    <div class="card">
      <div class="card-head">
        <span class="card-title">Mode & Universe</span>
      </div>
      <div style="padding:12px 14px; display:flex; flex-direction:column; gap:10px;">
        <div class="section-label" style="margin-top:0;">Mode Backtest</div>
        <div style="display:flex; gap:8px;">
          <button type="button" class={runMode === 'single' ? 'primary' : 'ghost'} style="flex:1; padding:7px 8px;" on:click={() => onSetRunMode('single')}>Single Simbol</button>
          <button type="button" class={runMode === 'portfolio' ? 'primary' : 'ghost'} style="flex:1; padding:7px 8px;" on:click={() => onSetRunMode('portfolio')}>Portofolio</button>
        </div>

        {#if runMode === 'portfolio'}
          <div class="formula-hint">
            Pilih universe dari modul <strong>Watchlist</strong> (centang / Pilih Semua). Minimal 2 simbol.
          </div>
          <div style="display:flex; flex-wrap:wrap; gap:5px; min-height:28px;">
            {#if universe.length === 0}
              <span class="muted" style="font-size:11px;">Universe kosong — buka Watchlist dan centang simbol.</span>
            {/if}
            {#each universe as sym (sym)}
              <span class="badge blue" style="display:inline-flex; gap:5px; align-items:center;">
                {sym}
                <button type="button" on:click={() => onRemoveUniverse(sym)} title="Hapus dari universe" style="all:unset; cursor:pointer; font-weight:700; line-height:1;">×</button>
              </span>
            {/each}
          </div>
          <div class="row">
            <input placeholder="Tambah simbol: BBCA, BBRI" bind:value={universeInput} on:keydown={(e) => e.key === 'Enter' && onAddUniverseInput()} />
            <button class="small" on:click={onAddUniverseInput}>Tambah</button>
            {#if universe.length > 0}
              <button class="ghost small" on:click={onClearUniverse}>Kosongkan</button>
            {/if}
          </div>

          <div class="field-grid">
            <label class="field">Mode portofolio
              <select bind:value={pfBacktestMode}>
                <option value="regular">Regular</option>
                <option value="raw_multi">RawMulti (pyramiding)</option>
                <option value="rotational">Rotational</option>
              </select>
            </label>
            <label class="field">Max posisi total
              <input type="number" min="1" step="1" bind:value={pfMaxPositions} />
            </label>
            <label class="field">Max long (opsional)
              <input type="number" min="0" step="1" bind:value={pfMaxLong} placeholder="(kosong = ikut total)" />
            </label>
            <label class="field">Max short (opsional)
              <input type="number" min="0" step="1" bind:value={pfMaxShort} placeholder="(kosong = ikut total)" />
            </label>
            <label class="field">Max ranked (opsional)
              <input type="number" min="0" step="1" bind:value={pfMaxRanked} placeholder="(kosong = semua)" />
            </label>
            <label class="field">Worst rank held (opsional)
              <input type="number" min="0" step="1" bind:value={pfWorstRankHeld} placeholder="(kosong)" />
            </label>
          </div>
          <div style="display:flex; flex-direction:column; gap:6px;">
            <label class="check"><input type="checkbox" bind:checked={pfSeparateRank} /> Pisah ranking long/short</label>
            <label class="check"><input type="checkbox" bind:checked={pfRotational} /> Rotasional (ganti posisi terburuk)</label>
            <label class="check"><input type="checkbox" bind:checked={pfAllowPositionShrinking} /> Izinkan position shrinking</label>
          </div>
        {:else}
          <div class="formula-hint">Mode single memakai simbol aktif: <strong>{activeSymbol || '—'}</strong>. Pilih simbol di Watchlist/Chart.</div>
        {/if}
      </div>
    </div>

    <div class="card">
      <div class="card-head">
        <span class="card-title">Strategi</span>
      </div>
      <div style="padding:12px 14px; display:flex; flex-direction:column; gap:10px;">
        <div class="strategy-list">
          {#each strategies as s}
            <button class="strat-item" class:active={strategyMode === s.name} on:click={() => onChooseStrategy(s.name)}>
              <div class="strat-name">{s.label}</div>
              <div class="strat-desc">{s.description}</div>
            </button>
          {/each}
          <button class="strat-item" class:active={strategyMode === '__formula__'} on:click={() => onChooseStrategy('__formula__')}>
            <div class="strat-name">Formula (AFL)</div>
            <div class="strat-desc">Tulis ekspresi AFL sederhana (Buy/Sell/Filter).</div>
          </button>
        </div>

        {#if strategyMode !== '__formula__' && activeStrategyDesc}
          <div class="field-grid">
            {#each activeStrategyDesc.params as p (p.name)}
              <label class="field">
                {p.label || p.name}
                <input type="number" min={p.min} max={p.max} step={p.step} value={strategyParams[p.name] ?? p.default}
                  on:input={(e) => setParam(p.name, Number((e.currentTarget as HTMLInputElement).value))} />
              </label>
            {/each}
          </div>
        {:else if strategyMode === '__formula__'}
          <div style="display:flex; flex-direction:column; gap:8px;">
            {#if formulaTemplates.length}
              <label class="field">Template
                <select on:change={(e) => { const n=(e.currentTarget as HTMLSelectElement).value; if(n) onApplyTemplate(n); (e.currentTarget as HTMLSelectElement).value=''; }}>
                  <option value="">Pilih template…</option>
                  {#each formulaTemplates as t}
                    <option value={t.name}>{t.name}</option>
                  {/each}
                </select>
              </label>
            {/if}
            <label class="field">Kode formula
              <textarea class="formula-area" style="min-height:180px;" spellcheck="false" bind:value={formulaCode} on:input={onFormulaInput}></textarea>
            </label>
            {#if formulaError}
              <div class="formula-hint" style="color:#f87171;">{formulaError}</div>
            {/if}
            <div class="formula-hint">Variabel: <code>Close Open High Low Volume</code>, fungsi <code>SMA/EMA/RSI/Cross/Ref/HHV/LLV</code>, assignment <code>Buy/Sell/Short/Cover</code>, skor ranking <code>PositionScore</code>.</div>
            <div class="formula-hint">
              <strong>Portofolio / scaling multi-leg:</strong> <code>PositionSize</code> negatif = % ekuitas, positif = nominal IDR.
              <code>ScaleIn</code> (boolean series) menambah leg searah — ukuran leg memakai PositionSize/sizing dan tidak memakai slot posisi baru;
              <code>ScaleOut</code> menutup seluruh leg simbol (alasan <code>scale_out</code>). Setiap leg tampil sebagai trade dengan kolom <strong>Leg</strong> dan <strong>Avg Entry</strong> di tab Trade.
              Template <em>Scaling multi-leg (portofolio)</em> tersedia di daftar Template formula.
            </div>
            <div class="formula-hint">
              <strong>Multi-simbol (G12):</strong> <code>Foreign("BBCA","C")</code>, <code>SetForeign("BBCA")</code>, <code>StaticVarSet/Get/Add/Inc/SetText</code>,
              <code>AddToComposite(C,"~COMP","C",atcFlagEnableInBacktest)</code>, Scan/Explore <code>Filter</code>/<code>AddColumn</code>/<code>AddTextColumn</code>/<code>SetSortColumns</code>,
              <code>Plot</code>/<code>PlotShapes</code>, <code>Status("action")</code>.
            </div>
            <div class="formula-hint">
              <strong>Custom backtester (G11):</strong> <code>bo = GetBacktesterObject()</code> tersedia di cabang
              <code>Status("action") == actionPortfolio</code> dan <code>actionBacktest</code>; metode
              <code>PreProcess()</code>, <code>HandleStops()</code>, <code>ProcessTradeSignals(i)</code>, <code>PostProcess()</code>,
              <code>EnterTrade/ExitTrade/ScaleTrade/CancelPendingOrders</code>, <code>GetFirstTrade/GetNextTrade</code>,
              properti <code>Cash/Equity/Stats</code>, dan <code>AddCustomMetric(nama, nilai, combineSum|Max|Min|Avg|Last)</code>.
              Template <em>Custom backtester (actionPortfolio)</em> dan <em>Custom backtester (actionBacktest)</em> tersedia.
            </div>
          </div>
        {/if}
      </div>
    </div>

    <div class="card">
      <div class="card-head"><span class="card-title">Modal & Biaya</span></div>
      <div style="padding:12px 14px; display:flex; flex-direction:column; gap:10px;">
        <div class="field-grid">
          <label class="field">Modal awal (IDR)
            <input type="number" min="0" step="1000000" bind:value={config.initial_cash} />
          </label>
          <label class="field">Model komisi
            <select bind:value={config.commission_type}>
              <option value="percent">Persen (buy/sell)</option>
              <option value="fixed">Fixed per trade</option>
              <option value="none">Tanpa komisi</option>
            </select>
          </label>
          {#if config.commission_type === 'percent'}
            <label class="field">Buy %<input type="number" min="0" step="0.01" bind:value={config.buy_pct} /></label>
            <label class="field">Sell %<input type="number" min="0" step="0.01" bind:value={config.sell_pct} /></label>
            <label class="field">Min fee<input type="number" min="0" step="100" bind:value={config.min_fee} /></label>
          {:else if config.commission_type === 'fixed'}
            <label class="field">Fee per trade<input type="number" min="0" step="100" bind:value={config.fee_fixed} /></label>
          {/if}
        </div>
      </div>
    </div>

    <div class="card">
      <div class="card-head"><span class="card-title">Eksekusi & Posisi</span></div>
      <div style="padding:12px 14px; display:flex; flex-direction:column; gap:10px;">
        <div class="field-grid">
          <label class="field">Sizing
            <select bind:value={config.sizing_type}>
              <option value="percent_equity">Persen ekuitas</option>
              <option value="fixed_capital">Nominal tetap</option>
              <option value="fixed_shares">Lembar tetap</option>
            </select>
          </label>
          <label class="field">Nilai sizing
            <input type="number" min="0" step="1" bind:value={config.sizing_value} />
          </label>
          <label class="field">Eksekusi
            <select bind:value={config.execution}>
              <option value="next_open">Next open</option>
              <option value="next_close">Next close</option>
              <option value="same_close">Same close</option>
            </select>
          </label>
          <label class="field">Slippage
            <select bind:value={config.slippage_type}>
              <option value="none">Tanpa slippage</option>
              <option value="percent">Persen</option>
            </select>
          </label>
          {#if config.slippage_type === 'percent'}
            <label class="field">Slippage %<input type="number" min="0" step="0.01" bind:value={config.slippage_pct} /></label>
          {/if}
        </div>
        <label class="check"><input type="checkbox" bind:checked={config.close_at_end} /> Tutup posisi di akhir periode</label>
      </div>
    </div>

    <div class="card">
      <div class="card-head"><span class="card-title">Periode & Benchmark</span></div>
      <div style="padding:12px 14px; display:flex; flex-direction:column; gap:10px;">
        <div class="field-grid">
          <label class="field">Mulai (YYYY-MM-DD)<input type="date" bind:value={config.start_date} /></label>
          <label class="field">Sampai (YYYY-MM-DD)<input type="date" bind:value={config.end_date} /></label>
          <label class="field">Benchmark (simbol di watchlist)
            <input type="text" bind:value={config.benchmark} placeholder="IHSG" />
          </label>
        </div>
        <div class="formula-hint">Kosongkan tanggal untuk memakai seluruh data simbol.</div>
      </div>
    </div>
  </div>
</div>

<style>
  .module-page { display:flex; flex-direction:column; gap:14px; min-height:0; }
  .page-head { display:flex; justify-content:space-between; align-items:flex-start; gap:16px; flex-wrap:wrap; }
  .page-title { margin:0; font-size:20px; font-weight:700; color:var(--text); }
  .page-sub { margin-top:4px; color:var(--muted); font-size:12px; }
  .page-head-actions { display:flex; gap:8px; align-items:center; flex-wrap:wrap; }
  .backtest-layout { display:grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap:14px; align-items:start; }
  @media (max-width: 1100px) { .backtest-layout { grid-template-columns: 1fr; } }
</style>
