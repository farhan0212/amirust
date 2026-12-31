<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { createChart, ColorType, CrosshairMode, LineStyle } from 'lightweight-charts';
  import type { Bar, IndicatorLine, Trade } from '../lib/types';

  export let bars: Bar[] = [];
  export let overlays: IndicatorLine[] = [];
  export let formulaLines: { name: string; points: { time: number; value: number }[] }[] = [];
  export let trades: Trade[] = [];
  export let selectedTradeId: number | null = null;
  export let chartHeight = 430;
  export let emptyMessage = 'Pilih simbol di kiri atau ambil data dari Yahoo.';

  let container: HTMLDivElement;
  let chart: any = null;
  let candleSeries: any = null;
  let volumeSeries: any = null;
  const lineSeries = new Map<string, any>();
  let resizeObs: ResizeObserver | null = null;

  let lastBars: Bar[] | null = null;
  let lastOverlays: IndicatorLine[] | null = null;
  let lastFormula: any[] | null = null;
  let lastTrades: Trade[] | null = null;
  let lastSelected: number | null | undefined = undefined;

  const FORMULA_COLORS = ['#f472b6', '#60a5fa', '#34d399', '#fbbf24', '#c084fc', '#fb7185', '#2dd4bf'];

  onMount(() => {
    chart = createChart(container, {
      width: container.clientWidth || 600,
      height: container.clientHeight || 420,
      layout: {
        background: { type: ColorType.Solid, color: '#0a1220' },
        textColor: '#8ea0b8',
        fontFamily: "'Inter', system-ui, -apple-system, sans-serif",
        fontSize: 11,
        attributionLogo: false,
      },
      grid: {
        vertLines: { color: 'rgba(30,44,67,0.35)' },
        horzLines: { color: 'rgba(30,44,67,0.45)' },
      },
      rightPriceScale: {
        borderColor: '#1e2c43',
        scaleMargins: { top: 0.09, bottom: 0.26 },
      },
      timeScale: {
        borderColor: '#1e2c43',
        rightOffset: 6,
        barSpacing: 7,
        minBarSpacing: 0.3,
        timeVisible: false,
      },
      crosshair: {
        mode: CrosshairMode.Normal,
        vertLine: { color: 'rgba(148,163,184,0.35)', labelBackgroundColor: '#1e293b' },
        horzLine: { color: 'rgba(148,163,184,0.35)', labelBackgroundColor: '#1e293b' },
      },
      handleScroll: { mouseWheel: true, pressedMouseMove: true },
      handleScale: { mouseWheel: true, pinch: true },
      localization: { locale: 'id-ID' },
    });

    candleSeries = chart.addCandlestickSeries({
      upColor: '#22c55e',
      downColor: '#ef4444',
      borderUpColor: '#22c55e',
      borderDownColor: '#ef4444',
      wickUpColor: '#22c55e',
      wickDownColor: '#ef4444',
      priceFormat: { type: 'price', precision: 0, minMove: 1 },
      priceLineVisible: false,
    });

    volumeSeries = chart.addHistogramSeries({
      priceScaleId: 'volume',
      priceFormat: { type: 'volume' },
      color: 'rgba(51,65,85,0.6)',
      priceLineVisible: false,
      lastValueVisible: false,
    });
    chart.priceScale('volume').applyOptions({ scaleMargins: { top: 0.8, bottom: 0 } });

    resizeObs = new ResizeObserver(() => {
      if (chart && container) {
        chart.applyOptions({ width: container.clientWidth, height: container.clientHeight });
      }
    });
    resizeObs.observe(container);

    // sinkronisasi awal jika props sudah terisi sebelum mount
    if (bars.length) applyBars();
    if (overlays.length) applyLines();
    applyMarkers();
    lastBars = bars;
    lastOverlays = overlays;
    lastFormula = formulaLines;
    lastTrades = trades;
    lastSelected = selectedTradeId;
  });

  onDestroy(() => {
    resizeObs?.disconnect();
    if (chart) {
      chart.remove();
      chart = null;
    }
  });

  $: if (chart && bars !== lastBars) {
    lastBars = bars;
    applyBars();
  }
  $: if (chart && overlays !== lastOverlays) {
    lastOverlays = overlays;
    applyLines();
  }
  $: if (chart && formulaLines !== lastFormula) {
    lastFormula = formulaLines;
    applyFormulaLines();
  }
  $: if (chart && (trades !== lastTrades || selectedTradeId !== lastSelected)) {
    lastTrades = trades;
    lastSelected = selectedTradeId;
    applyMarkers();
  }

  function applyBars() {
    if (!candleSeries || !volumeSeries) return;
    const candles: any[] = [];
    const vols: any[] = [];
    for (const b of bars) {
      const t = Math.floor(b.ts / 1000);
      candles.push({ time: t, open: b.open, high: b.high, low: b.low, close: b.close });
      vols.push({
        time: t,
        value: b.volume,
        color: b.close >= b.open ? 'rgba(34,197,94,0.32)' : 'rgba(244,63,94,0.32)',
      });
    }
    candleSeries.setData(candles);
    volumeSeries.setData(vols);
    chart.timeScale().resetTimeScale();
  }

  function applyLines() {
    const desired = new Map<string, { color: string; style?: number; data: any[] }>();
    for (const o of overlays) {
      if (!o.values || o.values.length === 0) continue;
      if (bars.length && o.values.length !== bars.length) continue;
      const data: any[] = [];
      for (let i = 0; i < o.values.length && i < bars.length; i++) {
        const v = o.values[i];
        if (v !== null && Number.isFinite(v)) {
          data.push({ time: Math.floor(bars[i].ts / 1000), value: v });
        }
      }
      const isBand = o.key.startsWith('bb_upper') || o.key.startsWith('bb_lower');
      desired.set('ind:' + o.key, {
        color: o.color || '#94a3b8',
        style: isBand ? LineStyle.Dashed : LineStyle.Solid,
        data,
      });
    }
    syncLineMap(desired, (k) => k.startsWith('ind:'));
  }

  function applyFormulaLines() {
    const desired = new Map<string, { color: string; style?: number; data: any[] }>();
    formulaLines.forEach((fl, idx) => {
      desired.set('formula:' + fl.name, {
        color: FORMULA_COLORS[idx % FORMULA_COLORS.length],
        style: LineStyle.Solid,
        data: fl.points,
      });
    });
    syncLineMap(desired, (k) => k.startsWith('formula:'));
  }

  function syncLineMap(
    desired: Map<string, { color: string; style?: number; data: any[] }>,
    owns: (key: string) => boolean,
  ) {
    if (!chart) return;
    for (const [key, series] of Array.from(lineSeries.entries())) {
      if (owns(key) && !desired.has(key)) {
        try {
          chart.removeSeries(series);
        } catch {
          /* ignore */
        }
        lineSeries.delete(key);
      }
    }
    for (const [key, spec] of desired.entries()) {
      let series = lineSeries.get(key);
      if (!series) {
        series = chart.addLineSeries({
          color: spec.color,
          lineWidth: 2,
          lineStyle: spec.style ?? LineStyle.Solid,
          priceLineVisible: false,
          lastValueVisible: false,
          crosshairMarkerVisible: false,
        });
        lineSeries.set(key, series);
      } else {
        series.applyOptions({ color: spec.color, lineStyle: spec.style ?? LineStyle.Solid });
      }
      series.setData(spec.data);
    }
  }

  function applyMarkers() {
    if (!candleSeries) return;
    if (!trades || trades.length === 0) {
      candleSeries.setMarkers([]);
      return;
    }
    const markers: any[] = [];
    for (const tr of trades) {
      const isLong = tr.side === 'long';
      const selected = tr.id === selectedTradeId;
      const entryColor = selected ? '#fbbf24' : isLong ? '#22c55e' : '#f43f5e';
      const exitColor = selected ? '#fbbf24' : isLong ? '#fb7185' : '#34d399';
      markers.push({
        time: Math.floor(tr.entry_ts / 1000),
        position: isLong ? 'belowBar' : 'aboveBar',
        color: entryColor,
        shape: isLong ? 'arrowUp' : 'arrowDown',
        text: selected ? `★ ${isLong ? 'B' : 'S'}` : isLong ? 'B' : 'S',
      });
      markers.push({
        time: Math.floor(tr.exit_ts / 1000),
        position: isLong ? 'aboveBar' : 'belowBar',
        color: exitColor,
        shape: isLong ? 'arrowDown' : 'arrowUp',
        text: `${tr.pnl >= 0 ? '+' : ''}${(tr.pnl_pct * 100).toFixed(1)}%`,
      });
    }
    markers.sort((a, b) => a.time - b.time);
    candleSeries.setMarkers(markers);
  }

  /** Fokus ke trade: geser visible range ke sekitar tanggal entry. */
  export function focusTrade(trade: Trade) {
    if (!chart || !bars.length) return;
    const target = trade.entry_ts;
    let idx = bars.findIndex((b) => b.ts >= target);
    if (idx < 0) idx = bars.length - 1;
    const fromIdx = Math.max(0, idx - 45);
    const toIdx = Math.min(bars.length - 1, idx + 70);
    const from = Math.floor(bars[fromIdx].ts / 1000);
    const to = Math.floor(bars[toIdx].ts / 1000);
    try {
      chart.timeScale().setVisibleRange({ from, to });
    } catch {
      /* abaikan jika di luar jangkauan */
    }
  }

  export function resetZoom() {
    if (chart) chart.timeScale().fitContent();
  }
</script>

<div class="chart-host" style="height: {chartHeight}px">
  <div bind:this={container} style="position:absolute;inset:0;"></div>
  {#if !bars.length}
    <div class="chart-empty">{emptyMessage}</div>
  {/if}
</div>