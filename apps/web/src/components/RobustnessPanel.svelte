<script lang="ts">
  import * as api from '../lib/api';
  import type {
    BacktestResult,
    FormulaParam,
    GridCell,
    GridResult,
    HistBin,
    MonteCarloMethod,
    MonteCarloResult,
    Objective,
    ParamRange,
    ParamSpec,
    StrategyDescriptor,
    WalkForwardResult,
  } from '../lib/types';
  import {
    fmtCompactIdr,
    fmtIdr,
    fmtNum,
    fmtPct,
    fmtPctPlain,
    formatDate,
    toneClass,
  } from '../lib/format';
  import EquityChart from './EquityChart.svelte';

  export let tab: 'optimize' | 'walkforward' | 'montecarlo' = 'optimize';
  export let result: BacktestResult | null = null;
  export let basePayload: any = null;
  export let strategyDesc: StrategyDescriptor | undefined = undefined;
  export let strategyMode = '';
  export let onApplyParams: (params: Record<string, number>) => void = () => {};

  const OBJECTIVES: { value: Objective; label: string }[] = [
    { value: 'sharpe', label: 'Sharpe' },
    { value: 'cagr', label: 'CAGR' },
    { value: 'total_return', label: 'Total Return' },
    { value: 'sortino', label: 'Sortino' },
    { value: 'calmar', label: 'Calmar' },
    { value: 'profit_factor', label: 'Profit Factor' },
    { value: 'expectancy', label: 'Expectancy' },
    { value: 'final_equity', label: 'Ekuitas Akhir' },
  ];

  function errText(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }
  function objectiveLabel(o: Objective): string {
    if (typeof o === 'string' && o.startsWith('custom:')) return 'Custom: ' + o.slice(7);
    return OBJECTIVES.find((x) => x.value === o)?.label ?? o;
  }
  function r4(v: number): number {
    return Math.round(v * 1e6) / 1e6;
  }
  function fmtVal(v: number): string {
    if (!Number.isFinite(v)) return '—';
    return Math.abs(v - Math.round(v)) < 1e-9 ? String(Math.round(v)) : String(r4(v));
  }
  function fmtParams(p: Record<string, number>): string {
    return Object.entries(p)
      .map(([k, v]) => `${k}=${fmtVal(v)}`)
      .join(', ');
  }
  function fmtScore(s: number | null): string {
    if (s === null || !Number.isFinite(s)) return '—';
    return Math.abs(s) >= 1000 ? fmtNum(s, 0) : fmtNum(s, 2);
  }

  // -------------------- Grid optimization --------------------
  interface RangeCfg {
    enabled: boolean;
    start: number;
    end: number;
    step: number;
  }
  let gridParams: Record<string, RangeCfg> = {};
  let gridObjective: Objective = 'sharpe';
  let gridMinTrades = 5;
  let gridBusy = false;
  let gridResult: GridResult | null = null;
  let gridError = '';

  // Parameter Optimize()/Param() yang dideklarasikan formula (dideteksi server).
  let formulaParamSpecs: FormulaParam[] = [];
  let formulaParamError = '';
  let formulaParamCode = '';
  let formulaParamSeq = 0;
  $: formulaCodeFromPayload = basePayload?.strategy?.kind === 'formula' ? String(basePayload.strategy.code ?? '') : '';
  $: if (formulaCodeFromPayload !== formulaParamCode) {
    formulaParamCode = formulaCodeFromPayload;
    loadFormulaParams(formulaCodeFromPayload);
  }
  async function loadFormulaParams(code: string) {
    const seq = ++formulaParamSeq;
    if (!code.trim()) {
      formulaParamSpecs = [];
      formulaParamError = '';
      return;
    }
    try {
      const r = await api.getFormulaParams(code);
      if (seq !== formulaParamSeq) return;
      formulaParamSpecs = r.params;
      formulaParamError = '';
    } catch (e) {
      if (seq !== formulaParamSeq) return;
      formulaParamSpecs = [];
      formulaParamError = errText(e);
    }
  }

  $: formulaMode = strategyMode === '__formula__';
  $: paramList = formulaMode
    ? formulaParamSpecs.map((p) => ({
        name: p.name,
        label: p.name,
        default: p.default,
        min: p.min,
        max: p.max,
        step: p.step > 0 ? p.step : 1,
        integer: Number.isInteger(p.step),
      }))
    : (strategyDesc?.params ?? []);
  $: parametric = paramList.length > 0;

  function initGrid() {
    const out: Record<string, RangeCfg> = {};
    if (formulaMode) {
      // Formula: rentang awal = deklarasi Optimize(nama, default, min, max, step).
      paramList.forEach((ps) => {
        out[ps.name] = { enabled: true, start: r4(ps.min), end: r4(ps.max), step: r4(ps.step > 0 ? ps.step : 1) };
      });
      gridParams = out;
      return;
    }
    const list = strategyDesc?.params ?? [];
    list.forEach((ps: ParamSpec, i: number) => {
      const def = Number(ps.default);
      const clamp = (v: number) => Math.min(ps.max, Math.max(ps.min, v));
      const stepBase = ps.step > 0 ? ps.step : 1;
      const snap = (v: number) => (ps.step > 0 ? Math.round(v / ps.step) * ps.step : v);
      let start = clamp(snap(def * 0.7));
      let end = clamp(snap(def * 1.3));
      let step = stepBase;
      if (end <= start) {
        end = clamp(start + step * 4);
        if (end <= start) start = clamp(end - step * 4);
      }
      if (end <= start) {
        start = ps.min;
        end = Math.min(ps.max, ps.min + step * 4);
      }
      let guard = 0;
      while (guard < 300 && step > 0 && (end - start) / step > 7) {
        step += stepBase;
        guard++;
      }
      out[ps.name] = { enabled: i < 2, start: r4(start), end: r4(end), step: r4(step) };
    });
    gridParams = out;
  }

  let gridKey = '';
  let lastGridKey = '';
  $: gridKey = `${strategyMode}|${paramList.map((p) => `${p.name}:${p.default}:${p.min}:${p.max}:${p.step}`).join(',')}`;
  $: if (gridKey !== lastGridKey) {
    lastGridKey = gridKey;
    initGrid();
    gridResult = null;
    wfResult = null;
    gridError = '';
    wfError = '';
  }

  function activeRanges(_deps?: Record<string, RangeCfg>): ParamRange[] {
    const out: ParamRange[] = [];
    for (const key of Object.keys(gridParams)) {
      const c = gridParams[key];
      if (!c.enabled) continue;
      out.push({ name: key, start: Number(c.start), end: Number(c.end), step: Number(c.step) });
    }
    return out;
  }
  $: ranges = activeRanges(gridParams);

  function countCombos(ranges: ParamRange[]): number {
    if (!ranges.length) return 0;
    let total = 1;
    for (const r of ranges) {
      if (!(r.step > 0) || r.end < r.start || !Number.isFinite(r.start) || !Number.isFinite(r.end)) return -1;
      const n = Math.floor((r.end - r.start) / r.step + 1e-9) + 1;
      total *= n;
      if (total > 2000) return total;
    }
    return total;
  }
  $: comboCount = countCombos(ranges);

  async function runGrid() {
    if (!basePayload || gridBusy) return;
    const rs = activeRanges(gridParams);
    if (!rs.length) {
      gridError = 'Aktifkan minimal satu parameter untuk di-grid.';
      return;
    }
    if (comboCount < 0) {
      gridError = 'Rentang tidak valid (step harus > 0 dan akhir >= awal).';
      return;
    }
    if (comboCount > 2000) {
      gridError = `Terlalu banyak kombinasi (${comboCount}); batas 2000. Persempit rentang/step.`;
      return;
    }
    gridBusy = true;
    gridError = '';
    try {
      gridResult = await api.runOptimize({
        ...basePayload,
        param_ranges: rs,
        objective: gridObjective,
        min_trades: Number(gridMinTrades) || 0,
        max_combinations: 2000,
      });
      if (!gridResult.best) {
        gridError = `Tidak ada kombinasi yang memenuhi minimal ${gridMinTrades} trade.`;
      }
    } catch (e) {
      gridResult = null;
      gridError = errText(e);
    } finally {
      gridBusy = false;
    }
  }

  interface HeatData {
    p0: string;
    p1: string;
    xs: number[];
    ys: number[];
    map: Map<string, GridCell>;
    minScore: number;
    maxScore: number;
    bestKey: string;
  }
  let heat: HeatData | null = null;
  $: heat = buildHeat(gridResult);

  function buildHeat(g: GridResult | null): HeatData | null {
    if (!g || g.param_names.length !== 2 || g.cells.length === 0) return null;
    const [p0, p1] = g.param_names;
    const xs = Array.from(new Set(g.cells.map((c) => c.params[p0]))).sort((a, b) => a - b);
    const ys = Array.from(new Set(g.cells.map((c) => c.params[p1]))).sort((a, b) => a - b);
    const map = new Map<string, GridCell>();
    for (const c of g.cells) map.set(`${c.params[p0]}|${c.params[p1]}`, c);
    const scores = g.cells
      .map((c) => c.score)
      .filter((s): s is number => s !== null && Number.isFinite(s));
    const minScore = scores.length ? Math.min(...scores) : 0;
    const maxScore = scores.length ? Math.max(...scores) : 1;
    const bestKey = g.best ? `${g.best.params[p0]}|${g.best.params[p1]}` : '';
    return { p0, p1, xs, ys, map, minScore, maxScore, bestKey };
  }

  function heatStyle(score: number | null, h: HeatData | null): string {
    if (score === null || !Number.isFinite(score) || !h) return '';
    const span = h.maxScore - h.minScore;
    const t = span > 1e-12 ? (score - h.minScore) / span : 0.5;
    if (t >= 0.5) {
      const a = 0.14 + 0.62 * ((t - 0.5) * 2);
      return `background: rgba(34,197,94,${a.toFixed(2)});`;
    }
    const a = 0.08 + 0.46 * (1 - t * 2);
    return `background: rgba(244,63,94,${a.toFixed(2)});`;
  }

  function applyCell(c: GridCell) {
    onApplyParams({ ...c.params });
  }

  // -------------------- Walk-forward --------------------
  let wfIs = 750;
  let wfOos = 250;
  let wfStep = 250;
  let wfAnchored = false;
  let wfObjective: Objective = 'cagr';
  let wfMinTrades = 3;
  let wfBusy = false;
  let wfResult: WalkForwardResult | null = null;
  let wfError = '';

  async function runWf() {
    if (!basePayload || wfBusy) return;
    const rs = activeRanges(gridParams);
    if (!rs.length) {
      wfError = 'Aktifkan minimal satu parameter grid di tab Optimasi terlebih dahulu.';
      return;
    }
    if (comboCount < 0 || comboCount > 2000) {
      wfError = 'Rentang grid tidak valid atau melebihi 2000 kombinasi.';
      return;
    }
    wfBusy = true;
    wfError = '';
    try {
      wfResult = await api.runWalkForward({
        ...basePayload,
        param_ranges: rs,
        wf: {
          in_sample_bars: Number(wfIs),
          out_sample_bars: Number(wfOos),
          step_bars: Number(wfStep) > 0 ? Number(wfStep) : null,
          anchored: wfAnchored,
          objective: wfObjective,
          min_trades: Number(wfMinTrades) || 0,
          max_combinations: 2000,
        },
      });
    } catch (e) {
      wfResult = null;
      wfError = errText(e);
    } finally {
      wfBusy = false;
    }
  }

  // -------------------- Monte Carlo --------------------
  let mcRuns = 1000;
  let mcSeed = 42;
  let mcMethod: MonteCarloMethod = 'daily_returns';
  let mcBusy = false;
  let mcResult: MonteCarloResult | null = null;
  let mcError = '';
  let mcResultId = '';
  $: if ((result?.manifest.id ?? '') !== mcResultId) {
    mcResultId = result?.manifest.id ?? '';
    mcResult = null;
    mcError = '';
  }

  async function runMc() {
    if (!result || mcBusy) {
      mcError = 'Jalankan backtest terlebih dahulu.';
      return;
    }
    mcBusy = true;
    mcError = '';
    try {
      mcResult = await api.runMonteCarlo(result.manifest.id, {
        runs: Number(mcRuns) || 1000,
        seed: Number(mcSeed) || 0,
        method: mcMethod,
      });
    } catch (e) {
      mcResult = null;
      mcError = errText(e);
    } finally {
      mcBusy = false;
    }
  }

  function histMax(hist: HistBin[]): number {
    let m = 1;
    for (const h of hist) if (h.count > m) m = h.count;
    return m;
  }
  function cellCtx(c: GridCell, objective: Objective): string {
    return `${fmtParams(c.params)} · ${objectiveLabel(objective)} ${fmtScore(c.score)} · return ${fmtPct(c.metrics.total_return)} · DD ${fmtPctPlain(c.metrics.max_drawdown)} · PF ${fmtNum(c.metrics.profit_factor, 2)} · ${c.metrics.trades} trade`;
  }
</script>

<div class="robust-panel">
  {#if tab === 'optimize'}
    {#if !basePayload}
      <div class="empty-state">Pilih simbol terlebih dahulu.</div>
    {:else if !parametric}
      <div class="empty-state">
        {#if formulaMode}
          Strategi <strong>Formula</strong> belum memiliki parameter numerik yang bisa di-grid.
          {#if formulaParamError}
            <div class="robust-error" style="margin-top:8px;">{formulaParamError}</div>
          {:else}
            Tambahkan deklarasi seperti <code>fast = Optimize("fast", 10, 5, 25, 5);</code>
            (atau <code>Param</code>) di formula — rentang min/max/step otomatis menjadi grid di tab ini.
          {/if}
        {:else}
          Optimasi grid tersedia untuk strategi bawaan berparameter (SMA/EMA Cross, RSI, Donchian, MACD).
        {/if}
      </div>
    {:else}
      <div class="robust-controls">
        <div class="section-label" style="margin-top:0">Rentang parameter ({formulaMode ? 'Formula · Optimize()' : strategyDesc?.label})</div>
        <div class="range-grid">
          {#each paramList as ps}
            {#if gridParams[ps.name]}
              <div class="range-row" class:off={!gridParams[ps.name].enabled}>
                <label class="check">
                  <input type="checkbox" bind:checked={gridParams[ps.name].enabled} />
                  {ps.label} <span class="muted mono">({ps.name})</span>
                </label>
                <div class="range-inputs">
                  <label>awal <input type="number" step={ps.step} bind:value={gridParams[ps.name].start} disabled={!gridParams[ps.name].enabled} /></label>
                  <label>akhir <input type="number" step={ps.step} bind:value={gridParams[ps.name].end} disabled={!gridParams[ps.name].enabled} /></label>
                  <label>step <input type="number" step={ps.step} min="0.0001" bind:value={gridParams[ps.name].step} disabled={!gridParams[ps.name].enabled} /></label>
                </div>
              </div>
            {/if}
          {/each}
        </div>
        <div class="field-grid" style="margin-top:8px;">
          <label class="field">
            Objektif
            <select bind:value={gridObjective}>
              {#each OBJECTIVES as o}<option value={o.value}>{o.label}</option>{/each}
            </select>
          </label>
          <label class="field">
            Minimal trade per kombinasi
            <input type="number" min="0" step="1" bind:value={gridMinTrades} />
          </label>
        </div>
        <div class="robust-actions">
          <button class="primary" on:click={runGrid} disabled={gridBusy || !ranges.length}>
            {#if gridBusy}<span class="spinner"></span>{:else}▶{/if}
            {gridBusy ? 'Mengoptimasi…' : 'Jalankan Optimasi'}
          </button>
          <span class="formula-hint">
            {#if !ranges.length}
              Aktifkan parameter untuk di-grid.
            {:else if comboCount < 0}
              Rentang tidak valid.
            {:else}
              {comboCount.toLocaleString('id-ID')} kombinasi · 1–2 parameter memberi heatmap
            {/if}
          </span>
        </div>
        {#if gridError}<div class="robust-error">{gridError}</div>{/if}
      </div>

      {#if gridResult}
        <div class="robust-result">
          <div class="robust-summary">
            <span>
              <strong>{gridResult.engine ?? 'grid'}</strong>
              {#if gridResult.runs}· Runs {gridResult.runs}{/if}
              {#if gridResult.max_eval}· MaxEval {gridResult.max_eval}{/if}
              · <strong>{gridResult.evaluated}</strong> dievaluasi
              {#if gridResult.skipped > 0}· <span class="muted">{gridResult.skipped} dilewati (kombinasi invalid)</span>{/if}
              · {gridResult.elapsed_ms} ms · {gridResult.bars_count} bar ({formatDate(gridResult.start_ts)} s.d. {formatDate(gridResult.end_ts)})
            </span>
            {#if gridResult.best}
              <span class="best-line">
                Terbaik: <strong class="mono">{fmtParams(gridResult.best.params)}</strong>
                · {objectiveLabel(gridResult.objective)} <strong>{fmtScore(gridResult.best.score)}</strong>
                <button class="ghost small" on:click={() => gridResult?.best && applyCell(gridResult.best)}>Terapkan</button>
              </span>
            {/if}
          </div>
          {#if gridResult.notes?.length}
            <div class="formula-hint" style="margin-top:4px;">Catatan: {gridResult.notes[0]}</div>
          {/if}

          {#if heat}
            <div class="table-wrap heat-table-wrap" style="margin-top:10px;">
              <table class="heat-grid">
                <thead>
                  <tr>
                    <th class="corner">{heat.p1} ↓ / {heat.p0} →</th>
                    {#each heat.xs as xv}<th class="mono">{fmtVal(xv)}</th>{/each}
                  </tr>
                </thead>
                <tbody>
                  {#each [...heat.ys].reverse() as yv}
                    <tr>
                      <td class="axis mono">{fmtVal(yv)}</td>
                      {#each heat.xs as xv}
                        {@const cell = heat.map.get(`${xv}|${yv}`)}
                        <td
                          class="heat-cell"
                          class:best={heat.bestKey === `${xv}|${yv}`}
                          style={cell ? heatStyle(cell.score, heat) : ''}
                          title={cell ? cellCtx(cell, gridResult.objective) + ' — klik untuk menjalankan backtest' : 'Kombinasi tidak valid'}
                          on:click={() => cell && applyCell(cell)}
                          on:keydown={(e) => e.key === 'Enter' && cell && applyCell(cell)}
                          role="button"
                          tabindex="0"
                        >
                          {#if cell}
                            <div class="cell-score">{fmtScore(cell.score)}</div>
                            <div class="cell-sub">{fmtPct(cell.metrics.total_return, 0)}</div>
                          {:else}
                            <span class="muted">—</span>
                          {/if}
                        </td>
                      {/each}
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
            <div class="formula-hint" style="margin-top:4px;">Warna = peringkat skor objektif di grid. Klik sel untuk menerapkan parameter ke backtest.</div>
          {/if}

          <div class="table-wrap" style="margin-top:10px; max-height:240px; border:1px solid var(--border-soft); border-radius:10px;">
            <table class="trades compact">
              <thead>
                <tr>
                  <th>#</th>
                  <th class="left">Parameter</th>
                  <th>{objectiveLabel(gridResult.objective)}</th>
                  <th>Return</th>
                  <th>CAGR</th>
                  <th>Max DD</th>
                  <th>Trade</th>
                  <th>Win%</th>
                  <th>PF</th>
                  <th></th>
                </tr>
              </thead>
              <tbody>
                {#each gridResult.cells.slice(0, 30) as c, i}
                  <tr class:best-row={gridResult.best && fmtParams(c.params) === fmtParams(gridResult.best.params)}>
                    <td>{i + 1}</td>
                    <td class="left mono">{fmtParams(c.params)}</td>
                    <td class="mono">{fmtScore(c.score)}</td>
                    <td class={toneClass(c.metrics.total_return)}>{fmtPct(c.metrics.total_return)}</td>
                    <td class={toneClass(c.metrics.cagr)}>{fmtPct(c.metrics.cagr)}</td>
                    <td class="neg">{fmtPctPlain(c.metrics.max_drawdown)}</td>
                    <td>{c.metrics.trades}</td>
                    <td>{fmtPctPlain(c.metrics.win_rate, 1)}</td>
                    <td>{fmtNum(c.metrics.profit_factor, 2)}</td>
                    <td><button class="ghost small" on:click={() => applyCell(c)} disabled={!c.eligible} title={c.eligible ? 'Jalankan backtest dengan parameter ini' : `Kurang dari ${gridResult.min_trades} trade`}>Terapkan</button></td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </div>
      {/if}
    {/if}
  {:else if tab === 'walkforward'}
    {#if !basePayload || !parametric}
      <div class="empty-state">
        Walk-forward memakai grid parameter dari strategi bawaan berparameter atau formula dengan <code>Optimize()</code>. Pilih strategi di kanan, atur grid di tab <strong>Optimasi</strong>, lalu jalankan.
      </div>
    {:else}
      <div class="robust-controls">
        <div class="formula-hint" style="margin-bottom:8px;">
          Grid mengikuti tab <strong>Optimasi</strong>: {ranges.length} parameter aktif, {comboCount < 0 ? '—' : comboCount.toLocaleString('id-ID')} kombinasi.
          In-sample dioptimasi ulang tiap window; parameter terbaik diuji out-of-sample dan kurva OOS dirantai.
        </div>
        <div class="field-grid">
          <label class="field">Panjang IS (bar) <input type="number" min="30" step="10" bind:value={wfIs} /></label>
          <label class="field">Panjang OOS (bar) <input type="number" min="10" step="10" bind:value={wfOos} /></label>
          <label class="field">Step (bar) <input type="number" min="1" step="10" bind:value={wfStep} /></label>
          <label class="field">Min trade per window <input type="number" min="0" step="1" bind:value={wfMinTrades} /></label>
          <label class="field">
            Objektif
            <select bind:value={wfObjective}>
              {#each OBJECTIVES as o}<option value={o.value}>{o.label}</option>{/each}
            </select>
          </label>
          <label class="check" style="align-self:end; padding-bottom:8px;">
            <input type="checkbox" bind:checked={wfAnchored} /> Anchored (IS melebar dari awal)
          </label>
        </div>
        <div class="robust-actions">
          <button class="primary" on:click={runWf} disabled={wfBusy || !ranges.length}>
            {#if wfBusy}<span class="spinner"></span>{:else}▶{/if}
            {wfBusy ? 'Menghitung walk-forward…' : 'Jalankan Walk-Forward'}
          </button>
          <span class="formula-hint">Rolling: IS {wfIs} bar → OOS {wfOos} bar, geser {wfStep} bar.</span>
        </div>
        {#if wfError}<div class="robust-error">{wfError}</div>{/if}
      </div>

      {#if wfResult}
        <div class="robust-result">
          <div class="robust-summary">
            <span><strong>{wfResult.windows.length}</strong> window · {wfResult.evaluated_combinations} evaluasi IS · {wfResult.elapsed_ms} ms</span>
            {#if wfResult.oos_efficiency !== null}
              <span>Efisiensi OOS/IS: <strong class={toneClass(wfResult.oos_efficiency)}>{fmtNum(wfResult.oos_efficiency, 2)}</strong></span>
            {/if}
          </div>
          <div class="kpi-grid" style="margin-top:10px;">
            <div class="kpi"><div class="k-label">Return OOS Gabungan</div><div class="k-value {toneClass(wfResult.combined_metrics.total_return)}">{fmtPct(wfResult.combined_metrics.total_return)}</div><div class="k-sub">{wfResult.combined_metrics.trades} trade</div></div>
            <div class="kpi"><div class="k-label">CAGR OOS</div><div class="k-value {toneClass(wfResult.combined_metrics.cagr)}">{fmtPct(wfResult.combined_metrics.cagr)}</div><div class="k-sub">kurva dirantai</div></div>
            <div class="kpi"><div class="k-label">Max Drawdown OOS</div><div class="k-value neg">{fmtPctPlain(wfResult.combined_metrics.max_drawdown)}</div><div class="k-sub">{wfResult.combined_metrics.max_drawdown_duration_bars} bar</div></div>
            <div class="kpi"><div class="k-label">Sharpe OOS</div><div class="k-value">{fmtNum(wfResult.combined_metrics.sharpe, 2)}</div><div class="k-sub">harian × √252</div></div>
            <div class="kpi"><div class="k-label">Win Rate OOS</div><div class="k-value">{fmtPctPlain(wfResult.combined_metrics.win_rate)}</div><div class="k-sub">PF {fmtNum(wfResult.combined_metrics.profit_factor, 2)}</div></div>
            <div class="kpi"><div class="k-label">Ekuitas Akhir OOS</div><div class="k-value">{fmtCompactIdr(wfResult.combined_metrics.final_equity)}</div><div class="k-sub">awal {fmtCompactIdr(wfResult.combined_metrics.initial_equity)}</div></div>
          </div>
          <div class="wf-chart" style="margin-top:10px;">
            <div class="mini-head" style="padding-left:0;"><span class="title">Kurva Ekuitas Out-of-Sample Gabungan</span><span class="formula-hint">tiap window OOS dirantai dengan modal berjalan</span></div>
            <EquityChart curve={wfResult.equity_curve} />
          </div>
          <div class="table-wrap" style="margin-top:10px; max-height:260px; border:1px solid var(--border-soft); border-radius:10px;">
            <table class="trades compact">
              <thead>
                <tr>
                  <th>#</th>
                  <th class="left">IS</th>
                  <th class="left">OOS</th>
                  <th class="left">Parameter terbaik (IS)</th>
                  <th>IS Return</th>
                  <th>OOS Return</th>
                  <th>OOS DD</th>
                  <th>OOS Trade</th>
                  <th>Win%</th>
                  <th>Efisiensi</th>
                </tr>
              </thead>
              <tbody>
                {#each wfResult.windows as w}
                  <tr>
                    <td>{w.index + 1}</td>
                    <td class="left mono">{formatDate(w.is_start_ts).slice(2)} → {formatDate(w.is_end_ts).slice(2)}</td>
                    <td class="left mono">{formatDate(w.oos_start_ts).slice(2)} → {formatDate(w.oos_end_ts).slice(2)}</td>
                    <td class="left mono">{fmtParams(w.best_params)}</td>
                    <td class={toneClass(w.is_metrics.total_return)}>{fmtPct(w.is_metrics.total_return, 1)}</td>
                    <td class={toneClass(w.oos_metrics.total_return)}>{fmtPct(w.oos_metrics.total_return, 1)}</td>
                    <td class="neg">{fmtPctPlain(w.oos_metrics.max_drawdown, 1)}</td>
                    <td>{w.oos_metrics.trades}</td>
                    <td>{fmtPctPlain(w.oos_metrics.win_rate, 0)}</td>
                    <td class={toneClass(w.oos_efficiency)}>{w.oos_efficiency === null ? '—' : fmtNum(w.oos_efficiency, 2)}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </div>
      {/if}
    {/if}
  {:else if tab === 'montecarlo'}
    {#if !result}
      <div class="empty-state">Jalankan backtest terlebih dahulu — Monte Carlo memakai hasil run yang baru saja dihitung (tersimpan di riwayat).</div>
    {:else}
      <div class="robust-controls">
        <div class="formula-hint" style="margin-bottom:8px;">
          Simulasi {result.manifest.symbol} · {result.manifest.bars_count} bar · {result.metrics.trades} trade.
          Metode <code>daily_returns</code> mem-bootstrap return harian kurva ekuitas; <code>trade_bootstrap</code> mengacak urutan trade.
        </div>
        <div class="field-grid">
          <label class="field">Jumlah simulasi <input type="number" min="10" max="20000" step="100" bind:value={mcRuns} /></label>
          <label class="field">Seed RNG <input type="number" min="0" step="1" bind:value={mcSeed} /></label>
          <label class="field" style="grid-column: 1 / 3;">
            Metode
            <select bind:value={mcMethod}>
              <option value="daily_returns">Bootstrap return harian (default)</option>
              <option value="trade_bootstrap">Bootstrap urutan trade</option>
            </select>
          </label>
        </div>
        <div class="robust-actions">
          <button class="primary" on:click={runMc} disabled={mcBusy}>
            {#if mcBusy}<span class="spinner"></span>{:else}▶{/if}
            {mcBusy ? 'Mensimulasikan…' : 'Jalankan Monte Carlo'}
          </button>
          <span class="formula-hint">Deterministik untuk seed yang sama.</span>
        </div>
        {#if mcError}<div class="robust-error">{mcError}</div>{/if}
      </div>

      {#if mcResult}
        <div class="robust-result">
          <div class="robust-summary">
            <span><strong>{mcResult.runs.toLocaleString('id-ID')}</strong> simulasi · seed {mcResult.seed} · horizon {mcResult.horizon} · metode {mcResult.method === 'daily_returns' ? 'return harian' : 'trade bootstrap'}</span>
            <span>Observasi aktual: return <strong class={toneClass(mcResult.observed_total_return)}>{fmtPct(mcResult.observed_total_return)}</strong> · max DD <strong class="neg">{fmtPctPlain(mcResult.observed_max_drawdown)}</strong></span>
          </div>
          <div class="kpi-grid" style="margin-top:10px;">
            <div class="kpi"><div class="k-label">Median Return</div><div class="k-value {toneClass(mcResult.total_return.p50)}">{fmtPct(mcResult.total_return.p50)}</div><div class="k-sub">P5 {fmtPct(mcResult.total_return.p5, 1)} · P95 {fmtPct(mcResult.total_return.p95, 1)}</div></div>
            <div class="kpi"><div class="k-label">Median Max DD</div><div class="k-value neg">{fmtPctPlain(mcResult.max_drawdown.p50)}</div><div class="k-sub">P95 {fmtPctPlain(mcResult.max_drawdown.p95, 1)}</div></div>
            <div class="kpi"><div class="k-label">Probabilitas Profit</div><div class="k-value {mcResult.prob_profit >= 0.5 ? 'pos' : 'neg'}">{fmtPctPlain(mcResult.prob_profit, 1)}</div><div class="k-sub">P(return &gt; 0)</div></div>
            <div class="kpi"><div class="k-label">P(DD &gt; 20%)</div><div class="k-value neg">{fmtPctPlain(mcResult.prob_drawdown_gt_20, 1)}</div><div class="k-sub">P(DD &gt; 30%) {fmtPctPlain(mcResult.prob_drawdown_gt_30, 1)}</div></div>
          </div>

          <div class="table-wrap" style="margin-top:10px; border:1px solid var(--border-soft); border-radius:10px;">
            <table class="trades compact">
              <thead><tr><th class="left">Metrik</th><th>P5</th><th>P25</th><th>Median</th><th>P75</th><th>P95</th><th>Mean</th></tr></thead>
              <tbody>
                <tr>
                  <td class="left">Total Return</td>
                  <td class={toneClass(mcResult.total_return.p5)}>{fmtPct(mcResult.total_return.p5, 1)}</td>
                  <td class={toneClass(mcResult.total_return.p25)}>{fmtPct(mcResult.total_return.p25, 1)}</td>
                  <td class={toneClass(mcResult.total_return.p50)}>{fmtPct(mcResult.total_return.p50, 1)}</td>
                  <td class={toneClass(mcResult.total_return.p75)}>{fmtPct(mcResult.total_return.p75, 1)}</td>
                  <td class={toneClass(mcResult.total_return.p95)}>{fmtPct(mcResult.total_return.p95, 1)}</td>
                  <td class={toneClass(mcResult.total_return.mean)}>{fmtPct(mcResult.total_return.mean, 1)}</td>
                </tr>
                <tr>
                  <td class="left">Max Drawdown</td>
                  <td class="neg">{fmtPctPlain(mcResult.max_drawdown.p5, 1)}</td>
                  <td class="neg">{fmtPctPlain(mcResult.max_drawdown.p25, 1)}</td>
                  <td class="neg">{fmtPctPlain(mcResult.max_drawdown.p50, 1)}</td>
                  <td class="neg">{fmtPctPlain(mcResult.max_drawdown.p75, 1)}</td>
                  <td class="neg">{fmtPctPlain(mcResult.max_drawdown.p95, 1)}</td>
                  <td class="neg">{fmtPctPlain(mcResult.max_drawdown.mean, 1)}</td>
                </tr>
                <tr>
                  <td class="left">Ekuitas Akhir</td>
                  <td>{fmtIdr(mcResult.final_equity.p5)}</td>
                  <td>{fmtIdr(mcResult.final_equity.p25)}</td>
                  <td>{fmtIdr(mcResult.final_equity.p50)}</td>
                  <td>{fmtIdr(mcResult.final_equity.p75)}</td>
                  <td>{fmtIdr(mcResult.final_equity.p95)}</td>
                  <td>{fmtIdr(mcResult.final_equity.mean)}</td>
                </tr>
              </tbody>
            </table>
          </div>

          <div class="hist-grid">
            {#if mcResult.total_return_hist.length}
              <div class="hist-block">
                <div class="hist-title">Distribusi Total Return</div>
                <div class="hist-bars">
                  {#each mcResult.total_return_hist as b}
                    <div class="hist-col" title={`${fmtPct(b.lo, 1)} s.d. ${fmtPct(b.hi, 1)}: ${b.count} simulasi`}>
                      <div class="hist-bar" style={`height:${Math.max(2, (b.count / histMax(mcResult.total_return_hist)) * 100)}%`}></div>
                    </div>
                  {/each}
                </div>
                <div class="hist-axis">
                  <span>{fmtPct(mcResult.total_return_hist[0].lo, 1)}</span>
                  <span>{fmtPct(mcResult.total_return_hist[mcResult.total_return_hist.length - 1].hi, 1)}</span>
                </div>
              </div>
            {/if}
            {#if mcResult.max_drawdown_hist.length}
              <div class="hist-block">
                <div class="hist-title">Distribusi Max Drawdown</div>
                <div class="hist-bars">
                  {#each mcResult.max_drawdown_hist as b}
                    <div class="hist-col" title={`${fmtPctPlain(b.lo, 1)} s.d. ${fmtPctPlain(b.hi, 1)}: ${b.count} simulasi`}>
                      <div class="hist-bar hist-bar-dd" style={`height:${Math.max(2, (b.count / histMax(mcResult.max_drawdown_hist)) * 100)}%`}></div>
                    </div>
                  {/each}
                </div>
                <div class="hist-axis">
                  <span>{fmtPctPlain(mcResult.max_drawdown_hist[0].lo, 1)}</span>
                  <span>{fmtPctPlain(mcResult.max_drawdown_hist[mcResult.max_drawdown_hist.length - 1].hi, 1)}</span>
                </div>
              </div>
            {/if}
          </div>
        </div>
      {/if}
    {/if}
  {/if}
</div>
