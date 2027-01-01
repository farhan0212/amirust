//! Ekspor laporan backtest mandiri: HTML (tanpa dependensi eksternal),
//! CSV daftar trade, CSV kurva ekuitas, dan JSON lengkap.

mod pdf;
pub use pdf::report_pdf;

use ab_core::time;
use ab_engine::metrics::Metrics;
use ab_engine::{BacktestResult, EquityPoint};

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn group_thousands(int_part: &str) -> String {
    let digits: Vec<char> = int_part.chars().collect();
    let mut out = String::new();
    for (i, c) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(*c);
    }
    out
}

fn fmt_num(v: f64, digits: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let abs = v.abs();
    let s = format!("{abs:.digits$}");
    let (int_part, frac_part) = match s.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (s.as_str(), None),
    };
    match frac_part {
        Some(f) if digits > 0 => format!("{sign}{},{}", group_thousands(int_part), f),
        _ => format!("{sign}{}", group_thousands(int_part)),
    }
}

fn fmt_idr(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    format!("{sign}Rp {}", group_thousands(&format!("{:.0}", v.abs())))
}

fn fmt_pct(v: f64, digits: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let sign = if v > 0.0 { "+" } else { "" };
    format!("{sign}{}%", fmt_num(v * 100.0, digits))
}

fn fmt_pct_plain(v: f64, digits: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    format!("{}%", fmt_num(v * 100.0, digits))
}

fn fmt_opt_pct(v: Option<f64>, digits: usize) -> String {
    match v {
        Some(x) => fmt_pct(x, digits),
        None => "—".into(),
    }
}

fn fmt_opt_num(v: Option<f64>, digits: usize) -> String {
    match v {
        Some(x) => fmt_num(x, digits),
        None => "—".into(),
    }
}

fn tone_class(v: f64) -> &'static str {
    if !v.is_finite() || v == 0.0 {
        "muted"
    } else if v > 0.0 {
        "pos"
    } else {
        "neg"
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn svg_equity(curve: &[EquityPoint], width: f64, height: f64) -> String {
    if curve.is_empty() {
        return String::new();
    }
    let pad_l = 8.0;
    let pad_r = 8.0;
    let pad_t = 12.0;
    let pad_b = 18.0;
    let w = width - pad_l - pad_r;
    let h = height - pad_t - pad_b;
    let n = curve.len();

    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    for p in curve {
        if p.equity.is_finite() {
            ymin = ymin.min(p.equity);
            ymax = ymax.max(p.equity);
        }
        if let Some(b) = p.benchmark {
            if b.is_finite() {
                ymin = ymin.min(b);
                ymax = ymax.max(b);
            }
        }
    }
    if !ymin.is_finite() || !ymax.is_finite() {
        return String::new();
    }
    if (ymax - ymin).abs() < 1e-9 {
        ymin -= 1.0;
        ymax += 1.0;
    }
    let x_of = |i: usize| -> f64 {
        if n <= 1 {
            pad_l
        } else {
            pad_l + (i as f64 / (n - 1) as f64) * w
        }
    };
    let y_of = |v: f64| -> f64 { pad_t + (1.0 - (v - ymin) / (ymax - ymin)) * h };

    let mut eq_pts = String::new();
    let mut bench_pts = String::new();
    for (i, p) in curve.iter().enumerate() {
        if p.equity.is_finite() {
            eq_pts.push_str(&format!("{:.1},{:.1} ", x_of(i), y_of(p.equity)));
        }
        if let Some(b) = p.benchmark {
            if b.is_finite() {
                bench_pts.push_str(&format!("{:.1},{:.1} ", x_of(i), y_of(b)));
            }
        }
    }
    let first = x_of(0);
    let last = x_of(n - 1);
    let bottom = pad_t + h;
    let area = format!(
        "M {:.1} {:.1} L {} L {:.1} {:.1} Z",
        first, bottom, eq_pts.trim(), last, bottom
    );

    let mut grid = String::new();
    for k in 0..=4 {
        let y = pad_t + h * k as f64 / 4.0;
        let val = ymax - (ymax - ymin) * k as f64 / 4.0;
        grid.push_str(&format!(
            "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#e2e8f0\" stroke-width=\"1\"/>",
            pad_l, y, width - pad_r, y
        ));
        grid.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"9\" fill=\"#64748b\" text-anchor=\"end\">{}</text>",
            width - pad_r - 2.0,
            y - 2.0,
            esc(&fmt_num(val, 0))
        ));
    }
    let start_lbl = esc(&time::format_date(curve[0].ts));
    let end_lbl = esc(&time::format_date(curve[n - 1].ts));
    let bench = if bench_pts.trim().is_empty() {
        String::new()
    } else {
        format!(
            "<polyline fill=\"none\" stroke=\"#94a3b8\" stroke-width=\"1.4\" stroke-dasharray=\"5 4\" points=\"{}\"/>",
            bench_pts.trim()
        )
    };
    format!(
        "<svg viewBox=\"0 0 {width} {height}\" width=\"100%\" height=\"{height}\" preserveAspectRatio=\"none\" role=\"img\" aria-label=\"Kurva ekuitas\">\
         <defs><linearGradient id=\"eqfill\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0%\" stop-color=\"#0ea5e9\" stop-opacity=\"0.28\"/><stop offset=\"100%\" stop-color=\"#0ea5e9\" stop-opacity=\"0.02\"/></linearGradient></defs>\
         {grid}\
         <path d=\"{area}\" fill=\"url(#eqfill)\"/>\
         <polyline fill=\"none\" stroke=\"#0284c7\" stroke-width=\"2\" points=\"{eq}\"/>\
         {bench}\
         <text x=\"{pad_l}\" y=\"{ylbl}\" font-size=\"10\" fill=\"#475569\">{start_lbl}</text>\
         <text x=\"{xr}\" y=\"{ylbl}\" font-size=\"10\" fill=\"#475569\" text-anchor=\"end\">{end_lbl}</text>\
         </svg>",
        width = width,
        height = height,
        grid = grid,
        area = area,
        eq = eq_pts.trim(),
        bench = bench,
        pad_l = pad_l,
        ylbl = height - 4.0,
        start_lbl = start_lbl,
        xr = width - pad_r,
        end_lbl = end_lbl,
    )
}

fn svg_drawdown(curve: &[EquityPoint], width: f64, height: f64) -> String {
    if curve.is_empty() {
        return String::new();
    }
    let pad_l = 8.0;
    let pad_r = 8.0;
    let pad_t = 10.0;
    let pad_b = 8.0;
    let w = width - pad_l - pad_r;
    let h = height - pad_t - pad_b;
    let n = curve.len();
    let mut worst = 0.0f64;
    for p in curve {
        if p.drawdown.is_finite() {
            worst = worst.min(p.drawdown);
        }
    }
    if worst >= -1e-9 {
        return format!(
            "<svg viewBox=\"0 0 {width} {height}\" width=\"100%\" height=\"{height}\"><text x=\"{cx}\" y=\"{cy}\" font-size=\"11\" fill=\"#64748b\" text-anchor=\"middle\">Tidak ada drawdown</text></svg>",
            width = width,
            height = height,
            cx = width / 2.0,
            cy = height / 2.0 + 4.0
        );
    }
    let x_of = |i: usize| -> f64 {
        if n <= 1 {
            pad_l
        } else {
            pad_l + (i as f64 / (n - 1) as f64) * w
        }
    };
    let y_of = |dd: f64| -> f64 { pad_t + (dd / worst) * h };
    let mut pts = String::new();
    for (i, p) in curve.iter().enumerate() {
        if p.drawdown.is_finite() {
            pts.push_str(&format!("{:.1},{:.1} ", x_of(i), y_of(p.drawdown)));
        }
    }
    let top = pad_t;
    let area = format!(
        "M {:.1} {:.1} L {} L {:.1} {:.1} Z",
        x_of(0),
        top,
        pts.trim(),
        x_of(n - 1),
        top
    );
    format!(
        "<svg viewBox=\"0 0 {width} {height}\" width=\"100%\" height=\"{height}\" preserveAspectRatio=\"none\" role=\"img\" aria-label=\"Kurva drawdown\">\
         <line x1=\"{pad_l}\" y1=\"{top}\" x2=\"{xr}\" y2=\"{top}\" stroke=\"#e2e8f0\" stroke-width=\"1\"/>\
         <path d=\"{area}\" fill=\"#fecdd3\"/>\
         <polyline fill=\"none\" stroke=\"#e11d48\" stroke-width=\"1.6\" points=\"{pts}\"/>\
         <text x=\"{pad_l}\" y=\"{height_minus}\" font-size=\"10\" fill=\"#be123c\">{worst}</text>\
         </svg>",
        width = width,
        height = height,
        pad_l = pad_l,
        top = top,
        xr = width - pad_r,
        area = area,
        pts = pts.trim(),
        height_minus = height - 2.0,
        worst = esc(&format!("{}", fmt_pct_plain(worst, 2))),
    )
}

fn monthly_table(result: &BacktestResult) -> String {
    use std::collections::BTreeMap;
    let mut years: BTreeMap<i64, [Option<f64>; 12]> = BTreeMap::new();
    let mut totals: BTreeMap<i64, f64> = BTreeMap::new();
    for mr in &result.monthly_returns {
        if (1..=12).contains(&mr.month) {
            years
                .entry(mr.year)
                .or_insert([None; 12])[(mr.month - 1) as usize] = Some(mr.ret);
        }
    }
    for yr in &result.yearly_returns {
        totals.insert(yr.year, yr.ret);
    }
    for y in totals.keys() {
        years.entry(*y).or_insert([None; 12]);
    }
    let months = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"];
    let mut html = String::from(
        "<table class=\"heat\"><thead><tr><th>Tahun</th><th>Jan</th><th>Feb</th><th>Mar</th><th>Apr</th><th>Mei</th><th>Jun</th><th>Jul</th><th>Agu</th><th>Sep</th><th>Okt</th><th>Nov</th><th>Des</th><th>Total</th></tr></thead><tbody>",
    );
    let _ = months;
    for (year, arr) in &years {
        html.push_str(&format!("<tr><td class=\"year\">{year}</td>"));
        for v in arr.iter() {
            match v {
                Some(r) => {
                    let a = (r.abs() * 3.0).min(1.0).max(0.08);
                    let bg = if *r >= 0.0 {
                        format!("rgba(16,185,129,{:.2})", 0.12 + 0.55 * a)
                    } else {
                        format!("rgba(244,63,94,{:.2})", 0.12 + 0.55 * a)
                    };
                    html.push_str(&format!(
                        "<td style=\"background:{bg}\">{}</td>",
                        esc(&fmt_pct(*r, 1))
                    ));
                }
                None => html.push_str("<td class=\"empty\">·</td>"),
            }
        }
        match totals.get(year) {
            Some(t) => html.push_str(&format!(
                "<td class=\"total {}\">{}</td>",
                tone_class(*t),
                esc(&fmt_pct(*t, 1))
            )),
            None => html.push_str("<td class=\"total\">—</td>"),
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table>");
    html
}

fn kpi_card(label: &str, value: &str, sub: &str, tone: &str) -> String {
    format!(
        "<div class=\"kpi\"><div class=\"k-label\">{}</div><div class=\"k-value {}\">{}</div><div class=\"k-sub\">{}</div></div>",
        esc(label),
        tone,
        esc(value),
        esc(sub)
    )
}

fn kpi_cards(m: &Metrics, result: &BacktestResult) -> String {
    let mut out = String::new();
    out.push_str(&kpi_card("Total Return", &fmt_pct(m.total_return, 2), &format!("Akhir {}", fmt_idr(m.final_equity)), tone_class(m.total_return)));
    out.push_str(&kpi_card("CAGR", &fmt_pct(m.cagr, 2), &format!("Awal {}", fmt_idr(m.initial_equity)), tone_class(m.cagr)));
    out.push_str(&kpi_card("Max Drawdown", &fmt_pct_plain(m.max_drawdown, 2), &format!("{} bar", m.max_drawdown_duration_bars), "neg"));
    let sharpe_tone = if m.sharpe.unwrap_or(0.0) > 1.0 { "pos" } else { "" };
    out.push_str(&kpi_card("Sharpe", &fmt_opt_num(m.sharpe, 2), "harian × √252", sharpe_tone));
    out.push_str(&kpi_card("Sortino", &fmt_opt_num(m.sortino, 2), "downside deviasi", ""));
    out.push_str(&kpi_card("Calmar", &fmt_opt_num(m.calmar, 2), "CAGR / max DD", ""));
    out.push_str(&kpi_card("Volatilitas", &fmt_pct_plain(m.volatility, 2), "tahunan", ""));
    out.push_str(&kpi_card("Win Rate", &fmt_pct_plain(m.win_rate, 2), &format!("{} trade", m.trades), if m.win_rate >= 0.5 { "pos" } else { "" }));
    out.push_str(&kpi_card("Profit Factor", &fmt_opt_num(m.profit_factor, 2), "gross profit / loss", if m.profit_factor.unwrap_or(0.0) > 1.0 { "pos" } else { "" }));
    out.push_str(&kpi_card("Expectancy", &fmt_idr(m.expectancy), "per trade", tone_class(m.expectancy)));
    out.push_str(&kpi_card("Exposure", &fmt_pct_plain(m.exposure, 2), "waktu di pasar", ""));
    out.push_str(&kpi_card("Turnover", &format!("{}x", fmt_num(m.turnover, 2)), "notional / ekuitas", ""));
    out.push_str(&kpi_card("Alpha (thn)", &fmt_opt_pct(m.alpha, 2), "vs benchmark", tone_class(m.alpha.unwrap_or(0.0))));
    out.push_str(&kpi_card("Beta", &fmt_opt_num(m.beta, 2), "", ""));
    out.push_str(&kpi_card("Korelasi", &fmt_opt_num(m.correlation, 2), "", ""));
    let bench_label = result.manifest.benchmark_symbol.as_deref().unwrap_or("—");
    out.push_str(&kpi_card("Benchmark", &fmt_opt_pct(m.benchmark_return, 2), bench_label, tone_class(m.benchmark_return.unwrap_or(0.0))));
    out.push_str(&kpi_card("Komisi Total", &fmt_idr(m.total_commission), &format!("{} trade", m.trades), "neg"));
    out.push_str(&kpi_card("Slippage Total", &fmt_idr(m.total_slippage), "", "neg"));
    out.push_str(&kpi_card("Avg Win", &fmt_idr(m.avg_win.unwrap_or(0.0)), "", "pos"));
    out.push_str(&kpi_card("Avg Loss", &fmt_idr(m.avg_loss.unwrap_or(0.0)), "", "neg"));
    out.push_str(&kpi_card("Holding Rata-rata", &format!("{} bar", fmt_num(m.avg_holding_bars, 0)), "", ""));
    out
}

fn orders_table(result: &BacktestResult) -> String {
    if result.orders.is_empty() {
        return String::new();
    }
    let has_symbol = result.orders.iter().any(|o| o.symbol.is_some());
    let mut html = String::from("<h2>Order &amp; Fill</h2><div class=\"table-wrap\"><table class=\"trades\"><thead><tr><th>#</th>");
    if has_symbol {
        html.push_str("<th>Simbol</th>");
    }
    html.push_str(
        "<th>Sisi</th><th>Tujuan</th><th>Tipe</th><th>Status</th><th class=\"num\">Qty</th><th class=\"num\">Terisi</th><th class=\"num\">Harga Limit</th><th class=\"num\">Harga Stop</th><th class=\"num\">Avg Fill</th><th>Alasan</th></tr></thead><tbody>",
    );
    for o in &result.orders {
        let opt_num = |v: Option<f64>| v.map(|x| fmt_num(x, 2)).unwrap_or_else(|| "—".into());
        html.push_str(&format!("<tr><td>{}</td>", o.id));
        if has_symbol {
            html.push_str(&format!("<td>{}</td>", esc(o.symbol.as_deref().unwrap_or("—"))));
        }
        html.push_str(&format!(
            "<td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td>{}</td></tr>",
            esc(&o.side),
            esc(&o.purpose),
            esc(o.order_type.as_str()),
            esc(o.state.as_str()),
            esc(&fmt_num(o.qty, 0)),
            esc(&fmt_num(o.filled_qty, 0)),
            esc(&opt_num(o.limit_price)),
            esc(&opt_num(o.stop_price)),
            esc(&fmt_num(o.avg_fill_price, 2)),
            esc(&o.reason),
        ));
    }
    html.push_str("</tbody></table></div>");
    html
}

fn trades_table(result: &BacktestResult) -> String {
    if result.trades.is_empty() {
        return "<p class=\"muted-note\">Tidak ada trade pada periode ini.</p>".into();
    }
    let has_symbol = result.trades.iter().any(|t| t.symbol.is_some());
    let mut html = String::from("<table class=\"trades\"><thead><tr><th>#</th>");
    if has_symbol {
        html.push_str("<th>Simbol</th><th>Leg</th>");
    }
    html.push_str(
        "<th>Sisi</th><th>Entry</th><th>Exit</th><th class=\"num\">Qty</th><th class=\"num\">Harga Entry</th><th class=\"num\">Harga Entry Avg</th><th class=\"num\">Harga Exit</th><th class=\"num\">PnL</th><th class=\"num\">PnL %</th><th class=\"num\">Komisi</th><th class=\"num\">Bar</th><th>Alasan Exit</th></tr></thead><tbody>",
    );
    for t in &result.trades {
        html.push_str(&format!("<tr><td>{}</td>", t.id));
        if has_symbol {
            let leg = match (t.leg_index, t.leg_count) {
                (Some(i), Some(n)) if n > 1 => format!("{i}/{n}"),
                _ => "—".to_string(),
            };
            html.push_str(&format!(
                "<td>{}</td><td>{}</td>",
                esc(t.symbol.as_deref().unwrap_or("—")),
                esc(&leg)
            ));
        }
        let avg_entry = match t.avg_entry_price {
            Some(v) if v.is_finite() => fmt_num(v, 0),
            _ => "—".to_string(),
        };
        html.push_str(&format!(
            "<td><span class=\"badge {}\">{}</span></td><td>{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num {}\">{}</td><td class=\"num {}\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td>{}</td></tr>",
            if t.side == "long" { "long" } else { "short" },
            esc(&t.side.to_uppercase()),
            esc(&time::format_date(t.entry_ts)),
            esc(&time::format_date(t.exit_ts)),
            esc(&fmt_num(t.qty, 0)),
            esc(&fmt_num(t.entry_price, 0)),
            esc(&avg_entry),
            esc(&fmt_num(t.exit_price, 0)),
            tone_class(t.pnl),
            esc(&fmt_idr(t.pnl)),
            tone_class(t.pnl_pct),
            esc(&fmt_pct(t.pnl_pct, 2)),
            esc(&fmt_idr(t.commission)),
            t.bars_held,
            esc(&t.exit_reason),
        ));
    }
    html.push_str("</tbody></table>");
    html
}

fn symbol_stats_table(result: &BacktestResult) -> String {
    if result.symbol_stats.is_empty() {
        return String::new();
    }
    let mut html = String::from(
        "<table class=\"trades\"><thead><tr><th>Simbol</th><th class=\"num\">Bar</th><th class=\"num\">Trade</th><th class=\"num\">Menang</th><th class=\"num\">Win Rate</th><th class=\"num\">Net PnL</th><th class=\"num\">Profit Factor</th><th class=\"num\">Expectancy</th><th class=\"num\">Avg Win</th><th class=\"num\">Avg Loss</th><th class=\"num\">Avg Holding</th><th class=\"num\">Komisi</th></tr></thead><tbody>",
    );
    for s in &result.symbol_stats {
        html.push_str(&format!(
            "<tr><td><strong>{}</strong></td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num {}\">{}</td><td class=\"num\">{}</td><td class=\"num {}\">{}</td><td class=\"num pos\">{}</td><td class=\"num neg\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
            esc(&s.symbol),
            s.bars,
            s.trades,
            s.wins,
            esc(&fmt_pct_plain(s.win_rate, 2)),
            tone_class(s.net_pnl),
            esc(&fmt_idr(s.net_pnl)),
            esc(&fmt_opt_num(s.profit_factor, 2)),
            tone_class(s.expectancy),
            esc(&fmt_idr(s.expectancy)),
            esc(&fmt_idr(s.avg_win.unwrap_or(0.0))),
            esc(&fmt_idr(s.avg_loss.unwrap_or(0.0))),
            esc(&fmt_num(s.avg_holding_bars, 0)),
            esc(&fmt_idr(s.commission)),
        ));
    }
    html.push_str("</tbody></table>");
    html
}

/// Laporan HTML mandiri (inline CSS + SVG, tanpa JS/aset eksternal).
pub fn report_html(result: &BacktestResult) -> String {
    let m = &result.metrics;
    let man = &result.manifest;
    let strategy_label = match &man.strategy {
        ab_core::StrategySelection::Builtin { name, .. } => name.clone(),
        ab_core::StrategySelection::Formula { .. } => "formula".to_string(),
    };
    let strategy_json = serde_json::to_string_pretty(&man.strategy).unwrap_or_default();
    let manifest_json = serde_json::to_string_pretty(man).unwrap_or_default();
    let date_range = format!(
        "{} s.d. {}",
        time::format_date(man.start_ts),
        time::format_date(man.end_ts)
    );
    let equity_svg = svg_equity(&result.equity_curve, 1000.0, 260.0);
    let dd_svg = svg_drawdown(&result.equity_curve, 1000.0, 110.0);
    let monthly = monthly_table(result);
    let trades = trades_table(result);
    let orders = orders_table(result);
    let custom_section = if result.custom_metrics.is_empty() {
        String::new()
    } else {
        let mut rows = String::new();
        for (k, v) in &result.custom_metrics {
            rows.push_str(&format!(
                "<tr><td>{}</td><td class=\"num\">{}</td></tr>",
                esc(k),
                esc(&format!("{v:.6}"))
            ));
        }
        format!(
            "<h2>Metrik Kustom</h2>\n<section class=\"card\"><table><thead><tr><th>Nama</th><th class=\"num\">Nilai</th></tr></thead><tbody>{rows}</tbody></table></section>\n\n"
        )
    };
    let symbol_section = if result.symbol_stats.is_empty() {
        String::new()
    } else {
        format!(
            "<h2>Statistik per Simbol</h2>\n<section class=\"card\"><div class=\"table-wrap\">{}</div></section>\n\n",
            symbol_stats_table(result)
        )
    };

    let mut yearly_rows = String::new();
    for yr in &result.yearly_returns {
        yearly_rows.push_str(&format!(
            "<tr><td>{}</td><td class=\"{}\">{}</td></tr>",
            yr.year,
            tone_class(yr.ret),
            esc(&fmt_pct(yr.ret, 2))
        ));
    }
    if yearly_rows.is_empty() {
        yearly_rows.push_str("<tr><td colspan=\"2\">—</td></tr>");
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="id">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>AmiRust Report — {symbol} — {run_id}</title>
<style>
:root {{ color-scheme: light; }}
* {{ box-sizing: border-box; }}
body {{ margin: 0; padding: 28px 20px 48px; background: #f1f5f9; color: #0f172a; font-family: 'Inter', 'Segoe UI', system-ui, -apple-system, sans-serif; font-size: 13px; line-height: 1.45; }}
.wrap {{ max-width: 1080px; margin: 0 auto; }}
header {{ display: flex; flex-wrap: wrap; justify-content: space-between; gap: 12px; align-items: flex-end; margin-bottom: 18px; }}
h1 {{ margin: 0 0 4px; font-size: 24px; letter-spacing: -0.02em; }}
h2 {{ font-size: 15px; margin: 26px 0 10px; letter-spacing: 0.01em; text-transform: uppercase; color: #334155; }}
.sub {{ color: #475569; font-size: 12.5px; }}
.pill {{ display: inline-block; padding: 4px 10px; border-radius: 999px; background: #e0f2fe; color: #075985; font-weight: 600; font-size: 11.5px; margin-right: 6px; }}
.card {{ background: #ffffff; border: 1px solid #e2e8f0; border-radius: 14px; padding: 16px 18px; box-shadow: 0 1px 2px rgba(15,23,42,0.04); }}
.kpi-grid {{ display: grid; grid-template-columns: repeat(auto-fill, minmax(148px, 1fr)); gap: 8px; }}
.kpi {{ background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 10px; padding: 10px 12px; }}
.k-label {{ font-size: 10.5px; text-transform: uppercase; letter-spacing: 0.05em; color: #64748b; }}
.k-value {{ font-size: 17px; font-weight: 700; margin-top: 2px; font-variant-numeric: tabular-nums; }}
.k-sub {{ font-size: 10.5px; color: #64748b; margin-top: 2px; }}
.pos {{ color: #047857; }}
.neg {{ color: #be123c; }}
.muted {{ color: #64748b; }}
.chart {{ margin-top: 6px; }}
.legend {{ display: flex; gap: 16px; font-size: 11px; color: #475569; margin-top: 4px; }}
.swatch {{ display: inline-block; width: 14px; height: 3px; vertical-align: middle; margin-right: 5px; border-radius: 2px; }}
table {{ width: 100%; border-collapse: collapse; font-size: 12px; }}
th, td {{ padding: 6px 8px; border-bottom: 1px solid #e2e8f0; text-align: left; white-space: nowrap; }}
th {{ font-size: 10.5px; text-transform: uppercase; letter-spacing: 0.04em; color: #64748b; background: #f8fafc; position: sticky; top: 0; }}
.num {{ text-align: right; font-variant-numeric: tabular-nums; }}
.table-wrap {{ overflow-x: auto; max-height: 520px; overflow-y: auto; border: 1px solid #e2e8f0; border-radius: 10px; }}
.badge {{ display: inline-block; padding: 2px 7px; border-radius: 999px; font-size: 10.5px; font-weight: 700; }}
.badge.long {{ background: #d1fae5; color: #065f46; }}
.badge.short {{ background: #ffe4e6; color: #9f1239; }}
.heat td, .heat th {{ text-align: right; padding: 5px 6px; font-variant-numeric: tabular-nums; }}
.heat td.year, .heat th:first-child {{ text-align: left; font-weight: 600; }}
.heat td.empty {{ color: #94a3b8; text-align: center; }}
.heat td.total {{ font-weight: 600; background: #f8fafc; }}
.two-col {{ display: grid; grid-template-columns: minmax(0, 1fr) minmax(220px, 300px); gap: 16px; align-items: start; }}
details {{ margin-top: 10px; }}
summary {{ cursor: pointer; color: #0369a1; font-weight: 600; }}
pre {{ background: #0f172a; color: #e2e8f0; padding: 14px; border-radius: 10px; overflow: auto; font-size: 11px; line-height: 1.5; }}
.muted-note {{ color: #64748b; font-style: italic; }}
footer {{ margin-top: 28px; font-size: 11px; color: #64748b; text-align: center; }}
@media print {{ body {{ background: #fff; padding: 0; }} .card {{ box-shadow: none; border: none; padding: 0; }} .table-wrap {{ max-height: none; overflow: visible; }} }}
@media (max-width: 720px) {{ .two-col {{ grid-template-columns: 1fr; }} }}
</style>
</head>
<body>
<div class="wrap">
<header>
  <div>
    <h1>AmiRust — Laporan Backtest {symbol}</h1>
    <div class="sub">Periode {date_range} · {bars} bar harian · strategi <strong>{strategy}</strong></div>
  </div>
  <div>
    <span class="pill">Run {run_short}</span>
    <span class="pill">Engine {engine}</span>
    <span class="pill">{adjusted}</span>
  </div>
</header>

<section class="card">
  <h2 style="margin-top:0">Ringkasan Kinerja</h2>
  <div class="kpi-grid">{kpis}</div>
</section>

{symbol_section}{custom_section}
<h2>Kurva Ekuitas &amp; Drawdown</h2>
<section class="card">
  <div class="chart">{equity_svg}</div>
  <div class="legend">
    <span><span class="swatch" style="background:#0284c7"></span>Ekuitas strategi</span>
    <span><span class="swatch" style="background:#94a3b8"></span>Benchmark {benchmark}</span>
  </div>
  <div class="chart" style="margin-top:14px">{dd_svg}</div>
  <div class="legend"><span><span class="swatch" style="background:#e11d48"></span>Drawdown dari puncak</span></div>
</section>

<div class="two-col">
  <div>
    <h2>Return Bulanan (%)</h2>
    <section class="card" style="overflow-x:auto">{monthly}</section>
  </div>
  <div>
    <h2>Return Tahunan</h2>
    <section class="card">
      <table><thead><tr><th>Tahun</th><th class="num">Return</th></tr></thead>
      <tbody>{yearly_rows}</tbody></table>
    </section>
  </div>
</div>

<h2>Daftar Trade ({trade_count})</h2>
<section class="card">
  <div class="table-wrap">{trades}</div>
{orders}
</section>

<h2>Manifest &amp; Reproduksibilitas</h2>
<section class="card">
  <table>
    <tbody>
      <tr><th style="width:180px">Run ID</th><td style="white-space:normal; word-break:break-all" class="mono">{run_id}</td></tr>
      <tr><th>Dibuat</th><td>{created}</td></tr>
      <tr><th>Simbol</th><td>{symbol} · {exchange} · {currency}</td></tr>
      <tr><th>Rentang Bar</th><td>{date_range} ({bars} bar)</td></tr>
      <tr><th>Data</th><td>{source} · adjusted={adjusted_raw}</td></tr>
      <tr><th>Hash Bar (SHA-256)</th><td style="white-space:normal; word-break:break-all" class="mono">{bars_hash}</td></tr>
      <tr><th>Benchmark</th><td>{benchmark} · {bench_hash}</td></tr>
      <tr><th>Strategi</th><td><code>{strategy_code}</code></td></tr>
    </tbody>
  </table>
  <details>
    <summary>Manifest JSON lengkap</summary>
    <pre>{manifest_pre}</pre>
  </details>
</section>

<footer>Dibuat oleh AmiRust {app_version} · engine {engine} · laporan mandiri tanpa aset eksternal</footer>
</div>
</body>
</html>
"#,
        symbol = esc(&man.symbol),
        run_id = esc(&man.id),
        run_short = esc(&man.id.chars().take(10).collect::<String>()),
        date_range = esc(&date_range),
        bars = man.bars_count,
        strategy = esc(&strategy_label),
        engine = esc(&man.engine_version),
        adjusted = if man.adjusted { "Adjusted" } else { "Raw" },
        kpis = kpi_cards(m, result),
        symbol_section = symbol_section,
        custom_section = custom_section,
        equity_svg = equity_svg,
        dd_svg = dd_svg,
        benchmark = esc(man.benchmark_symbol.as_deref().unwrap_or("—")),
        monthly = monthly,
        yearly_rows = yearly_rows,
        trade_count = result.trades.len(),
        trades = trades,
        created = esc(&format!(
            "{} (epoch ms {})",
            time::format_date(man.created_at),
            man.created_at
        )),
        exchange = esc(&man.instrument.exchange),
        currency = esc(&man.instrument.currency),
        source = esc(man.data_source.as_deref().unwrap_or("lokal")),
        adjusted_raw = man.adjusted,
        bars_hash = esc(&man.bars_hash),
        bench_hash = esc(man.benchmark_hash.as_deref().unwrap_or("—")),
        strategy_code = esc(&strategy_json),
        manifest_pre = esc(&manifest_json),
        app_version = esc(&man.app_version),
    )
}

/// CSV daftar trade (satu baris per trade, header di baris pertama).
pub fn trades_csv(result: &BacktestResult) -> String {
    let mut out = String::from(
        "id,side,qty,entry_date,exit_date,entry_ts,exit_ts,entry_price,exit_price,pnl,pnl_pct,commission,slippage,bars_held,exit_reason,symbol,leg\n",
    );
    for t in &result.trades {
        let leg = match (t.leg_index, t.leg_count) {
            (Some(i), Some(n)) if n > 1 => format!("{i}/{n}"),
            _ => String::new(),
        };
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{:.6},{:.6},{:.4},{:.8},{:.4},{:.4},{},{},{},{}\n",
            t.id,
            t.side,
            t.qty,
            time::format_date(t.entry_ts),
            time::format_date(t.exit_ts),
            t.entry_ts,
            t.exit_ts,
            t.entry_price,
            t.exit_price,
            t.pnl,
            t.pnl_pct,
            t.commission,
            t.slippage,
            t.bars_held,
            csv_escape(&t.exit_reason),
            csv_escape(t.symbol.as_deref().unwrap_or("")),
            leg,
        ));
    }
    out
}

/// CSV jejak order & fill (satu baris per order, fill dirangkum).
pub fn orders_csv(result: &BacktestResult) -> String {
    let mut out = String::from(
        "id,symbol,side,purpose,order_type,state,qty,filled_qty,limit_price,stop_price,created_date,last_fill_date,avg_fill_price,fills,reason\n",
    );
    for o in &result.orders {
        let fills = o
            .fills
            .iter()
            .map(|f| format!("{}@{}", f.qty, f.price))
            .collect::<Vec<_>>()
            .join(";");
        out.push_str(&format!(
            "{},{},{},{},{},{},{:.4},{:.4},{},{},{},{},{:.6},{},{}\n",
            o.id,
            csv_escape(o.symbol.as_deref().unwrap_or("")),
            o.side,
            o.purpose,
            o.order_type.as_str(),
            o.state.as_str(),
            o.qty,
            o.filled_qty,
            o.limit_price.map(|x| format!("{x:.4}")).unwrap_or_default(),
            o.stop_price.map(|x| format!("{x:.4}")).unwrap_or_default(),
            time::format_date(o.created_ts),
            o.last_fill_ts.map(time::format_date).unwrap_or_default(),
            o.avg_fill_price,
            csv_escape(&fills),
            csv_escape(&o.reason),
        ));
    }
    out
}

/// CSV kurva ekuitas & benchmark.
pub fn equity_csv(result: &BacktestResult) -> String {
    let mut out = String::from("date,ts,equity,drawdown,cash,position,close,benchmark\n");
    for p in &result.equity_curve {
        let bench = match p.benchmark {
            Some(b) if b.is_finite() => format!("{b:.6}"),
            _ => String::new(),
        };
        out.push_str(&format!(
            "{},{},{:.4},{:.8},{:.4},{:.4},{:.6},{}\n",
            time::format_date(p.ts),
            p.ts,
            p.equity,
            p.drawdown,
            p.cash,
            p.position,
            p.close,
            bench,
        ));
    }
    out
}

/// JSON lengkap hasil backtest (pretty).
pub fn report_json(result: &BacktestResult) -> String {
    serde_json::to_string_pretty(result).unwrap_or_else(|_| "{}".into())
}

fn bundle_page(title: &str, body: &str) -> String {
    format!(
        r#"<!DOCTYPE html><html lang="id"><head><meta charset="utf-8"><title>{}</title>
<style>body{{font-family:system-ui,sans-serif;margin:24px;background:#f8fafc;color:#0f172a}}table{{border-collapse:collapse;width:100%;background:#fff}}th,td{{border:1px solid #e2e8f0;padding:6px 8px;text-align:left;font-size:12px}}th{{background:#f1f5f9}}pre{{background:#0f172a;color:#e2e8f0;padding:12px;border-radius:8px;overflow:auto}}a{{color:#0369a1}}</style>
</head><body>{}</body></html>"#,
        esc(title),
        body
    )
}

fn bundle_stats_table(result: &BacktestResult) -> String {
    let split = result.split_metrics.clone().unwrap_or_else(|| ab_engine::metrics::SplitMetrics {
        all: result.metrics.clone(),
        long: Metrics::default(),
        short: Metrics::default(),
    });
    let rows: Vec<(&str, String, String, String)> = vec![
        ("Total Return", fmt_pct(split.all.total_return, 2), fmt_pct(split.long.total_return, 2), fmt_pct(split.short.total_return, 2)),
        ("CAGR", fmt_pct(split.all.cagr, 2), fmt_pct(split.long.cagr, 2), fmt_pct(split.short.cagr, 2)),
        ("Max Drawdown", fmt_pct_plain(split.all.max_drawdown, 2), fmt_pct_plain(split.long.max_drawdown, 2), fmt_pct_plain(split.short.max_drawdown, 2)),
        ("Sharpe", fmt_opt_num(split.all.sharpe, 2), fmt_opt_num(split.long.sharpe, 2), fmt_opt_num(split.short.sharpe, 2)),
        ("K-Ratio", fmt_opt_num(split.all.k_ratio, 3), fmt_opt_num(split.long.k_ratio, 3), fmt_opt_num(split.short.k_ratio, 3)),
        ("Ulcer Index", fmt_opt_num(split.all.ulcer_index, 3), fmt_opt_num(split.long.ulcer_index, 3), fmt_opt_num(split.short.ulcer_index, 3)),
        ("UPI", fmt_opt_num(split.all.ulcer_performance_index, 3), fmt_opt_num(split.long.ulcer_performance_index, 3), fmt_opt_num(split.short.ulcer_performance_index, 3)),
        ("Standard Error", fmt_opt_num(split.all.standard_error, 3), fmt_opt_num(split.long.standard_error, 3), fmt_opt_num(split.short.standard_error, 3)),
        ("Risk/Reward", fmt_opt_num(split.all.risk_reward_ratio, 3), fmt_opt_num(split.long.risk_reward_ratio, 3), fmt_opt_num(split.short.risk_reward_ratio, 3)),
        ("Risk Adjusted Return", fmt_opt_num(split.all.risk_adjusted_return, 3), fmt_opt_num(split.long.risk_adjusted_return, 3), fmt_opt_num(split.short.risk_adjusted_return, 3)),
        ("Net Risk Adjusted Return", fmt_opt_num(split.all.net_risk_adjusted_return, 3), fmt_opt_num(split.long.net_risk_adjusted_return, 3), fmt_opt_num(split.short.net_risk_adjusted_return, 3)),
        ("Recovery Factor", fmt_opt_num(split.all.recovery_factor, 3), fmt_opt_num(split.long.recovery_factor, 3), fmt_opt_num(split.short.recovery_factor, 3)),
        ("Payoff Ratio", fmt_opt_num(split.all.payoff_ratio, 3), fmt_opt_num(split.long.payoff_ratio, 3), fmt_opt_num(split.short.payoff_ratio, 3)),
        ("Expectancy %", fmt_opt_pct(split.all.expectancy_pct, 3), fmt_opt_pct(split.long.expectancy_pct, 3), fmt_opt_pct(split.short.expectancy_pct, 3)),
        ("Sharpe of Trades", fmt_opt_num(split.all.sharpe_of_trades, 3), fmt_opt_num(split.long.sharpe_of_trades, 3), fmt_opt_num(split.short.sharpe_of_trades, 3)),
        ("Max Trade Drawdown", fmt_opt_num(split.all.max_trade_drawdown, 2), fmt_opt_num(split.long.max_trade_drawdown, 2), fmt_opt_num(split.short.max_trade_drawdown, 2)),
        ("Max Consecutive Wins", split.all.max_consecutive_wins.to_string(), split.long.max_consecutive_wins.to_string(), split.short.max_consecutive_wins.to_string()),
        ("Max Consecutive Losses", split.all.max_consecutive_losses.to_string(), split.long.max_consecutive_losses.to_string(), split.short.max_consecutive_losses.to_string()),
        ("Trades", split.all.trades.to_string(), split.long.trades.to_string(), split.short.trades.to_string()),
    ];
    let mut html = String::from("<table><thead><tr><th>Metrik</th><th>All</th><th>Long</th><th>Short</th></tr></thead><tbody>");
    for (name, a, l, s) in rows {
        html.push_str(&format!(
            "<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
            esc(name), esc(&a), esc(&l), esc(&s)
        ));
    }
    html.push_str("</tbody></table>");
    html
}

/// Laporan multi-halaman: daftar (nama_file, isi) untuk ditulis ke direktori.
pub fn report_html_bundle(result: &BacktestResult) -> Vec<(String, String)> {
    let man = &result.manifest;
    let strategy_json = serde_json::to_string_pretty(&man.strategy).unwrap_or_default();
    let config_json = serde_json::to_string_pretty(&man.config).unwrap_or_default();
    let manifest_json = serde_json::to_string_pretty(man).unwrap_or_default();
    let nav = "<nav><a href=\"index.html\">Ringkasan</a> · <a href=\"stats.html\">Statistik</a> · <a href=\"trades.html\">Trade</a> · <a href=\"formula.html\">Formula</a> · <a href=\"settings.html\">Setelan</a> · <a href=\"symbols.html\">Simbol</a> · <a href=\"montecarlo.html\">Monte Carlo</a></nav>";

    let index_body = format!(
        "<h1>AmiRust — Laporan Backtest {}</h1>{}<section>{}</section><p>Run <code>{}</code></p>",
        esc(&man.symbol),
        nav,
        kpi_cards(&result.metrics, result),
        esc(&man.id)
    );
    let stats_body = format!(
        "<h1>Statistik All / Long / Short</h1>{}<p>Periode {} s.d. {}</p>{}",
        nav,
        esc(&time::format_date(man.start_ts)),
        esc(&time::format_date(man.end_ts)),
        bundle_stats_table(result)
    );
    let trades_body = format!(
        "<h1>Daftar Trade ({})</h1>{}<div class=\"table-wrap\">{}</div>{}",
        result.trades.len(),
        nav,
        trades_table(result),
        orders_table(result)
    );
    let formula_body = format!(
        "<h1>Formula &amp; Strategi</h1>{}<pre>{}</pre>",
        nav,
        esc(&strategy_json)
    );
    let settings_body = format!(
        "<h1>Setelan Efektif</h1>{}<h2>Config</h2><pre>{}</pre><h2>Manifest</h2><pre>{}</pre>",
        nav,
        esc(&config_json),
        esc(&manifest_json)
    );
    let symbols_body = if result.symbol_stats.is_empty() {
        format!("<h1>Simbol</h1>{}<p class=\"muted-note\">Bukan run portofolio (tidak ada statistik per simbol).</p>", nav)
    } else {
        format!("<h1>Statistik per Simbol</h1>{}<div class=\"table-wrap\">{}</div>", nav, symbol_stats_table(result))
    };
    let mc_body = format!(
        "<h1>Monte Carlo</h1>{}<p class=\"muted-note\">Tidak ada data Monte Carlo pada run ini.</p>",
        nav
    );

    vec![
        ("index.html".into(), bundle_page("AmiRust Report — Ringkasan", &index_body)),
        ("stats.html".into(), bundle_page("AmiRust Report — Statistik", &stats_body)),
        ("trades.html".into(), bundle_page("AmiRust Report — Trade", &trades_body)),
        ("formula.html".into(), bundle_page("AmiRust Report — Formula", &formula_body)),
        ("settings.html".into(), bundle_page("AmiRust Report — Setelan", &settings_body)),
        ("symbols.html".into(), bundle_page("AmiRust Report — Simbol", &symbols_body)),
        ("montecarlo.html".into(), bundle_page("AmiRust Report — Monte Carlo", &mc_body)),
        ("manifest.json".into(), manifest_json),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_core::{BacktestConfig, Bar, Instrument, StrategySelection};

    pub(crate) fn sample_result_for_pdf() -> BacktestResult {
        sample_result()
    }

    fn sample_result() -> BacktestResult {
        let start = time::parse_date_ms("2020-01-01").unwrap();
        let closes = [100.0, 101.0, 103.0, 102.0, 105.0, 107.0, 106.0, 110.0];
        let bars: Vec<Bar> = closes
            .iter()
            .enumerate()
            .map(|(i, c)| Bar {
                ts: start + i as i64 * 86_400_000,
                open: *c,
                high: *c + 1.0,
                low: *c - 1.0,
                close: *c,
                volume: 1000.0,
            })
            .collect();
        let inst = Instrument::idx("TEST");
        let cfg = BacktestConfig {
            initial_cash: 10_000_000.0,
            benchmark: None,
            close_at_end: true,
            ..Default::default()
        };
        let strat = StrategySelection::Builtin {
            name: "buy_hold".into(),
            params: serde_json::json!({}),
        };
        ab_engine::run_backtest("TEST", &inst, &bars, &strat, &cfg, Some("test".into()), true, None)
            .unwrap()
    }

    #[test]
    fn html_report_is_self_contained_and_contains_key_data() {
        let res = sample_result();
        let html = report_html(&res);
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains(&res.manifest.id));
        assert!(html.contains("TEST"));
        assert!(html.contains("<svg"));
        assert!(html.contains("Daftar Trade"));
        assert!(html.contains("Manifest"));
        assert!(!html.contains("http://"));
        assert!(!html.contains("https://"));
    }

    #[test]
    fn html_escapes_strategy_code() {
        let start = time::parse_date_ms("2020-01-01").unwrap();
        let bars: Vec<Bar> = (0..5)
            .map(|i| Bar {
                ts: start + i * 86_400_000,
                open: 10.0,
                high: 11.0,
                low: 9.0,
                close: 10.0,
                volume: 1.0,
            })
            .collect();
        let inst = Instrument::idx("XSS");
        let cfg = BacktestConfig { initial_cash: 1_000_000.0, benchmark: None, ..Default::default() };
        let strat = StrategySelection::Formula {
            code: "Buy = C > 0; // <script>alert(1)</script>".into(),
            params: Default::default(),
        };
        let res = ab_engine::run_backtest("XSS", &inst, &bars, &strat, &cfg, None, false, None).unwrap();
        let html = report_html(&res);
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn csv_exports_have_headers_and_rows() {
        let res = sample_result();
        let trades = trades_csv(&res);
        assert!(trades.starts_with("id,side,qty,entry_date,exit_date"));
        assert_eq!(trades.lines().count(), 2);
        let eq = equity_csv(&res);
        assert!(eq.starts_with("date,ts,equity,drawdown"));
        assert_eq!(eq.lines().count(), res.equity_curve.len() + 1);
    }

    #[test]
    fn portfolio_report_includes_symbols_legs_and_symbol_stats() {
        let mut res = sample_result();
        if let Some(t) = res.trades.first_mut() {
            t.symbol = Some("SYM_A".into());
            t.leg_index = Some(1);
            t.leg_count = Some(2);
            t.avg_entry_price = Some(t.entry_price);
        }
        let t0 = res.trades[0].clone();
        res.symbol_stats.push(ab_engine::SymbolStat {
            symbol: "SYM_A".into(),
            bars: 8,
            start_ts: t0.entry_ts,
            end_ts: t0.exit_ts,
            trades: 1,
            wins: if t0.pnl > 0.0 { 1 } else { 0 },
            win_rate: if t0.pnl > 0.0 { 1.0 } else { 0.0 },
            net_pnl: t0.pnl,
            profit_factor: None,
            commission: t0.commission,
            slippage: t0.slippage,
            gross_profit: t0.pnl.max(0.0),
            gross_loss: (-t0.pnl).max(0.0),
            expectancy: t0.pnl,
            avg_win: if t0.pnl > 0.0 { Some(t0.pnl) } else { None },
            avg_loss: if t0.pnl < 0.0 { Some(t0.pnl) } else { None },
            largest_win: Some(t0.pnl),
            largest_loss: Some(t0.pnl),
            avg_holding_bars: t0.bars_held as f64,
        });
        let html = report_html(&res);
        assert!(html.contains("Statistik per Simbol"));
        assert!(html.contains("SYM_A"));
        assert!(html.contains("1/2"));
        let csv = trades_csv(&res);
        assert!(csv.contains("SYM_A,1/2"));
        assert!(csv.lines().next().unwrap().ends_with(",symbol,leg"));
    }

    #[test]
    fn json_roundtrip_is_valid() {
        let res = sample_result();
        let js = report_json(&res);
        let v: serde_json::Value = serde_json::from_str(&js).unwrap();
        assert_eq!(v["manifest"]["symbol"], "TEST");
    }

    #[test]
    fn html_bundle_contains_all_files() {
        let res = sample_result();
        let files = report_html_bundle(&res);
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        for expected in [
            "index.html", "stats.html", "trades.html", "formula.html",
            "settings.html", "symbols.html", "montecarlo.html", "manifest.json",
        ] {
            assert!(names.contains(&expected), "missing {expected}");
        }
    }

    #[test]
    fn html_bundle_stats_contains_all_long_short() {
        let res = sample_result();
        let files = report_html_bundle(&res);
        let stats = files.iter().find(|(n, _)| n == "stats.html").unwrap().1.clone();
        assert!(stats.contains("All"));
        assert!(stats.contains("Long"));
        assert!(stats.contains("Short"));
        assert!(stats.contains("K-Ratio"));
        assert!(stats.contains("Ulcer Index"));
    }

    #[test]
    fn html_bundle_escapes_script() {
        let mut res = sample_result();
        res.manifest.strategy = StrategySelection::Formula {
            code: "Buy = 1; // <script>alert(1)</script>".into(),
            params: Default::default(),
        };
        let files = report_html_bundle(&res);
        let formula = files.iter().find(|(n, _)| n == "formula.html").unwrap().1.clone();
        assert!(!formula.contains("<script>alert(1)</script>"));
        assert!(formula.contains("&lt;script&gt;"));
    }

    #[test]
    fn html_bundle_manifest_is_valid_json() {
        let res = sample_result();
        let files = report_html_bundle(&res);
        let manifest = files.iter().find(|(n, _)| n == "manifest.json").unwrap().1.clone();
        let v: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        assert_eq!(v["symbol"], "TEST");
    }

    #[test]
    fn html_report_includes_custom_metrics() {
        let mut r = sample_result();
        r.custom_metrics.insert("myscore".into(), 12.5);
        let html = report_html(&r);
        assert!(html.contains("Metrik Kustom"), "section hilang");
        assert!(html.contains("myscore") && html.contains("12.500000"), "nilai metric hilang");
    }

}
