<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { createChart, ColorType, CrosshairMode, LineStyle } from 'lightweight-charts';
  import type { EquityPoint } from '../lib/types';

  export let curve: EquityPoint[] = [];

  let container: HTMLDivElement;
  let chart: any = null;
  let equitySeries: any = null;
  let benchSeries: any = null;
  let resizeObs: ResizeObserver | null = null;
  let lastCurve: EquityPoint[] | null = null;

  onMount(() => {
    chart = createChart(container, {
      width: container.clientWidth || 400,
      height: container.clientHeight || 150,
      layout: {
        background: { type: ColorType.Solid, color: '#0a1220' },
        textColor: '#8ea0b8',
        fontFamily: "'Inter', system-ui, sans-serif",
        fontSize: 10,
        attributionLogo: false,
      },
      grid: {
        vertLines: { color: 'rgba(30,44,67,0.25)' },
        horzLines: { color: 'rgba(30,44,67,0.4)' },
      },
      rightPriceScale: { borderColor: '#1e2c43', scaleMargins: { top: 0.12, bottom: 0.08 } },
      timeScale: { borderColor: '#1e2c43', rightOffset: 4, barSpacing: 5, timeVisible: false },
      crosshair: {
        mode: CrosshairMode.Normal,
        vertLine: { color: 'rgba(148,163,184,0.3)', labelBackgroundColor: '#1e293b' },
        horzLine: { color: 'rgba(148,163,184,0.3)', labelBackgroundColor: '#1e293b' },
      },
      handleScroll: { mouseWheel: true, pressedMouseMove: true },
      handleScale: { mouseWheel: true, pinch: true },
      localization: { locale: 'id-ID', priceFormatter: (p: number) => 'Rp ' + Math.round(p).toLocaleString('id-ID') },
    });

    equitySeries = chart.addAreaSeries({
      lineColor: '#38bdf8',
      topColor: 'rgba(56,189,248,0.32)',
      bottomColor: 'rgba(56,189,248,0.02)',
      lineWidth: 2,
      priceLineVisible: false,
      priceFormat: { type: 'custom', formatter: (p: number) => 'Rp ' + Math.round(p).toLocaleString('id-ID') },
    });
    benchSeries = chart.addLineSeries({
      color: '#94a3b8',
      lineWidth: 1,
      lineStyle: LineStyle.Dashed,
      priceLineVisible: false,
      lastValueVisible: false,
      crosshairMarkerVisible: false,
    });

    resizeObs = new ResizeObserver(() => {
      if (chart && container) {
        chart.applyOptions({ width: container.clientWidth, height: container.clientHeight });
      }
    });
    resizeObs.observe(container);
    if (curve.length) applyData();
    lastCurve = curve;
  });

  onDestroy(() => {
    resizeObs?.disconnect();
    if (chart) {
      chart.remove();
      chart = null;
    }
  });

  $: if (chart && curve !== lastCurve) {
    lastCurve = curve;
    applyData();
  }

  function applyData() {
    if (!equitySeries || !benchSeries) return;
    const eq: any[] = [];
    const bench: any[] = [];
    for (const p of curve) {
      const t = Math.floor(p.ts / 1000);
      if (Number.isFinite(p.equity)) eq.push({ time: t, value: p.equity });
      if (p.benchmark !== null && Number.isFinite(p.benchmark)) bench.push({ time: t, value: p.benchmark });
    }
    equitySeries.setData(eq);
    benchSeries.setData(bench);
    chart.timeScale().fitContent();
  }
</script>

<div class="mini-host" bind:this={container}></div>