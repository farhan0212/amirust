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
    formatDate,
    fmtPct,
    fmtPctPlain,
    toneClass,
  } from './lib/format';
  import WatchlistModule from './modules/WatchlistModule.svelte';
  import ChartModule from './modules/ChartModule.svelte';
  import BacktestModule from './modules/BacktestModule.svelte';
  import ResultsModule from './modules/ResultsModule.svelte';
  import HistoryModule from './modules/HistoryModule.svelte';
  import { MODULES, moduleFromHash, navigate, type ModuleId } from './lib/router';

  // Router / nav
  let activeModule: ModuleId = moduleFromHash(location.hash);

  function onHashChange() {
    activeModule = moduleFromHash(location.hash);
  }

  function goModule(id: ModuleId) {
    navigate(id);
    activeModule = id;
  }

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
  let chartModuleRef: any;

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

  // Mode backtest: single / portfolio
  let runMode: 'single' | 'portfolio' = 'single';
  let universe: string[] = [];
  let universeInput = '';
  let pfMaxPositions = 4;
  let pfMaxLong: number | null = null;
  let pfMaxShort: number | null = null;
  let pfWorstRankHeld: number | null = null;
  let pfMaxRanked: number | null = null;
  let pfSeparateRank = false;
  let pfRotational = false;
  let pfBacktestMode: 'regular' | 'raw_multi' | 'rotational' = 'regular';
  let pfAllowPositionShrinking = false;

  // Result & history
  let result: (BacktestResult | PortfolioResult) | null = null;
  let selectedTradeId: number | null = null;
  let runs: RunSummary[] = [];
  let running = false;

  // UI
  let fetching = false;
  let showImport = false;
  let importSymbol = '';
  let importCsvText = '';
  let importAdjusted = true;
  let importing = false;

  type ToastKind = 'success' | 'error' | 'info';
  let toasts: { id: number; kind: ToastKind; msg: string }[] = [];
  let toastSeq = 0;
  function toast(msg: string, kind: ToastKind = 'info') {
    const id = ++toastSeq;
    toasts = [...toasts, { id, kind, msg }];
    setTimeout(() => {
      toasts = toasts.filter((t) => t.id !== id);
    }, 4200);
  }
  function errText(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  $: activeStrategyDesc = strategies.find((s) => s.name === strategyMode);
  $: overlayLines = indicatorLines.map((l) => l);
  $: isPortfolioResult = !!(result?.manifest?.config?.portfolio);
  $: formulaLines = result && bars.length && !isPortfolioResult ? buildFormulaLines(result as BacktestResult, bars) : [];
  $: activeInfo = symbols.find((s) => s.symbol === activeSymbol);
  $: canRun = runMode === 'portfolio' ? universe.length >= 2 : !!activeSymbol && !loadingBars;
  $: chartTrades = result
    ? (result.trades || []).filter((t: any) => !t.symbol || t.symbol === activeSymbol)
    : [];
  $: basePayload = buildBasePayload(activeSymbol, strategyMode, strategyParams, formulaCode, config, formulaParamsOverride);

  const LS_UNIVERSE = 'amirust.universe.v1';
  const LS_ACTIVE = 'amirust.activeSymbol.v1';

  function saveLocal() {
    try {
      localStorage.setItem(LS_UNIVERSE, JSON.stringify(universe));
      if (activeSymbol) localStorage.setItem(LS_ACTIVE, activeSymbol);
    } catch { /* ignore */ }
  }
  function loadLocal() {
    try {
      const u = JSON.parse(localStorage.getItem(LS_UNIVERSE) || '[]');
      if (Array.isArray(u)) universe = u.filter((x) => typeof x === 'string');
      const a = localStorage.getItem(LS_ACTIVE);
      if (a) activeSymbol = a;
    } catch { /* ignore */ }
  }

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
    } as any;
  }

  function toggleUniverse(sym: string) {
    if (universe.includes(sym)) {
      universe = universe.filter((s) => s !== sym);
    } else {
      universe = [...universe, sym];
    }
    saveLocal();
  }

  function selectAllVisible(syms: string[]) {
    const set = new Set(universe);
    for (const s of syms) set.add(s);
    universe = Array.from(set);
    saveLocal();
  }

  function clearVisible(syms: string[]) {
    const remove = new Set(syms);
    universe = universe.filter((s) => !remove.has(s));
    saveLocal();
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
    saveLocal();
  }

  function removeUniverse(sym: string) {
    universe = universe.filter((s) => s !== sym);
    saveLocal();
  }

  function clearUniverse() {
    universe = [];
    saveLocal();
  }

  function ensureActiveInUniverse() {
    if (activeSymbol && !universe.includes(activeSymbol)) {
      universe = [...universe, activeSymbol];
      saveLocal();
    }
  }

  function setRunMode(mode: 'single' | 'portfolio') {
    runMode = mode;
    if (mode === 'portfolio') ensureActiveInUniverse();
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
    }
  }

  async function selectSymbol(sym: string, keepResult = false) {
    if (!sym) return;
    activeSymbol = sym;
    saveLocal();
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

  function applyTemplateByName(name: string) {
    const t = formulaTemplates.find((x) => x.name === name);
    if (!t) return;
    formulaCode = t.code;
    formulaParamsOverride = {};
    strategyMode = '__formula__';
    onFormulaInput();
  }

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
    goModule('chart');
    await new Promise((r) => setTimeout(r, 0));
    chartModuleRef?.focusTrade?.(tr);
  }

  async function loadRun(r: RunSummary) {
    try {
      const res = await api.getRun(r.id);
      const isPf = !!(res.manifest.config as any)?.portfolio;
      const syms = res.manifest.symbol.split(',').map((s) => s.trim()).filter(Boolean);
      result = res;
      selectedTradeId = null;
      if (isPf) {
        runMode = 'portfolio';
        universe = syms;
        saveLocal();
      }
      const chartSym = isPf ? (syms.includes(activeSymbol) ? activeSymbol : syms[0]) : res.manifest.symbol;
      if (chartSym && chartSym !== activeSymbol) {
        await selectSymbol(chartSym, true);
      }
      toast(`Run ${res.manifest.id.slice(0, 10)} dimuat`, 'info');
      goModule('hasil');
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
      goModule('hasil');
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
      const skipped = (res as any).skipped_symbols?.length ? ` · dilewati: ${(res as any).skipped_symbols.join(', ')}` : '';
      toast(`Portofolio selesai: ${res.metrics.trades} trade, return ${fmtPct(res.metrics.total_return)}${skipped}`, 'success');
      goModule('hasil');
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
    toast(`Parameter diterapkan: ${Object.entries(params).map(([k, v]) => `${k}=${v}`).join(', ')}`, 'info');
    await runBacktest();
  }

  async function doFetchSymbol(sym: string, adjusted: boolean) {
    const clean = sym.trim();
    if (!clean || fetching) return;
    fetching = true;
    try {
      const r = await api.fetchSymbol(clean, adjusted);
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

  function goChartForSymbol(sym: string) {
    selectSymbol(sym, true);
    goModule('chart');
  }
  function goBacktestForSymbol(sym: string) {
    if (sym && sym !== activeSymbol) selectSymbol(sym, true);
    ensureActiveInUniverse();
    goModule('backtest');
  }

  onMount(async () => {
    window.addEventListener('keydown', onKeydown);
    window.addEventListener('hashchange', onHashChange);
    window.addEventListener('amirust-menu-import', onMenuImport);
    window.addEventListener('amirust-menu-export', onMenuExport);
    loadLocal();
    try {
      const [sp, sy, rn] = await Promise.all([api.getStrategies(), api.getSymbols(), api.getRuns()]);
      strategies = sp.strategies;
      formulaTemplates = sp.formula_templates;
      formulaCode = formulaTemplates[0]?.code ?? '';
      symbols = sy;
      runs = rn.runs;
      chooseStrategy('sma_cross');
      // Clean universe against known symbols (keep unknowns harmlessly? better keep as-is)
      const known = new Set(symbols.map((s) => s.symbol));
      if (universe.length) universe = universe.filter((s) => known.has(s) || s.length > 0);
      const preferred = activeSymbol && known.has(activeSymbol) ? activeSymbol : (symbols.find((s) => s.symbol === 'BBCA') ?? symbols[0])?.symbol;
      if (preferred) await selectSymbol(preferred);
    } catch (e) {
      toast('Gagal memuat data awal: ' + errText(e), 'error');
    }
  });

  function onMenuImport() {
    showImport = true;
  }
  function onMenuExport() {
    if (result?.manifest?.id) {
      window.location.href = api.exportUrl(result.manifest.id, 'pdf');
    } else {
      toast('Belum ada hasil backtest untuk diekspor', 'info');
    }
  }

  onDestroy(() => {
    window.removeEventListener('keydown', onKeydown);
    window.removeEventListener('hashchange', onHashChange);
    window.removeEventListener('amirust-menu-import', onMenuImport);
    window.removeEventListener('amirust-menu-export', onMenuExport);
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
      Equitas <strong class="mono">{fmtCompactIdr((result as any).metrics.final_equity)}</strong>
      <span class="mono {toneClass((result as any).metrics.total_return)}">{fmtPct((result as any).metrics.total_return)}</span>
    </div>
  {/if}

  <button class="primary" style="padding:8px 16px; display:flex; gap:8px; align-items:center;" on:click={runBacktest} disabled={running || !canRun} title="Ctrl+Enter">
    {#if running}<span class="spinner"></span>{/if}
    {running ? 'Menghitung…' : runMode === 'portfolio' ? '▶ Jalankan Portofolio' : '▶ Jalankan Backtest'}
  </button>
</header>

<div class="app-shell">
  <aside class="left-nav">
    <div class="nav-section-label">Modul</div>
    {#each MODULES as m}
      <button class="nav-item" class:active={activeModule === m.id} on:click={() => goModule(m.id)} aria-current={activeModule === m.id ? 'page' : undefined}>
        <span class="nav-icon">{m.icon}</span>
        <span class="nav-label">{m.label}</span>
        {#if m.id === 'watchlist'}
          <span class="nav-count">{universe.length || symbols.length}</span>
        {:else if m.id === 'hasil' && result}
          <span class="nav-count good">{(result as any).metrics.trades}</span>
        {:else if m.id === 'riwayat'}
          <span class="nav-count">{runs.length}</span>
        {/if}
      </button>
    {/each}

    <div class="nav-divider"></div>
    <div class="nav-section-label">Konteks</div>
    <div class="nav-context">
      <div class="nav-context-row"><span class="k">Simbol</span><span class="v">{activeSymbol || '—'}</span></div>
      <div class="nav-context-row"><span class="k">Mode</span><span class="v">{runMode === 'portfolio' ? 'Portofolio' : 'Single'}</span></div>
      <div class="nav-context-row"><span class="k">Universe</span><span class="v">{universe.length}</span></div>
    </div>
  </aside>

  <main class="module-main">
    {#if activeModule === 'watchlist'}
      <WatchlistModule
        {symbols}
        {activeSymbol}
        {universe}
        {runMode}
        {fetching}
        onSelectSymbol={(sym) => selectSymbol(sym)}
        onToggleUniverse={toggleUniverse}
        onSelectAllVisible={selectAllVisible}
        onClearVisible={clearVisible}
        onFetch={doFetchSymbol}
        onOpenImport={openImport}
        onGoChart={goChartForSymbol}
        onGoBacktest={goBacktestForSymbol}
      />
    {:else if activeModule === 'chart'}
      <ChartModule
        bind:this={chartModuleRef}
        {activeSymbol}
        {instrument}
        {bars}
        {barsAdjusted}
        {barsSource}
        {loadingBars}
        {indCfg}
        {overlayLines}
        {formulaLines}
        {chartTrades}
        {selectedTradeId}
        onToggleIndicator={toggleIndicator}
      />
    {:else if activeModule === 'backtest'}
      <BacktestModule
        bind:runMode
        {activeSymbol}
        {universe}
        {canRun}
        {running}
        {strategies}
        {formulaTemplates}
        {strategyMode}
        {strategyParams}
        bind:formulaCode
        {formulaError}
        {config}
        bind:pfMaxPositions
        bind:pfMaxLong
        bind:pfMaxShort
        bind:pfWorstRankHeld
        bind:pfMaxRanked
        bind:pfSeparateRank
        bind:pfRotational
        bind:pfBacktestMode
        bind:pfAllowPositionShrinking
        bind:universeInput
        onRun={runBacktest}
        onChooseStrategy={chooseStrategy}
        onFormulaInput={onFormulaInput}
        onApplyTemplate={applyTemplateByName}
        onAddUniverseInput={addUniverseInput}
        onRemoveUniverse={removeUniverse}
        onSetRunMode={setRunMode}
        onClearUniverse={clearUniverse}
        onSetParam={(name, value) => { strategyParams = { ...strategyParams, [name]: value }; }}
      />
    {:else if activeModule === 'hasil'}
      <ResultsModule
        {result}
        {selectedTradeId}
        {basePayload}
        strategyDesc={activeStrategyDesc}
        {strategyMode}
        onSelectTrade={selectTrade}
        onApplyParams={applyOptimizedParams}
      />
    {:else if activeModule === 'riwayat'}
      <HistoryModule {runs} onLoadRun={loadRun} onRefresh={loadRuns} />
    {/if}
  </main>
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
