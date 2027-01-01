<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import * as api from './lib/api';
  import type {
    BacktestResult,
    Bar,
    FormulaTemplate,
    IndicatorConfig,
    IndicatorLine,
    Instrument,
    PortfolioConfig,
    PortfolioResult,
    RunSummary,
    StrategyDescriptor,
    SymbolInfo,
    Trade,
  } from './lib/types';
  import {
    fmtCompactIdr,
    formatDateShort,
    fmtIdr,
    fmtNum,
    fmtPct,
    fmtPctPlain,
    formatDate,
    toneClass,
  } from './lib/format';
  import CandleChart from './components/CandleChart.svelte';
  import EquityChart from './components/EquityChart.svelte';
  import DrawdownChart from './components/DrawdownChart.svelte';
  import ResultsPanel from './components/ResultsPanel.svelte';

  // Watchlist & chart
  let symbols: SymbolInfo[] = [];
  let activeSymbol = '';
  let bars: Bar[] = [];
  let instrument: Instrument | null = null;
  let barsSource = '';
  let barsAdjusted = true;
  let loadingBars = false;

  // Indicator overlays
  let indCfg: IndicatorConfig[] = [
    { id: 'sma20', kind: 'sma', label: 'SMA 20', period: 20, enabled: true, color: '#fbbf24' },
    { id: 'sma50', kind: 'sma', label: 'SMA 50', period: 50, enabled: true, color: '#38bdf8' },
    { id: 'ema20', kind: 'ema', label: 'EMA 20', period: 20, enabled: false, color: '#f472b6' },
    { id: 'bb20', kind: 'bollinger', label: 'Bollinger 20', period: 20, enabled: false, color: '#a78bfa' },
  ];
  let indicatorLines: IndicatorLine[] = [];
  let loadingIndicators = false;
  let chartRef: any;

  // Strategy & config
  let strategies: StrategyDescriptor[] = [];
  let formulaTemplates: FormulaTemplate[] = [];
  let strategyMode = 'sma_cross';
  let strategyParams: Record<string, number> = {};
  let formulaCode = '';
  let formulaParamsOverride: Record<string, number> = {};
  let formulaError = '';
  let formulaCheckSeq = 0;
  let config = {
    initial_cash: 100000000,
    commission_type: 'percent',
    buy_pct: 0.15,
    sell_pct: 0.25,
    min_fee: 0,
    fee_fixed: 0,
    slippage_type: 'none',
    slippage_pct: 0.1,
    sizing_type: 'percent_equity',
    sizing_value: 100,
    execution: 'next_open',
    close_at_end: true,
    benchmark: 'IHSG',
    start_date: '',
    end_date: '',
  };

  // Mode backtest: single simbol (default) atau portofolio multi-simbol (T1.5)
  let runMode: 'single' | 'portfolio' = 'single';
  let universe: string[] = [];
  let universeInput = '';
  let pfMaxPositions: number = 5;
  let pfMaxLong: number | null | undefined = null;
  let pfMaxShort: number | null | undefined = null;
  let pfMaxRanked: number | null | undefined = null;
  let pfSeparateRank = false;
  let pfBacktestMode: PortfolioConfig['backtest_mode'] = 'regular';
  let pfRotational = false;
  let pfWorstRankHeld: number | null | undefined = null;
  let pfAllowPositionShrinking = false;

  // Result & history
  let result: BacktestResult | PortfolioResult | null = null;
  let selectedTradeId: number | null = null;
  let running = false;
  let runs: RunSummary[] = [];
  let basePayload: any = null;

  // Data forms
  let fetchSymbolInput = 'BBCA';
  let fetchAdjusted = true;
  let fetching = false;
  let showImport = false;
  let importSymbol = '';
  let importCsvText = '';
  let importAdjusted = true;
  let importing = false;

  // Toast
  let toasts: { id: number; msg: string; kind: string }[] = [];
  let toastSeq = 0;
  function toast(msg: string, kind: 'info' | 'success' | 'error' = 'info') {
    const id = ++toastSeq;
    toasts = [...toasts, { id, msg, kind }];
    setTimeout(() => {
      toasts = toasts.filter((t) => t.id !== id);
    }, 4200);
  }
  function errText(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  $: activeStrategyDesc = strategies.find((s) => s.name === strategyMode);
  $: overlayLines = indicatorLines.map((l) => l); // reaktif sederhana
  $: isPortfolioResult = !!(result?.manifest.config?.portfolio);
  $: formulaLines = result && bars.length && !isPortfolioResult ? buildFormulaLines(result, bars) : [];
  $: activeInfo = symbols.find((s) => s.symbol === activeSymbol);
  $: canRun = runMode === 'portfolio' ? universe.length >= 2 : !!activeSymbol && !loadingBars;
  $: chartTrades = result
    ? result.trades.filter((t) => !t.symbol || t.symbol === activeSymbol)
    : [];
  // Dependensi eksplisit agar reactive statement ikut diperbarui saat state berubah.
  $: basePayload = buildBasePayload(activeSymbol, strategyMode, strategyParams, formulaCode, config, formulaParamsOverride);

  function buildStrategyPayload(): any {
    return strategyMode === '__formula__'
      ? { kind: 'formula', code: formulaCode, params: { ...formulaParamsOverride } }
      : { kind: 'builtin', name: strategyMode, params: { ...strategyParams } };
  }

  function buildConfigPayload(): any {
    const commission: any =
      config.commission_type === 'none'
        ? { type: 'none' }
        : config.commission_type === 'fixed'
          ? { type: 'fixed', per_trade: Number(config.fee_fixed) || 0 }
          : {
              type: 'percent',
              buy_pct: Number(config.buy_pct) || 0,
              sell_pct: Number(config.sell_pct) || 0,
              min_fee: Number(config.min_fee) || 0,
            };
    const slippage: any =
      config.slippage_type === 'none'
        ? { type: 'none' }
        : { type: 'percent', pct: Number(config.slippage_pct) || 0 };
    const sizing: any =
      config.sizing_type === 'percent_equity'
        ? { type: 'percent_equity', pct: Number(config.sizing_value) || 0 }
        : config.sizing_type === 'fixed_capital'
          ? { type: 'fixed_capital', amount: Number(config.sizing_value) || 0 }
          : { type: 'fixed_shares', shares: Number(config.sizing_value) || 0 };
    return {
      initial_cash: Number(config.initial_cash) || 0,
      commission,
      slippage,
      sizing,
      execution: config.execution,
      close_at_end: config.close_at_end,
      benchmark: config.benchmark.trim() ? config.benchmark.trim().toUpperCase() : null,
      risk_free_rate: 0,
      start: null,
      end: null,
    };
  }

  function optionalCount(v: number | null | undefined): number | null {
    if (v === null || v === undefined) return null;
    const n = Number(v);
    return Number.isFinite(n) && n > 0 ? Math.floor(n) : null;
  }

  function buildPortfolioConfig(): PortfolioConfig {
    return {
      max_open_positions: Math.max(1, Math.floor(Number(pfMaxPositions) || 1)),
      max_open_long: optionalCount(pfMaxLong),
      max_open_short: optionalCount(pfMaxShort),
      worst_rank_held: optionalCount(pfWorstRankHeld),
      max_ranked: optionalCount(pfMaxRanked),
      separate_long_short_rank: pfSeparateRank,
      rotational: pfRotational || pfBacktestMode === 'rotational',
      backtest_mode: pfBacktestMode,
      allow_position_shrinking: pfAllowPositionShrinking,
    };
  }

  function toggleUniverse(sym: string) {
    if (universe.includes(sym)) {
      universe = universe.filter((s) => s !== sym);
    } else {
      universe = [...universe, sym];
    }
  }

  function addUniverseInput() {
    const parts = universeInput
      .split(/[\s,;]+/)
      .map((s) => s.trim().toUpperCase().replace(/\.JK$/, ''))
      .filter(Boolean);
    for (const p of parts) {
      if (!universe.includes(p)) universe = [...universe, p];
    }
    universeInput = '';
  }

  function removeUniverse(sym: string) {
    universe = universe.filter((s) => s !== sym);
  }

  function ensureActiveInUniverse() {
    if (activeSymbol && !universe.includes(activeSymbol)) {
      universe = [...universe, activeSymbol];
    }
  }

  function buildBasePayload(
    _symbol?: string,
    _strategyMode?: string,
    _strategyParams?: Record<string, number>,
    _formulaCode?: string,
    _config?: any,
    _formulaParamsOverride?: Record<string, number>,
  ): any {
    if (!activeSymbol) return null;
    return {
      symbol: activeSymbol,
      strategy: buildStrategyPayload(),
      config: buildConfigPayload(),
      start_date: config.start_date || null,
      end_date: config.end_date || null,
    };
  }

  function buildFormulaLines(res: BacktestResult, allBars: Bar[]) {
    const out: { name: string; points: { time: number; value: number }[] }[] = [];
    if (!res.overlays?.length) return out;
    let startIdx = allBars.findIndex((b) => b.ts >= res.manifest.start_ts);
    if (startIdx < 0) startIdx = 0;
    const priceCloses: number[] = [];
    for (let i = startIdx; i < allBars.length && priceCloses.length < res.manifest.bars_count; i++) {
      if (allBars[i].ts <= res.manifest.end_ts) priceCloses.push(allBars[i].close);
    }
    priceCloses.sort((a, b) => a - b);
    const priceMed = priceCloses[Math.floor(priceCloses.length / 2)] ?? 0;
    for (const ov of res.overlays) {
      // Hanya gambar variabel pada skala harga (bukan osilator seperti RSI 0..100).
      const finiteVals = ov.values.filter((v): v is number => v !== null && Number.isFinite(v));
      if (!finiteVals.length) continue;
      const sorted = [...finiteVals].sort((a, b) => a - b);
      const med = sorted[Math.floor(sorted.length / 2)];
      const priceLike = priceMed <= 100 ? Math.abs(med) <= 1000 : med >= priceMed * 0.1 && med <= priceMed * 10;
      if (!priceLike) continue;
      const points: { time: number; value: number }[] = [];
      for (let i = 0; i < ov.values.length; i++) {
        const v = ov.values[i];
        const bi = startIdx + i;
        if (v === null || !Number.isFinite(v) || bi >= allBars.length) continue;
        points.push({ time: Math.floor(allBars[bi].ts / 1000), value: v });
      }
      if (points.length) out.push({ name: ov.name, points });
    }
    return out;
  }

  async function loadSymbols() {
    symbols = await api.getSymbols();
  }
  async function loadRuns() {
    try {
      runs = (await api.getRuns()).runs;
    } catch {
      runs = [];
    }
  }

  async function loadIndicators() {
    if (!activeSymbol || !bars.length) {
      indicatorLines = [];
      return;
    }
    const enabled = indCfg.filter((c) => c.enabled);
    if (!enabled.length) {
      indicatorLines = [];
      return;
    }
    loadingIndicators = true;
    const symbol = activeSymbol;
    try {
      const specs = enabled.map((c) => ({ name: c.kind, period: c.period }));
      const resp = await api.getIndicators(symbol, specs);
      if (symbol !== activeSymbol) return;
      const colored: IndicatorLine[] = [];
      let idx = 0;
      for (const c of enabled) {
        const count = c.kind === 'bollinger' ? 3 : 1;
        for (let k = 0; k < count && idx < resp.lines.length; k++, idx++) {
          colored.push({ ...resp.lines[idx], color: c.color });
        }
      }
      indicatorLines = colored;
    } catch (e) {
      toast('Gagal memuat indikator: ' + errText(e), 'error');
    } finally {
      loadingIndicators = false;
    }
  }

  async function selectSymbol(sym: string, keepResult = false) {
    if (!sym) return;
    activeSymbol = sym;
    loadingBars = true;
    bars = [];
    indicatorLines = [];
    instrument = null;
    if (!keepResult) {
      result = null;
      selectedTradeId = null;
    }
    try {
      const data = await api.getBars(sym);
      if (activeSymbol !== sym) return;
      instrument = data.instrument;
      bars = data.bars;
      barsSource = data.source;
      barsAdjusted = data.adjusted;
      await loadIndicators();
    } catch (e) {
      toast('Gagal memuat bar: ' + errText(e), 'error');
    } finally {
      loadingBars = false;
    }
  }

  function toggleIndicator(cfg: IndicatorConfig) {
    indCfg = indCfg.map((c) => (c.id === cfg.id ? { ...c, enabled: !c.enabled } : c));
    loadIndicators();
  }

  function chooseStrategy(name: string) {
    strategyMode = name;
    formulaParamsOverride = {};
    if (name !== '__formula__') {
      const d = strategies.find((s) => s.name === name);
      const p: Record<string, number> = {};
      d?.params.forEach((ps) => (p[ps.name] = ps.default));
      strategyParams = p;
    }
  }

  function applyTemplate(t: FormulaTemplate) {
    formulaCode = t.code;
    formulaParamsOverride = {};
    strategyMode = '__formula__';
    onFormulaInput();
  }

  // Validasi langsung (debounce ringan via sequence) agar error sintaks
  // tampil dengan nomor baris/kolom di bawah editor.
  function onFormulaInput() {
    formulaParamsOverride = {};
    const code = formulaCode;
    const seq = ++formulaCheckSeq;
    if (strategyMode !== '__formula__' || !code.trim()) {
      formulaError = '';
      return;
    }
    api
      .getFormulaParams(code)
      .then(() => {
        if (seq === formulaCheckSeq) formulaError = '';
      })
      .catch((e) => {
        if (seq === formulaCheckSeq) formulaError = errText(e);
      });
  }

  async function selectTrade(tr: Trade) {
    selectedTradeId = tr.id;
    if (tr.symbol && tr.symbol !== activeSymbol) {
      await selectSymbol(tr.symbol, true);
    }
    await new Promise((r) => setTimeout(r, 0));
    chartRef?.focusTrade?.(tr);
  }

  async function loadRun(r: RunSummary) {
    try {
      const res = await api.getRun(r.id);
      const isPf = !!res.manifest.config?.portfolio;
      const syms = res.manifest.symbol.split(',').map((s) => s.trim()).filter(Boolean);
      result = res;
      selectedTradeId = null;
      if (isPf) {
        runMode = 'portfolio';
        universe = syms;
      }
      const chartSym = isPf ? (syms.includes(activeSymbol) ? activeSymbol : syms[0]) : res.manifest.symbol;
      if (chartSym && chartSym !== activeSymbol) {
        await selectSymbol(chartSym, true);
      }
      toast(`Run ${res.manifest.id.slice(0, 10)} dimuat`, 'info');
    } catch (e) {
      toast('Gagal memuat run: ' + errText(e), 'error');
    }
  }

  async function runBacktest() {
    if (running) return;
    if (runMode === 'portfolio') {
      await runPortfolioBacktest();
      return;
    }
    if (!activeSymbol) {
      toast('Pilih simbol terlebih dahulu', 'error');
      return;
    }
    running = true;
    try {
      const payload = buildBasePayload();
      if (!payload) throw new Error('tidak ada simbol aktif');
      const res = await api.runBacktest(payload);
      result = res;
      selectedTradeId = null;
      toast(`Backtest selesai: ${res.metrics.trades} trade, return ${fmtPct(res.metrics.total_return)}`, 'success');
      await loadRuns();
    } catch (e) {
      toast('Backtest gagal: ' + errText(e), 'error');
    } finally {
      running = false;
    }
  }

  async function runPortfolioBacktest() {
    if (running) return;
    if (universe.length < 2) {
      toast('Backtest portofolio butuh minimal 2 simbol di universe', 'error');
      return;
    }
    running = true;
    try {
      const res = await api.runBacktestPortfolio({
        symbols: universe,
        strategy: buildStrategyPayload(),
        config: buildConfigPayload(),
        portfolio: buildPortfolioConfig(),
        start_date: config.start_date || null,
        end_date: config.end_date || null,
      });
      result = res;
      selectedTradeId = null;
      const skipped = res.skipped_symbols?.length ? ` · dilewati: ${res.skipped_symbols.join(', ')}` : '';
      toast(
        `Portofolio selesai: ${res.metrics.trades} trade, return ${fmtPct(res.metrics.total_return)}${skipped}`,
        'success',
      );
      await loadRuns();
    } catch (e) {
      toast('Backtest portofolio gagal: ' + errText(e), 'error');
    } finally {
      running = false;
    }
  }

  async function applyOptimizedParams(params: Record<string, number>) {
    if (strategyMode === '__formula__') {
      formulaParamsOverride = { ...params };
    } else {
      strategyParams = { ...strategyParams, ...params };
    }
    toast(
      `Parameter diterapkan: ${Object.entries(params)
        .map(([k, v]) => `${k}=${v}`)
        .join(', ')}`,
      'info',
    );
    await runBacktest();
  }

  async function doFetchSymbol() {
    const sym = fetchSymbolInput.trim();
    if (!sym || fetching) return;
    fetching = true;
    try {
      const r = await api.fetchSymbol(sym, fetchAdjusted);
      await loadSymbols();
      await selectSymbol(r.symbol);
      toast(`Data ${r.symbol} dari Yahoo: ${r.meta.bars} bar (${formatDate(r.meta.start_ts)} s.d. ${formatDate(r.meta.end_ts)})`, 'success');
    } catch (e) {
      toast('Ambil data gagal: ' + errText(e), 'error');
    } finally {
      fetching = false;
    }
  }

  function openImport() {
    importSymbol = '';
    importCsvText = '';
    importAdjusted = true;
    showImport = true;
  }

  async function onImportFile(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    importCsvText = await file.text();
    if (!importSymbol) importSymbol = file.name.replace(/\.(csv|txt)$/i, '').toUpperCase();
  }

  async function doImportCsv() {
    if (importing) return;
    if (!importSymbol.trim() || !importCsvText.trim()) {
      toast('Isi simbol dan teks CSV', 'error');
      return;
    }
    importing = true;
    try {
      const r = await api.importCsv(importSymbol.trim(), importCsvText, importAdjusted);
      showImport = false;
      await loadSymbols();
      await selectSymbol(r.symbol);
      toast(`Impor ${r.symbol}: ${r.bars} bar${r.skipped ? `, ${r.skipped} baris dilewati` : ''}`, 'success');
    } catch (e) {
      toast('Impor gagal: ' + errText(e), 'error');
    } finally {
      importing = false;
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
      e.preventDefault();
      runBacktest();
    }
    if (e.key === 'Escape' && showImport) showImport = false;
  }

  onMount(async () => {
    window.addEventListener('keydown', onKeydown);
    try {
      const [sp, sy, rn] = await Promise.all([api.getStrategies(), api.getSymbols(), api.getRuns()]);
      strategies = sp.strategies;
      formulaTemplates = sp.formula_templates;
      formulaCode = formulaTemplates[0]?.code ?? '';
      symbols = sy;
      runs = rn.runs;
      chooseStrategy('sma_cross');
      if (symbols.length) {
        const pref = symbols.find((s) => s.symbol === 'BBCA') ?? symbols[0];
        await selectSymbol(pref.symbol);
      }
    } catch (e) {
      toast('Gagal memuat data awal: ' + errText(e), 'error');
    }
  });

  onDestroy(() => {
    window.removeEventListener('keydown', onKeydown);
  });
</script>

<!-- TOP BAR -->
<header class="topbar">
  <div class="brand">
    <div class="brand-mark">A</div>
    <div>
      <div class="brand-name">AmiRust</div>
      <div class="brand-sub">Backtest IDX · Harian</div>
    </div>
  </div>

  <div class="top-pill hide-sm">
    <span class="dot" class:off={!activeSymbol}></span>
    {#if activeSymbol}
      <span><strong>{activeSymbol}</strong> · {bars.length} bar · {formatDate(activeInfo?.start_ts ?? 0)} s.d. {formatDate(activeInfo?.end_ts ?? 0)}</span>
    {:else}
      <span>Belum ada simbol</span>
    {/if}
  </div>

  <div class="topbar-spacer"></div>

  {#if result}
    <div class="top-pill hide-sm">
      Equitas <strong class="mono">{fmtCompactIdr(result.metrics.final_equity)}</strong>
      <span class="mono {toneClass(result.metrics.total_return)}">{fmtPct(result.metrics.total_return)}</span>
    </div>
  {/if}

  <button class="primary" style="padding:8px 16px; display:flex; gap:8px; align-items:center;" on:click={runBacktest} disabled={running || !canRun} title="Ctrl+Enter">
    {#if running}<span class="spinner"></span>{/if}
    {running ? 'Menghitung…' : runMode === 'portfolio' ? '▶ Jalankan Portofolio' : '▶ Jalankan Backtest'}
  </button>
</header>

<div class="app-grid">
  <!-- SIDEBAR -->
  <aside class="sidebar">
    <div class="card">
      <div class="card-head">
        <span class="card-title">Watchlist IDX</span>
        <span class="badge blue">{symbols.length} simbol</span>
      </div>
      <div class="watchlist">
        {#if symbols.length === 0}
          <div class="empty-state" style="padding:14px 10px">Belum ada data. Ambil dari Yahoo atau impor CSV.</div>
        {/if}
        {#each symbols as s (s.symbol)}
          <div class="sym-row" class:active={s.symbol === activeSymbol} on:click={() => selectSymbol(s.symbol)} role="button" tabindex="0" on:keydown={(e) => e.key === 'Enter' && selectSymbol(s.symbol)}>
            {#if runMode === 'portfolio'}
              <input
                type="checkbox"
                checked={universe.includes(s.symbol)}
                on:click|stopPropagation={() => toggleUniverse(s.symbol)}
                title="Masukkan/keluarkan dari universe portofolio"
                style="margin:0 2px 0 0; flex:0 0 auto;"
              />
            {/if}
            <span class="sym-code">{s.symbol}</span>
            <span class="sym-meta">
              {s.bars.toLocaleString('id-ID')} bar<br />
              {formatDate(s.end_ts).slice(0, 4)} · {s.adjusted ? 'adj' : 'raw'}
            </span>
          </div>
        {/each}
      </div>
      <div class="side-form">
        <div class="card-title" style="padding-top:10px;">Ambil dari Yahoo (.JK)</div>
        <div class="row">
          <input placeholder="mis. BBCA" bind:value={fetchSymbolInput} on:keydown={(e) => e.key === 'Enter' && doFetchSymbol()} />
          <button class="primary" style="padding:7px 10px; white-space:nowrap;" on:click={doFetchSymbol} disabled={fetching}>
            {#if fetching}<span class="spinner"></span>{:else}Ambil{/if}
          </button>
        </div>
        <div style="display:flex; justify-content:space-between; align-items:center;">
          <label class="check"><input type="checkbox" bind:checked={fetchAdjusted} /> Adjusted (total return)</label>
          <button class="ghost small" on:click={openImport}>Impor CSV…</button>
        </div>
        <div class="formula-hint">Benchmark: <code>IHSG</code> (^JKSE). Simbol lain otomatis diberi sufiks <code>.JK</code>.</div>
      </div>
    </div>

    <div class="card">
      <div class="card-head">
        <span class="card-title">Strategi</span>
      </div>
      <div class="strategy-list">
        {#each strategies as s}
          <div class="strat-item" class:active={strategyMode === s.name} on:click={() => chooseStrategy(s.name)} role="button" tabindex="0" on:keydown={(e) => e.key === 'Enter' && chooseStrategy(s.name)}>
            {s.label}
          </div>
        {/each}
        <div class="strat-item" class:active={strategyMode === '__formula__'} on:click={() => chooseStrategy('__formula__')} role="button" tabindex="0" on:keydown={(e) => e.key === 'Enter' && chooseStrategy('__formula__')}>
          Formula (AFL-like)
        </div>
      </div>
    </div>

    <div class="card">
      <div class="card-head">
        <span class="card-title">Riwayat Run</span>
        <span class="badge">{runs.length}</span>
      </div>
      <div class="runs-list">
        {#if runs.length === 0}
          <div class="formula-hint" style="padding:4px 8px 8px;">Belum ada run. Jalankan backtest untuk menyimpannya.</div>
        {/if}
        {#each runs as r (r.id)}
          <div class="run-item" on:click={() => loadRun(r)} role="button" tabindex="0" on:keydown={(e) => e.key === 'Enter' && loadRun(r)} title="Muat ulang hasil run ini">
            <div class="run-top">
              <span>{r.symbol} <span class="muted" style="font-weight:400">· {r.strategy}</span></span>
              <span class="mono {toneClass(r.total_return)}">{fmtPct(r.total_return, 1)}</span>
            </div>
            <div class="run-sub">
              <span>{formatDateShort(r.created_at)}</span>
              <span>{r.trades} trade</span>
            </div>
          </div>
        {/each}
      </div>
    </div>
  </aside>

  <!-- CENTER: CHART -->
  <section class="center-col">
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
            <span class="ind-chip" class:active={c.enabled} on:click={() => toggleIndicator(c)} role="button" tabindex="0" on:keydown={(e) => e.key === 'Enter' && toggleIndicator(c)} title="Tampilkan/sembunyikan {c.label}">
              <span class="ind-swatch" style="background:{c.color}"></span>
              {c.label}
            </span>
          {/each}
          <button class="ghost small" on:click={() => chartRef?.resetZoom?.()} title="Reset zoom">Fit</button>
        </div>
      </div>

      {#if loadingBars}
        <div class="chart-host" style="display:grid; place-items:center; color:var(--muted);">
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
          chartHeight={390}
          emptyMessage="Pilih simbol di kiri, atau ambil data IDX dari Yahoo (mis. BBCA) / impor CSV."
        />
      {/if}

      <div class="chart-footnote">
        {#if result}
          <span class="legend-chip"><span class="ind-swatch" style="background:#fbbf24"></span> Trade terpilih</span>
          {#if formulaLines.length}
            <span>Garis overlay: {formulaLines.map((o) => o.name).join(', ')}</span>
          {/if}
          <span>Klik baris trade di tab Trade untuk fokus ke chart.</span>
        {:else}
          <span>Seret/zoom chart dengan mouse. Crosshair menampilkan OHLCV.</span>
        {/if}
        <span style="margin-left:auto;">Sumber: {barsSource || '—'} · {bars.length.toLocaleString('id-ID')} bar harian</span>
      </div>
    </div>

    <!-- EQUITY & DRAWDOWN STRIP -->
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
  </section>

  <!-- RIGHT: SETTINGS -->
  <aside class="right-col">
    <div class="card">
      <div class="card-head">
        <span class="card-title">Pengaturan Backtest</span>
        {#if result}
          <span class="badge">{result.metrics.trades} trade</span>
        {/if}
      </div>
      <div class="settings-body">
        <div class="section-label" style="margin-top:0;">Mode Backtest</div>
        <div style="display:flex; gap:6px; margin-bottom:10px;">
          <button
            type="button"
            class={runMode === 'single' ? 'primary' : 'ghost'}
            style="flex:1; padding:7px 8px;"
            on:click={() => (runMode = 'single')}
          >
            Single Simbol
          </button>
          <button
            type="button"
            class={runMode === 'portfolio' ? 'primary' : 'ghost'}
            style="flex:1; padding:7px 8px;"
            on:click={() => {
              runMode = 'portfolio';
              ensureActiveInUniverse();
            }}
          >
            Portofolio
          </button>
        </div>
        {#if runMode === 'portfolio'}
          <div class="formula-hint" style="margin-bottom:10px;">
            Centang simbol di watchlist (atau tambahkan kode di bawah). Butuh minimal 2 simbol.
            Entry/exit memakai aturan engine yang sama; ukuran posisi dari ekuitas portofolio.
          </div>
          <div style="display:flex; flex-wrap:wrap; gap:5px; margin-bottom:8px;">
            {#if universe.length === 0}
              <span class="muted" style="font-size:11px;">Universe kosong.</span>
            {/if}
            {#each universe as sym (sym)}
              <span class="badge blue" style="display:inline-flex; gap:5px; align-items:center;">
                {sym}
                <button
                  type="button"
                  on:click={() => removeUniverse(sym)}
                  title="Hapus dari universe"
                  style="all:unset; cursor:pointer; font-weight:700; line-height:1;"
                >×</button>
              </span>
            {/each}
          </div>
          <div class="row" style="margin-bottom:10px;">
            <input
              placeholder="Tambah simbol: BBCA, BBRI"
              bind:value={universeInput}
              on:keydown={(e) => {
                if (e.key === 'Enter' || e.key === ',') {
                  e.preventDefault();
                  addUniverseInput();
                }
              }}
            />
            <button class="ghost small" type="button" on:click={addUniverseInput} style="white-space:nowrap;">Tambah</button>
          </div>
          <div class="field-grid">
            <label class="field">
              Maks. posisi terbuka
              <input type="number" min="1" max="50" step="1" bind:value={pfMaxPositions} />
            </label>
            <label class="field">
              Mode backtest
              <select bind:value={pfBacktestMode}>
                <option value="regular">Regular</option>
                <option value="rawmulti">RawMulti (pyramiding)</option>
                <option value="rotational">Rotational</option>
                <option value="raw">Raw (→ RawMulti)</option>
                <option value="raw2">Raw2 (→ RawMulti)</option>
                <option value="raw2multi">Raw2Multi (→ RawMulti)</option>
              </select>
            </label>
            <label class="field">
              Maks. posisi long
              <input type="number" min="1" step="1" placeholder="tanpa batas" bind:value={pfMaxLong} />
            </label>
            <label class="field">
              Maks. posisi short
              <input type="number" min="1" step="1" placeholder="tanpa batas" bind:value={pfMaxShort} />
            </label>
            <label class="field">
              Maks. kandidat (ranked)
              <input type="number" min="1" step="1" placeholder="tanpa batas" bind:value={pfMaxRanked} />
            </label>
            <label class="field">
              Worst rank held
              <input type="number" min="1" step="1" placeholder="tanpa batas" bind:value={pfWorstRankHeld} />
            </label>
            <label class="check" style="grid-column: 1 / 3;">
              <input type="checkbox" bind:checked={pfSeparateRank} /> Ranking long &amp; short terpisah
            </label>
            <label class="check" style="grid-column: 1 / 3;">
              <input type="checkbox" bind:checked={pfRotational} /> Rotasional (ganti posisi terburuk)
            </label>
            <label class="check" style="grid-column: 1 / 3;">
              <input type="checkbox" bind:checked={pfAllowPositionShrinking} /> AllowPositionShrinking (potong qty bila kas tidak cukup)
            </label>
          </div>
          <div class="formula-hint" style="margin-bottom:10px;">
            Mode: <b>Regular</b> (satu posisi/simbol), <b>RawMulti</b> (pyramiding/leg), <b>Rotational</b> (ganti posisi terburuk).
            <code>worst_rank_held</code> membatasi rank kandidat yang boleh masuk/mengganti.
            <code>AllowPositionShrinking</code>: default off (entry ditolak bila kas tidak cukup), on = qty dipotong.
            Formula: <code>PositionScore</code> (skor ranking), <code>PositionSize</code> (ukuran posisi/leg),
            <code>ScaleIn</code>/<code>ScaleOut</code> (tambah leg / tutup seluruh posisi simbol).
          </div>
        {/if}

        <label class="field">
          Strategi
          <select value={strategyMode} on:change={(e) => chooseStrategy((e.currentTarget as HTMLSelectElement).value)}>
            {#each strategies as s}
              <option value={s.name}>{s.label}</option>
            {/each}
            <option value="__formula__">Formula (AFL-like)</option>
          </select>
        </label>

        {#if strategyMode === '__formula__'}
          <div class="template-chips">
            {#each formulaTemplates as t}
              <button class="chip" on:click={() => applyTemplate(t)} type="button">{t.name}</button>
            {/each}
          </div>
          <textarea class="formula-area" spellcheck="false" bind:value={formulaCode} on:input={onFormulaInput} placeholder="fast = Optimize(&quot;fast&quot;, 10, 5, 25, 5);&#10;slow = Optimize(&quot;slow&quot;, 30, 20, 80, 10);&#10;Buy = Cross(MA(C, fast), MA(C, slow));&#10;Sell = Cross(MA(C, slow), MA(C, fast));&#10;PositionSize = -100;"></textarea>
          {#if formulaError}
            <div class="formula-error">{formulaError}</div>
          {/if}
          <div class="formula-hint">
            <b>AFL-like:</b> seri <code>C O H L V</code>, <code>BarCount</code>, <code>BarIndex()</code>. Bahasa: <code>arr[i]</code>, <code>if/else</code>, <code>for</code>, <code>while</code>, <code>break</code>, <code>continue</code>, <code>function Nama(a) &#123; return ...; &#125;</code>, <code>+= -= *= /=</code>, <code>++ --</code>, <code>?:</code>, <code>^</code>, <code>AND OR NOT</code>, <code>/* */</code>.
            Indikator: <code>MA EMA WMA DEMA TEMA RSI ATR ADX ±DI MACD Stochastic CCI MFI OBV TRIX Williams%R Bollinger Donchian</code>; utilitas: <code>HHV LLV Ref Cross Sum Cum ROC MOM ValueWhen BarsSince HighestSince LowestSince ExRem Flip LastValue</code>; waktu: <code>Year Month Day DayOfWeek DateNum</code>.
            Output: <code>Buy, Sell, Short, Cover, PositionSize</code> (negatif = % ekuitas, positif = nominal IDR), <code>PositionScore</code> (skor ranking kandidat portofolio; kosong = 1), <code>ScaleIn</code>/<code>ScaleOut</code> (tambah leg / tutup posisi simbol di mode portofolio); <code>BuyPrice/SellPrice/ShortPrice/CoverPrice</code> untuk harga eksekusi.
            Backtest: <code>ApplyStop(stopTypeLoss|stopTypeProfit|stopTypeTrailing|stopTypeNBar, stopModePercent|stopModePoint|stopModeBars, amount)</code>, <code>SetTradeDelays(buy, sell, short, cover)</code>, <code>SetOption("InitialEquity"|"RoundLotSize"|"MaxOpenPositions"|"AllowPositionShrinking"|"ActivateStopsImmediately", nilai)</code>.
            Variabel lain otomatis digambar sebagai overlay. Optimasi grid: <code>fast = Optimize("fast", 10, 5, 25, 5);</code> (alias <code>Param</code>) — juga terdeteksi di dalam <code>function</code>/loop.
            {#if Object.keys(formulaParamsOverride).length}
              <br /><b>Parameter diterapkan:</b> <span class="mono">{Object.entries(formulaParamsOverride).map(([k, v]) => `${k}=${v}`).join(', ')}</span>
            {/if}
          </div>
        {:else if activeStrategyDesc}
          <div class="strategy-desc">{activeStrategyDesc.description}</div>
          {#if activeStrategyDesc.params.length}
            <div class="params">
              {#each activeStrategyDesc.params as ps}
                <div class="param-row">
                  <div class="label-line">
                    <span>{ps.label}</span>
                    <input
                      type="range"
                      min={ps.min}
                      max={ps.max}
                      step={ps.step}
                      value={strategyParams[ps.name] ?? ps.default}
                      on:input={(e) => (strategyParams[ps.name] = Number((e.currentTarget as HTMLInputElement).value))}
                    />
                  </div>
                  <input
                    type="number"
                    min={ps.min}
                    max={ps.max}
                    step={ps.step}
                    value={strategyParams[ps.name] ?? ps.default}
                    on:input={(e) => (strategyParams[ps.name] = Number((e.currentTarget as HTMLInputElement).value))}
                  />
                </div>
              {/each}
            </div>
          {/if}
        {/if}

        <div class="section-label">Modal &amp; Biaya</div>
        <div class="field-grid">
          <label class="field" style="grid-column: 1 / 3;">
            Modal awal (IDR)
            <input type="number" min="1000000" step="1000000" bind:value={config.initial_cash} />
          </label>
          <label class="field">
            Jenis komisi
            <select bind:value={config.commission_type}>
              <option value="percent">Persentase (IDX)</option>
              <option value="fixed">Nominal per trade</option>
              <option value="none">Tanpa komisi</option>
            </select>
          </label>
          {#if config.commission_type === 'percent'}
            <label class="field">
              Fee beli (%)
              <input type="number" step="0.01" min="0" bind:value={config.buy_pct} />
            </label>
            <label class="field">
              Fee jual (%)
              <input type="number" step="0.01" min="0" bind:value={config.sell_pct} />
            </label>
            <label class="field">
              Fee minimum (IDR)
              <input type="number" step="100" min="0" bind:value={config.min_fee} />
            </label>
          {:else if config.commission_type === 'fixed'}
            <label class="field">
              Komisi per trade (IDR)
              <input type="number" step="100" min="0" bind:value={config.fee_fixed} />
            </label>
          {/if}
          <label class="field">
            Slippage
            <select bind:value={config.slippage_type}>
              <option value="none">Tanpa slippage</option>
              <option value="percent">Persentase</option>
            </select>
          </label>
          {#if config.slippage_type === 'percent'}
            <label class="field">
              Slippage (%)
              <input type="number" step="0.01" min="0" bind:value={config.slippage_pct} />
            </label>
          {/if}
        </div>

        <div class="section-label">Eksekusi &amp; Posisi</div>
        <div class="field-grid">
          <label class="field">
            Ukuran posisi
            <select bind:value={config.sizing_type}>
              <option value="percent_equity">% Ekuitas</option>
              <option value="fixed_capital">Nominal IDR</option>
              <option value="fixed_shares">Jumlah lembar</option>
            </select>
          </label>
          <label class="field">
            Nilai
            <input type="number" step={config.sizing_type === 'percent_equity' ? 5 : config.sizing_type === 'fixed_capital' ? 1000000 : 100} min="0" bind:value={config.sizing_value} />
          </label>
          <label class="field" style="grid-column: 1 / 3;">
            Timing eksekusi
            <select bind:value={config.execution}>
              <option value="next_open">Open bar berikutnya (aman, anti look-ahead)</option>
              <option value="next_close">Close bar berikutnya</option>
              <option value="same_close">Close bar sinyal (bisa bias)</option>
            </select>
          </label>
          <label class="check" style="grid-column: 1 / 3;">
            <input type="checkbox" bind:checked={config.close_at_end} /> Tutup posisi di bar terakhir
          </label>
        </div>

        <div class="section-label">Periode &amp; Benchmark</div>
        <div class="field-grid">
          <label class="field">
            Mulai (opsional)
            <input type="date" bind:value={config.start_date} />
          </label>
          <label class="field">
            Akhir (opsional)
            <input type="date" bind:value={config.end_date} />
          </label>
          <label class="field" style="grid-column: 1 / 3;">
            Benchmark (simbol di watchlist)
            <input type="text" bind:value={config.benchmark} placeholder="IHSG" />
          </label>
        </div>

        <button class="primary run-btn" on:click={runBacktest} disabled={running || !canRun}>
          {#if running}<span class="spinner"></span>{/if}
          {running ? 'Menghitung backtest…' : runMode === 'portfolio' ? '▶ Jalankan Portofolio' : '▶ Jalankan Backtest'}
        </button>
        <div class="formula-hint" style="text-align:center;">Ctrl+Enter · preset biaya IDX beli 0,15% / jual 0,25% · lot 100</div>
      </div>
    </div>
  </aside>

  <!-- RESULTS -->
  <div class="results-row">
    <ResultsPanel
      {result}
      {selectedTradeId}
      onSelectTrade={selectTrade}
      {basePayload}
      strategyDesc={activeStrategyDesc}
      {strategyMode}
      onApplyParams={applyOptimizedParams}
    />
  </div>
</div>

<!-- IMPORT MODAL -->
{#if showImport}
  <div class="modal-backdrop" on:click|self={() => (showImport = false)} role="presentation">
    <div class="card modal">
      <h3>Impor CSV / ASCII → Data Harian IDX</h3>
      <div class="formula-hint">
        Kolom yang dikenali: <code>Date/Tanggal</code>, <code>Open</code>, <code>High</code>, <code>Low</code>, <code>Close</code>, <code>Volume</code> (header opsional; delimiter <code>, ; tab</code>; tanggal <code>YYYY-MM-DD</code>, <code>DD/MM/YYYY</code>; angka desimal koma didukung).
      </div>
      <div class="field-grid">
        <label class="field">
          Kode simbol
          <input type="text" bind:value={importSymbol} placeholder="mis. BBCA" />
        </label>
        <label class="field">
          File lokal (.csv / .txt)
          <input type="file" accept=".csv,.txt,text/csv,text/plain" on:change={onImportFile} style="padding:5px;" />
        </label>
      </div>
      <label class="field">
        Atau tempel isi CSV di sini
        <textarea class="formula-area" style="min-height:170px;" spellcheck="false" bind:value={importCsvText} placeholder="Date,Open,High,Low,Close,Volume&#10;2024-01-02,9900,10000,9800,9950,1200000"></textarea>
      </label>
      <div style="display:flex; justify-content:space-between; align-items:center; gap:8px;">
        <label class="check"><input type="checkbox" bind:checked={importAdjusted} /> Data sudah disesuaikan (adjusted)</label>
        <div class="modal-actions">
          <button on:click={() => (showImport = false)} disabled={importing}>Batal</button>
          <button class="primary" on:click={doImportCsv} disabled={importing}>
            {#if importing}<span class="spinner"></span>{:else}Impor{/if}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}

<!-- TOASTS -->
{#if toasts.length}
  <div class="toast-wrap">
    {#each toasts as t (t.id)}
      <div class="toast {t.kind}">{t.msg}</div>
    {/each}
  </div>
{/if}