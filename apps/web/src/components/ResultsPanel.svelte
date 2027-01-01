<script lang="ts">
  import type { BacktestResult, PortfolioSymbolStat, StrategyDescriptor, Trade } from '../lib/types';
  import {
    fmtCompactIdr,
    formatDateShort,
    fmtDateTime,
    fmtIdr,
    fmtNum,
    fmtPct,
    fmtPctPlain,
    formatDate,
    toneClass,
  } from '../lib/format';
  import RobustnessPanel from './RobustnessPanel.svelte';

  export let result: BacktestResult | null = null;
  export let selectedTradeId: number | null = null;
  export let onSelectTrade: (tr: Trade) => void = () => {};
  export let basePayload: any = null;
  export let strategyDesc: StrategyDescriptor | undefined = undefined;
  export let strategyMode = '';
  export let onApplyParams: (params: Record<string, number>) => void = () => {};

  let activeTab:
    | 'summary'
    | 'symbols'
    | 'trades'
    | 'orders'
    | 'monthly'
    | 'manifest'
    | 'optimize'
    | 'walkforward'
    | 'montecarlo' = 'summary';

  let tradeSymbolFilter = 'ALL';

  type TradeLegMeta = { legLabel: string; avgEntry: number; legCount: number };

  function buildTradeLegMeta(trades: Trade[]): Map<number, TradeLegMeta> {
    const out = new Map<number, TradeLegMeta>();
    // Backend baru sudah mengirim leg_index/leg_count/avg_entry_price.
    // Untuk run lama yang belum punya field itu, kelompokkan per (simbol, sisi, exit_ts).
    const groups = new Map<string, Trade[]>();
    for (const t of trades) {
      if (t.leg_index != null && t.leg_count != null && t.avg_entry_price != null) continue;
      const key = `${t.symbol ?? ''}|${t.side}|${t.exit_ts}`;
      const g = groups.get(key);
      if (g) g.push(t);
      else groups.set(key, [t]);
    }
    const fallback = new Map<number, TradeLegMeta>();
    for (const g of groups.values()) {
      const totalQty = g.reduce((s, t) => s + Math.abs(t.qty), 0);
      const avg = totalQty > 0 ? g.reduce((s, t) => s + t.entry_price * Math.abs(t.qty), 0) / totalQty : g[0].entry_price;
      const ordered = [...g].sort((a, b) => a.entry_ts - b.entry_ts || a.id - b.id);
      ordered.forEach((t, i) => {
        fallback.set(t.id, {
          legLabel: g.length > 1 ? `${i + 1}/${g.length}` : '—',
          avgEntry: avg,
          legCount: g.length,
        });
      });
    }
    for (const t of trades) {
      if (t.leg_index != null && t.leg_count != null && t.avg_entry_price != null) {
        out.set(t.id, {
          legLabel: t.leg_count > 1 ? `${t.leg_index}/${t.leg_count}` : '—',
          avgEntry: t.avg_entry_price,
          legCount: t.leg_count,
        });
      } else {
        const f = fallback.get(t.id);
        out.set(t.id, f ?? { legLabel: '—', avgEntry: t.entry_price, legCount: 1 });
      }
    }
    return out;
  }

  $: tradeLegMeta = buildTradeLegMeta(result ? result.trades : []);
  $: m = result?.metrics;
  $: kpis = m ? buildKpis(m) : [];
  $: symbolStats = ((result as any)?.symbol_stats ?? []) as PortfolioSymbolStat[];
  $: isPortfolio = symbolStats.length > 0 || !!(result?.manifest.config as any)?.portfolio;
  $: tradeSymbols = result
    ? Array.from(new Set(result.trades.map((t) => t.symbol).filter((s): s is string => !!s)))
    : [];
  $: if (result) tradeSymbolFilter = 'ALL';
  $: filteredTrades = result
    ? result.trades.filter((t) => tradeSymbolFilter === 'ALL' || t.symbol === tradeSymbolFilter)
    : [];

  function buildKpis(m: any) {
    return [
      { label: 'Total Return', value: fmtPct(m.total_return), tone: toneClass(m.total_return), sub: `Akhir ${fmtCompactIdr(m.final_equity)}` },
      { label: 'CAGR', value: fmtPct(m.cagr), tone: toneClass(m.cagr), sub: `Awal ${fmtCompactIdr(m.initial_equity)}` },
      { label: 'Max Drawdown', value: fmtPctPlain(m.max_drawdown), tone: 'neg', sub: `${m.max_drawdown_duration_bars} bar` },
      { label: 'Sharpe', value: fmtNum(m.sharpe, 2), tone: (m.sharpe ?? 0) > 1 ? 'pos' : '', sub: 'harian × √252' },
      { label: 'Sortino', value: fmtNum(m.sortino, 2), tone: (m.sortino ?? 0) > 1 ? 'pos' : '', sub: 'downside deviasi' },
      { label: 'Calmar', value: fmtNum(m.calmar, 2), tone: '' },
      { label: 'Volatilitas', value: fmtPctPlain(m.volatility), tone: '', sub: 'tahunan' },
      { label: 'Win Rate', value: fmtPctPlain(m.win_rate), tone: m.win_rate >= 0.5 ? 'pos' : '', sub: `${m.trades} trade` },
      { label: 'Profit Factor', value: fmtNum(m.profit_factor, 2), tone: (m.profit_factor ?? 0) > 1 ? 'pos' : '' },
      { label: 'Expectancy', value: fmtIdr(m.expectancy), tone: toneClass(m.expectancy), sub: 'per trade' },
      { label: 'Exposure', value: fmtPctPlain(m.exposure), tone: '', sub: 'waktu di pasar' },
      { label: 'Turnover', value: `${fmtNum(m.turnover, 2)}x`, tone: '', sub: 'notional / ekuitas' },
      { label: 'Alpha (thn)', value: fmtPct(m.alpha), tone: toneClass(m.alpha), sub: 'vs benchmark' },
      { label: 'Beta', value: fmtNum(m.beta, 2), tone: '' },
      { label: 'Korelasi', value: fmtNum(m.correlation, 2), tone: '' },
      { label: 'Benchmark', value: fmtPct(m.benchmark_return), tone: toneClass(m.benchmark_return), sub: result?.manifest.benchmark_symbol || '—' },
      { label: 'Komisi Total', value: fmtCompactIdr(m.total_commission), tone: 'neg', sub: `${m.trades} trade` },
      { label: 'Slippage Total', value: fmtCompactIdr(m.total_slippage), tone: 'neg' },
      { label: 'Avg Win', value: fmtCompactIdr(m.avg_win ?? 0), tone: 'pos' },
      { label: 'Avg Loss', value: fmtCompactIdr(m.avg_loss ?? 0), tone: 'neg' },
      { label: 'Holding Rata-rata', value: `${fmtNum(m.avg_holding_bars, 0)} bar`, tone: '' },
      { label: 'K-Ratio', value: fmtNum(m.k_ratio, 3), tone: (m.k_ratio ?? 0) > 0 ? 'pos' : '' },
      { label: 'Ulcer', value: fmtNum(m.ulcer_index, 3), tone: '' },
      { label: 'Recovery Factor', value: fmtNum(m.recovery_factor, 3), tone: (m.recovery_factor ?? 0) > 0 ? 'pos' : '' },
      { label: 'Sharpe of Trades', value: fmtNum(m.sharpe_of_trades, 3), tone: (m.sharpe_of_trades ?? 0) > 0 ? 'pos' : '' },
    ];
  }

  const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'Mei', 'Jun', 'Jul', 'Agu', 'Sep', 'Okt', 'Nov', 'Des'];

  let heatmap: { year: number; months: (number | null)[]; total: number | null }[] = [];
  let maxAbs = 0.01;
  $: if (result) {
    heatmap = buildHeatmap(result);
    maxAbs = 0.01;
    for (const row of heatmap) {
      for (const v of row.months) if (v !== null) maxAbs = Math.max(maxAbs, Math.abs(v));
    }
  }

  function buildHeatmap(r: BacktestResult) {
    const byYear = new Map<number, { months: (number | null)[]; total: number | null }>();
    for (const mr of r.monthly_returns) {
      if (!byYear.has(mr.year)) byYear.set(mr.year, { months: Array(12).fill(null), total: null });
      const row = byYear.get(mr.year)!;
      if (mr.month >= 1 && mr.month <= 12) row.months[mr.month - 1] = mr.ret;
    }
    for (const yr of r.yearly_returns) {
      if (!byYear.has(yr.year)) byYear.set(yr.year, { months: Array(12).fill(null), total: null });
      byYear.get(yr.year)!.total = yr.ret;
    }
    return Array.from(byYear.entries())
      .map(([year, v]) => ({ year, months: v.months, total: v.total }))
      .sort((a, b) => a.year - b.year);
  }

  function cellStyle(ret: number | null): string {
    if (ret === null) return '';
    const strength = Math.min(Math.abs(ret) / maxAbs, 1);
    const alpha = 0.12 + 0.68 * strength;
    return ret >= 0
      ? `background: rgba(34,197,94,${alpha.toFixed(2)});`
      : `background: rgba(244,63,94,${alpha.toFixed(2)});`;
  }

  $: if (result && activeTab === 'trades' && result.trades.length === 0) {
    // tetap tampilkan tab kosong dengan pesan
  }
</script>

<div class="card results-card">
  <div class="tabs">
    <button class="tab" class:active={activeTab === 'summary'} on:click={() => (activeTab = 'summary')}>Ringkasan</button>
    {#if isPortfolio}
      <button class="tab" class:active={activeTab === 'symbols'} on:click={() => (activeTab = 'symbols')}>
        Per Simbol <span class="count">{symbolStats.length}</span>
      </button>
    {/if}
    <button class="tab" class:active={activeTab === 'trades'} on:click={() => (activeTab = 'trades')}>
      Trade <span class="count">{result?.trades.length ?? 0}</span>
    </button>
    <button class="tab" class:active={activeTab === 'orders'} on:click={() => (activeTab = 'orders')}>
      Order <span class="count">{result?.orders?.length ?? 0}</span>
    </button>
    <button class="tab" class:active={activeTab === 'monthly'} on:click={() => (activeTab = 'monthly')}>Bulanan</button>
    <button class="tab" class:active={activeTab === 'manifest'} on:click={() => (activeTab = 'manifest')}>Manifest</button>
    <button class="tab" class:active={activeTab === 'optimize'} on:click={() => (activeTab = 'optimize')}>Optimasi</button>
    <button class="tab" class:active={activeTab === 'walkforward'} on:click={() => (activeTab = 'walkforward')}>Walk-Fwd</button>
    <button class="tab" class:active={activeTab === 'montecarlo'} on:click={() => (activeTab = 'montecarlo')}>Monte Carlo</button>
    {#if result}
      <span class="badge green" style="margin-left:auto; margin-bottom:6px;">
        Run {result.manifest.id.slice(0, 10)}
      </span>
      <span class="export-links">
        <a class="export-link" href={`/api/runs/${result.manifest.id}/export?format=html`} title="Unduh laporan HTML mandiri">HTML</a>
        <a class="export-link" href={`/api/runs/${result.manifest.id}/export?format=pdf`} title="Unduh laporan PDF native">PDF</a>
        <a class="export-link" href={`/api/runs/${result.manifest.id}/export?format=csv`} title="CSV daftar trade">CSV Trade</a>
        <a class="export-link" href={`/api/runs/${result.manifest.id}/export?format=orders_csv`} title="CSV jejak order">CSV Order</a>
        <a class="export-link" href={`/api/runs/${result.manifest.id}/export?format=equity_csv`} title="CSV kurva ekuitas">CSV Equity</a>
        <a class="export-link" href={`/api/runs/${result.manifest.id}/export?format=json`} title="JSON lengkap">JSON</a>
      </span>
    {/if}
  </div>

  <div class="results-body">
    {#if activeTab === 'optimize' || activeTab === 'walkforward' || activeTab === 'montecarlo'}
      <RobustnessPanel tab={activeTab} {result} {basePayload} {strategyDesc} {strategyMode} {onApplyParams} />
    {:else if !result}
      <div class="empty-state">
        <strong>Belum ada hasil backtest.</strong><br />
        Atur strategi & biaya di kanan, lalu tekan <strong>Jalankan Backtest</strong> (Ctrl+Enter).<br />
        Hasil akan muncul di sini: KPI, kurva ekuitas, daftar trade, dan heatmap bulanan.
      </div>
    {:else if activeTab === 'summary'}
      <div class="kpi-grid">
        {#each kpis as k}
          <div class="kpi">
            <div class="k-label">{k.label}</div>
            <div class="k-value {k.tone}">{k.value}</div>
            {#if k.sub}<div class="k-sub">{k.sub}</div>{/if}
          </div>
        {/each}
      </div>
      {#if isPortfolio}
        <div class="section-label" style="margin-top:14px;">Ringkasan per Simbol</div>
        <div class="table-wrap">
          <table class="trades">
            <thead>
              <tr>
                <th class="left">Simbol</th>
                <th>Trade</th>
                <th>Win Rate</th>
                <th>Net PnL</th>
                <th>Profit Factor</th>
                <th>Expectancy</th>
                <th>Avg Holding</th>
                <th>Komisi</th>
              </tr>
            </thead>
            <tbody>
              {#each symbolStats as s (s.symbol)}
                <tr>
                  <td class="left"><span class="sym-code">{s.symbol}</span></td>
                  <td>{s.trades}</td>
                  <td>{fmtPctPlain(s.win_rate)}</td>
                  <td class={toneClass(s.net_pnl)}>{fmtIdr(s.net_pnl)}</td>
                  <td>{fmtNum(s.profit_factor, 2)}</td>
                  <td class={toneClass(s.expectancy)}>{fmtIdr(s.expectancy ?? 0)}</td>
                  <td>{fmtNum(s.avg_holding_bars ?? 0, 0)} bar</td>
                  <td class="muted">{fmtIdr(s.commission)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    {:else if activeTab === 'symbols'}
      {#if symbolStats.length === 0}
        <div class="empty-state">Tidak ada statistik per simbol untuk run ini.</div>
      {:else}
        <div class="table-wrap">
          <table class="trades">
            <thead>
              <tr>
                <th class="left">Simbol</th>
                <th>Bar</th>
                <th>Rentang</th>
                <th>Trade</th>
                <th>Menang</th>
                <th>Win Rate</th>
                <th>Net PnL</th>
                <th>Profit Factor</th>
                <th>Expectancy</th>
                <th>Avg Win</th>
                <th>Avg Loss</th>
                <th>Avg Holding</th>
                <th>Komisi</th>
              </tr>
            </thead>
            <tbody>
              {#each symbolStats as s (s.symbol)}
                <tr>
                  <td class="left"><span class="sym-code">{s.symbol}</span></td>
                  <td>{s.bars.toLocaleString('id-ID')}</td>
                  <td class="muted">{formatDateShort(s.start_ts)} – {formatDateShort(s.end_ts)}</td>
                  <td>{s.trades}</td>
                  <td>{s.wins}</td>
                  <td>{fmtPctPlain(s.win_rate)}</td>
                  <td class={toneClass(s.net_pnl)}>{fmtIdr(s.net_pnl)}</td>
                  <td>{fmtNum(s.profit_factor, 2)}</td>
                  <td class={toneClass(s.expectancy)}>{fmtIdr(s.expectancy ?? 0)}</td>
                  <td>{s.avg_win != null ? fmtIdr(s.avg_win) : '—'}</td>
                  <td>{s.avg_loss != null ? fmtIdr(s.avg_loss) : '—'}</td>
                  <td>{fmtNum(s.avg_holding_bars ?? 0, 0)} bar</td>
                  <td class="muted">{fmtIdr(s.commission)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    {:else if activeTab === 'trades'}
      {#if result.trades.length === 0}
        <div class="empty-state">Tidak ada trade yang dieksekusi pada periode ini.</div>
      {:else}
        {#if tradeSymbols.length > 0}
          <div style="display:flex; align-items:center; gap:8px; margin-bottom:8px;">
            <span class="muted" style="font-size:12px;">Filter simbol</span>
            <select bind:value={tradeSymbolFilter} style="width:auto; min-width:130px;">
              <option value="ALL">Semua ({result.trades.length})</option>
              {#each tradeSymbols as sym}
                <option value={sym}>{sym}</option>
              {/each}
            </select>
          </div>
        {/if}
        <div class="table-wrap">
          <table class="trades">
            <thead>
              <tr>
                <th>#</th>
                {#if isPortfolio}<th class="left">Simbol</th><th>Leg</th>{/if}
                <th class="left">Sisi</th>
                <th class="left">Entry</th>
                <th class="left">Exit</th>
                <th>Qty</th>
                <th>Harga Entry</th>
                {#if isPortfolio}<th>Avg Entry</th>{/if}
                <th>Harga Exit</th>
                <th>PnL</th>
                <th>PnL %</th>
                <th>Komisi</th>
                <th>Bar</th>
                <th class="left">Alasan</th>
              </tr>
            </thead>
            <tbody>
              {#each filteredTrades as tr (tr.id)}
                <tr
                  class:selected={tr.id === selectedTradeId}
                  on:click={() => onSelectTrade(tr)}
                  title="Klik untuk fokus ke chart"
                >
                  <td>{tr.id}</td>
                  {#if isPortfolio}
                    <td class="left"><span class="sym-code">{tr.symbol ?? '—'}</span></td>
                    <td title="Leg posisi (leg aktif / total leg saat exit)">{tradeLegMeta.get(tr.id)?.legLabel ?? '—'}</td>
                  {/if}
                  <td class="left">
                    <span class="badge {tr.side === 'long' ? 'green' : 'red'}">{tr.side === 'long' ? 'LONG' : 'SHORT'}</span>
                    {#if tr.exit_reason === 'end_of_data'}<span class="badge amber" style="margin-left:4px;">akhir data</span>{/if}
                    {#if (tradeLegMeta.get(tr.id)?.legCount ?? 1) > 1}<span class="badge blue" style="margin-left:4px;" title="Posisi multi-leg (ScaleIn/RawMulti)">multi-leg</span>{/if}
                  </td>
                  <td class="left">{formatDateShort(tr.entry_ts)}</td>
                  <td class="left">{formatDateShort(tr.exit_ts)}</td>
                  <td>{fmtNum(tr.qty, 0)}</td>
                  <td>{fmtNum(tr.entry_price, 0)}</td>
                  {#if isPortfolio}<td title="Rata-rata tertimbang qty semua leg posisi">{fmtNum(tradeLegMeta.get(tr.id)?.avgEntry ?? tr.entry_price, 0)}</td>{/if}
                  <td>{fmtNum(tr.exit_price, 0)}</td>
                  <td class={toneClass(tr.pnl)}>{fmtIdr(tr.pnl)}</td>
                  <td class={toneClass(tr.pnl_pct)}>{fmtPct(tr.pnl_pct)}</td>
                  <td class="muted">{fmtIdr(tr.commission)}</td>
                  <td>{tr.bars_held}</td>
                  <td class="left muted">{tr.exit_reason}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    {:else if activeTab === 'orders'}
      {#if !result?.orders || result.orders.length === 0}
        <p class="muted-note">Belum ada order pada run ini (run lama tidak menyimpan jejak order).</p>
      {:else}
        <div class="table-wrap">
          <table class="trades">
            <thead>
              <tr>
                <th>#</th>
                <th class="left">Simbol</th>
                <th class="left">Sisi</th>
                <th class="left">Tujuan</th>
                <th class="left">Tipe</th>
                <th class="left">Status</th>
                <th>Qty</th>
                <th>Terisi</th>
                <th>Limit</th>
                <th>Stop</th>
                <th>Avg Fill</th>
                <th>Fill</th>
                <th class="left">Alasan</th>
              </tr>
            </thead>
            <tbody>
              {#each result.orders as o (o.id)}
                <tr>
                  <td>{o.id}</td>
                  <td class="left">{o.symbol ?? '—'}</td>
                  <td class="left">{o.side}</td>
                  <td class="left">{o.purpose}</td>
                  <td class="left">{o.order_type}</td>
                  <td class="left">
                    <span class="badge" class:green={o.state === 'filled'} class:amber={o.state === 'partially_filled' || o.state === 'pending'} class:red={o.state === 'expired' || o.state === 'rejected' || o.state === 'cancelled'}>{o.state}</span>
                  </td>
                  <td>{fmtNum(o.qty, 0)}</td>
                  <td>{fmtNum(o.filled_qty, 0)}</td>
                  <td>{o.limit_price != null ? fmtNum(o.limit_price, 0) : '—'}</td>
                  <td>{o.stop_price != null ? fmtNum(o.stop_price, 0) : '—'}</td>
                  <td>{fmtNum(o.avg_fill_price, 2)}</td>
                  <td>{o.fills.length}</td>
                  <td class="left muted">{o.reason || '—'}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    {:else if activeTab === 'monthly'}
      <div style="overflow-x:auto;">
        <table class="heatmap">
          <thead>
            <tr>
              <th class="year">Tahun</th>
              {#each MONTHS as mn}<th>{mn}</th>{/each}
              <th>Total</th>
            </tr>
          </thead>
          <tbody>
            {#each heatmap as row}
              <tr>
                <td class="year">{row.year}</td>
                {#each row.months as v}
                  {#if v === null}
                    <td class="empty">·</td>
                  {:else}
                    <td class="cell" style={cellStyle(v)} title={`${row.year} ${fmtPct(v)}`}>{fmtPct(v, 1)}</td>
                  {/if}
                {/each}
                <td class="total {toneClass(row.total)}">{row.total === null ? '—' : fmtPct(row.total, 1)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {:else if activeTab === 'manifest'}
      <div class="manifest-grid">
        <div class="manifest-item"><div class="k">Run ID</div><div class="v mono">{result.manifest.id}</div></div>
        <div class="manifest-item"><div class="k">Dibuat</div><div class="v">{fmtDateTime(result.manifest.created_at)}</div></div>
        <div class="manifest-item"><div class="k">Engine / App</div><div class="v mono">{result.manifest.engine_version} / {result.manifest.app_version}</div></div>
        <div class="manifest-item"><div class="k">Simbol</div><div class="v">{result.manifest.symbol} · {result.manifest.instrument.exchange} · {result.manifest.instrument.currency}</div></div>
        <div class="manifest-item"><div class="k">Rentang Bar</div><div class="v">{formatDate(result.manifest.start_ts)} s.d. {formatDate(result.manifest.end_ts)} ({result.manifest.bars_count} bar)</div></div>
        <div class="manifest-item"><div class="k">Data</div><div class="v">{result.manifest.data_source || 'lokal'} · adjusted={String(result.manifest.adjusted)}</div></div>
        <div class="manifest-item"><div class="k">Hash Bar (SHA-256)</div><div class="v mono">{result.manifest.bars_hash.slice(0, 24)}…</div></div>
        <div class="manifest-item"><div class="k">Benchmark</div><div class="v">{result.manifest.benchmark_symbol || '—'} · {result.manifest.benchmark_hash ? result.manifest.benchmark_hash.slice(0, 12) + '…' : '—'}</div></div>
      </div>
      <pre class="json">{JSON.stringify(result.manifest, null, 2)}</pre>
    {/if}
  </div>
</div>