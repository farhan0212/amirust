//! Ekspor PDF native memakai `printpdf` (tanpa browser/Chromium).
//! Font bawaan Helvetica; teks non-ASCII dinormalisasi ke padanan ASCII.

use ab_core::time;
use ab_engine::BacktestResult;
use printpdf::*;
use printpdf::path::PaintMode;
use std::io::BufWriter;

const PAGE_W: f32 = 210.0;
const PAGE_H: f32 = 297.0;
const MARGIN: f32 = 15.0;
const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN;

fn ascii_fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '—' | '–' | '−' => out.push('-'),
            '×' => out.push('x'),
            '÷' => out.push('/'),
            '≥' => out.push_str(">="),
            '≤' => out.push_str("<="),
            '→' => out.push_str("->"),
            '←' => out.push_str("<-"),
            '•' => out.push('-'),
            '…' => out.push_str("..."),
            '’' | '‘' => out.push('\''),
            '“' | '”' => out.push('"'),
            '€' => out.push_str("EUR"),
            '£' => out.push_str("GBP"),
            '¥' => out.push_str("JPY"),
            '©' => out.push_str("(c)"),
            '®' => out.push_str("(R)"),
            '°' => out.push_str(" deg"),
            c if c.is_ascii() => out.push(c),
            c if (c as u32) < 256 => {
                // Latin-1 dasar: buang aksen umum
                let base = match c {
                    'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
                    'é' | 'è' | 'ê' | 'ë' => 'e',
                    'í' | 'ì' | 'î' | 'ï' => 'i',
                    'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
                    'ú' | 'ù' | 'û' | 'ü' => 'u',
                    'ñ' => 'n',
                    'ç' => 'c',
                    'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => 'A',
                    'É' | 'È' | 'Ê' | 'Ë' => 'E',
                    'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
                    'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'O',
                    'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
                    'Ñ' => 'N',
                    'Ç' => 'C',
                    _ => '?',
                };
                out.push(base);
            }
            _ => out.push('?'),
        }
    }
    out
}

fn rgb(hex: u32) -> Color {
    Color::Rgb(Rgb::new(
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        None,
    ))
}

struct Builder {
    doc: PdfDocumentReference,
    page: PdfPageIndex,
    layer: PdfLayerReference,
    font: IndirectFontRef,
    y: f32,
    page_no: usize,
}

impl Builder {
    fn new(title: &str) -> Self {
        let (doc, page, layer_idx) =
            PdfDocument::new(&ascii_fold(title), Mm(PAGE_W), Mm(PAGE_H), "main");
        let font = doc.add_builtin_font(BuiltinFont::Helvetica).unwrap();
        let layer = doc.get_page(page).get_layer(layer_idx);
        Self {
            doc,
            page,
            layer,
            font,
            y: PAGE_H - MARGIN,
            page_no: 1,
        }
    }

    fn new_page(&mut self) {
        let (page, layer_idx) = self
            .doc
            .add_page(Mm(PAGE_W), Mm(PAGE_H), format!("page{}", self.page_no + 1));
        self.page = page;
        self.layer = self.doc.get_page(page).get_layer(layer_idx);
        self.page_no += 1;
        self.y = PAGE_H - MARGIN;
        self.footer();
    }

    fn footer(&self) {
        self.layer.use_text(
            format!("AmiRust - halaman {} - dibuat {}", self.page_no, time::now_ms() / 1000),
            7.0,
            Mm(MARGIN),
            Mm(8.0),
            &self.font,
        );
    }

    fn ensure(&mut self, needed: f32) {
        if self.y < MARGIN + needed {
            self.new_page();
        }
    }

    fn text_color(&self, text: &str, size: f32, x: f32, y: f32, bold: bool, hex: u32) {
        let _ = bold;
        self.layer.set_fill_color(rgb(hex));
        self.layer
            .use_text(ascii_fold(text), size, Mm(x), Mm(y), &self.font);
    }

    fn line(&mut self, text: &str, size: f32, hex: u32) {
        self.ensure(size * 0.45 + 1.5);
        self.y -= size * 0.42;
        let max_chars = ((CONTENT_W - 2.0) / (size * 0.19)).max(20.0) as usize;
        let normalized = ascii_fold(text);
        let mut current = String::new();
        let mut lines = Vec::new();
        for word in normalized.split_whitespace() {
            if current.len() + word.len() + 1 > max_chars && !current.is_empty() {
                lines.push(current.clone());
                current.clear();
            }
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
        if !current.is_empty() {
            lines.push(current);
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        for l in lines {
            self.ensure(size * 0.45 + 0.5);
            self.y -= size * 0.42;
            self.text_color(&l, size, MARGIN, self.y, false, hex);
        }
        self.y -= 1.2;
    }

    fn heading(&mut self, text: &str) {
        self.ensure(12.0);
        self.y -= 3.0;
        self.y -= 5.5;
        self.text_color(text, 12.0, MARGIN, self.y, true, 0x0f172a);
        self.y -= 2.5;
        self.hline(0xcbd5e1);
        self.y -= 1.0;
    }

    fn hline(&self, hex: u32) {
        self.layer.set_outline_color(rgb(hex));
        self.layer.add_line(Line {
            points: vec![
                (Point::new(Mm(MARGIN), Mm(self.y)), false),
                (Point::new(Mm(PAGE_W - MARGIN), Mm(self.y)), false),
            ],
            is_closed: false,
        });
    }

    fn kpi_grid(&mut self, items: &[(String, String, String)], cols: usize) {
        let cell_w = CONTENT_W / cols as f32;
        let cell_h = 15.0;
        let mut idx = 0usize;
        while idx < items.len() {
            self.ensure(cell_h + 2.0);
            let row_start_y = self.y;
            let mut max_in_row = cols.min(items.len() - idx);
            if max_in_row == 0 {
                max_in_row = 1;
            }
            for c in 0..max_in_row {
                let (label, value, sub) = &items[idx + c];
                let x = MARGIN + c as f32 * cell_w;
                let y = row_start_y;
                self.layer.set_fill_color(rgb(0xf8fafc));
                self.layer.add_rect(
                    Rect::new(Mm(x + 0.5), Mm(y - cell_h), Mm(x + cell_w - 0.5), Mm(y))
                        .with_mode(PaintMode::Fill),
                );
                self.text_color(label, 6.0, x + 2.0, y - 4.0, false, 0x64748b);
                self.text_color(value, 9.5, x + 2.0, y - 8.5, true, 0x0f172a);
                self.text_color(sub, 5.5, x + 2.0, y - 12.0, false, 0x64748b);
            }
            idx += max_in_row;
            self.y -= cell_h + 1.5;
        }
    }

    fn polyline_chart(&mut self, series: &[(Vec<(f64, f64)>, u32)], y_min: f64, y_max: f64, height: f32) {
        self.ensure(height + 4.0);
        let top = self.y;
        let bottom = top - height;
        let left = MARGIN;
        let right = PAGE_W - MARGIN;
        // grid
        self.layer.set_outline_color(rgb(0xe2e8f0));
        for i in 0..=4 {
            let y = bottom + height * i as f32 / 4.0;
            self.layer.add_line(Line {
                points: vec![
                    (Point::new(Mm(left), Mm(y)), false),
                    (Point::new(Mm(right), Mm(y)), false),
                ],
                is_closed: false,
            });
        }
        let span = (y_max - y_min).abs().max(1e-12);
        for (pts, color) in series {
            if pts.len() < 2 {
                continue;
            }
            self.layer.set_outline_color(rgb(*color));
            let min_x = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
            let max_x = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
            let dx = (max_x - min_x).max(1e-12);
            let line_pts: Vec<(Point, bool)> = pts
                .iter()
                .map(|(x, v)| {
                    let px = left + ((x - min_x) / dx) as f32 * (right - left);
                    let py = bottom + (((v - y_min) / span).clamp(0.0, 1.0) as f32) * height;
                    (Point::new(Mm(px), Mm(py)), false)
                })
                .collect();
            self.layer.add_line(Line {
                points: line_pts,
                is_closed: false,
            });
        }
        self.y = bottom - 3.0;
    }

    fn trades_table(&mut self, r: &BacktestResult) {
        let headers = [
            "#", "Simbol", "Sisi", "Qty", "Entry", "Exit", "PnL", "Win%", "Bar", "Alasan",
        ];
        let widths = [8.0, 18.0, 12.0, 16.0, 21.0, 21.0, 22.0, 14.0, 10.0, 38.0];
        let row_h = 4.4;
        let draw_header = |b: &mut Builder| {
            b.ensure(row_h * 2.0);
            let y = b.y;
            let mut x = MARGIN;
            b.layer.set_fill_color(rgb(0xf1f5f9));
            b.layer.add_rect(
                Rect::new(Mm(MARGIN), Mm(y - row_h), Mm(PAGE_W - MARGIN), Mm(y))
                    .with_mode(PaintMode::Fill),
            );
            for (i, h) in headers.iter().enumerate() {
                b.text_color(h, 6.0, x + 1.0, y - 3.0, true, 0x334155);
                x += widths[i];
            }
            b.y -= row_h;
        };
        draw_header(self);
        for t in &r.trades {
            if self.y < MARGIN + row_h + 4.0 {
                self.new_page();
                draw_header(self);
            }
            let y = self.y;
            let mut x = MARGIN;
            let cells = [
                format!("{}", t.id),
                t.symbol.clone().unwrap_or_else(|| r.manifest.symbol.clone()),
                t.side.clone(),
                format!("{:.0}", t.qty),
                format!("{:.2}", t.entry_price),
                format!("{:.2}", t.exit_price),
                format!("{:.0}", t.pnl),
                format!("{:.2}", t.pnl_pct * 100.0),
                format!("{}", t.bars_held),
                t.exit_reason.clone(),
            ];
            for (i, c) in cells.iter().enumerate() {
                let maxc = (widths[i] / 1.35) as usize;
                let cc: String = c.chars().take(maxc).collect();
                let color = if i == 6 {
                    if t.pnl >= 0.0 { 0x047857 } else { 0xbe123c }
                } else {
                    0x0f172a
                };
                self.text_color(&cc, 5.8, x + 1.0, y - 3.0, false, color);
                x += widths[i];
            }
            self.y -= row_h;
            self.hline(0xe2e8f0);
        }
    }

    fn monthly_heatmap(&mut self, r: &BacktestResult) {
        let mut years: Vec<i64> = r.monthly_returns.iter().map(|m| m.year).collect();
        years.sort();
        years.dedup();
        if years.is_empty() {
            return;
        }
        let cell_w = (CONTENT_W - 18.0) / 12.0;
        let cell_h = 7.0;
        self.ensure(12.0 + (years.len() as f32 + 1.0) * cell_h);
        // header bulan
        let y0 = self.y;
        self.text_color("Tahun", 6.0, MARGIN, y0 - 3.5, true, 0x334155);
        for m in 1..=12 {
            let x = MARGIN + 18.0 + (m - 1) as f32 * cell_w;
            self.text_color(&format!("{m:02}"), 6.0, x + 1.0, y0 - 3.5, true, 0x334155);
        }
        self.y -= cell_h;
        for yr in years {
            let y = self.y;
            self.text_color(&format!("{yr}"), 6.5, MARGIN, y - 4.0, true, 0x0f172a);
            for m in 1..=12 {
                let x = MARGIN + 18.0 + (m - 1) as f32 * cell_w;
                let val = r
                    .monthly_returns
                    .iter()
                    .find(|x| x.year == yr && x.month == m)
                    .map(|x| x.ret);
                let (hex, txt, col) = match val {
                    Some(v) => {
                        let intensity = (v.abs() * 4.0).clamp(0.08, 0.85);
                        let base = if v >= 0.0 {
                            format!("{:02x}{:02x}{:02x}", (255.0 * (1.0 - intensity)) as u8, (255.0 * 0.95) as u8, (255.0 * (1.0 - intensity * 0.7)) as u8)
                        } else {
                            format!("{:02x}{:02x}{:02x}", (255.0 * 0.98) as u8, (255.0 * (1.0 - intensity * 0.75)) as u8, (255.0 * (1.0 - intensity * 0.75)) as u8)
                        };
                        let hex = u32::from_str_radix(&base, 16).unwrap_or(0xffffff);
                        (hex, format!("{:+.1}", v * 100.0), if v.abs() > 0.3 { 0xffffff } else { 0x0f172a })
                    }
                    None => (0xf8fafc, String::new(), 0x94a3b8),
                };
                self.layer.set_fill_color(rgb(hex));
                self.layer.add_rect(
                    Rect::new(
                        Mm(x + 0.3),
                        Mm(y - cell_h + 0.5),
                        Mm(x + cell_w - 0.3),
                        Mm(y - 0.3),
                    )
                    .with_mode(PaintMode::Fill),
                );
                self.text_color(&txt, 5.5, x + 1.0, y - 4.0, false, col);
            }
            self.y -= cell_h;
        }
    }

    fn symbol_stats_table(&mut self, r: &BacktestResult) {
        if r.symbol_stats.is_empty() {
            return;
        }
        self.heading("Statistik per Simbol");
        let headers = ["Simbol", "Bar", "Trade", "Win%", "Net PnL", "PF", "Komisi", "Avg Hold"];
        let widths = [22.0, 18.0, 18.0, 20.0, 30.0, 18.0, 24.0, 24.0];
        let row_h = 4.4;
        self.ensure(row_h * (r.symbol_stats.len() as f32 + 2.0).min(20.0) + 2.0);
        let y = self.y;
        let mut x = MARGIN;
        for (i, h) in headers.iter().enumerate() {
            self.text_color(h, 6.0, x + 1.0, y - 3.0, true, 0x334155);
            x += widths[i];
        }
        self.y -= row_h;
        for st in &r.symbol_stats {
            if self.y < MARGIN + row_h + 8.0 {
                self.new_page();
            }
            let y = self.y;
            let mut x = MARGIN;
            let cells = [
                st.symbol.clone(),
                format!("{}", st.bars),
                format!("{}", st.trades),
                format!("{:.1}", st.win_rate * 100.0),
                format!("{:.0}", st.net_pnl),
                st.profit_factor.map(|v| format!("{v:.2}")).unwrap_or_else(|| "-".into()),
                format!("{:.0}", st.commission),
                format!("{:.1}", st.avg_holding_bars),
            ];
            for (i, c) in cells.iter().enumerate() {
                self.text_color(c, 5.8, x + 1.0, y - 3.0, false, 0x0f172a);
                x += widths[i];
            }
            self.y -= row_h;
            self.hline(0xe2e8f0);
        }
        self.y -= 2.0;
    }

    fn save(self) -> Vec<u8> {
        self.footer();
        let mut bytes = Vec::new();
        {
            let mut writer = BufWriter::new(&mut bytes);
            let _ = self.doc.save(&mut writer);
        }
        bytes
    }
}

/// Render laporan PDF native dari hasil backtest.
pub fn report_pdf(r: &BacktestResult) -> Vec<u8> {
    let m = &r.metrics;
    let man = &r.manifest;
    let mut b = Builder::new(&format!("AmiRust Report - {}", man.symbol));
    let strategy_label = match &man.strategy {
        ab_core::StrategySelection::Builtin { name, .. } => name.clone(),
        ab_core::StrategySelection::Formula { .. } => "formula".to_string(),
    };
    // Judul
    b.y -= 2.0;
    b.text_color("AmiRust - Laporan Backtest", 19.0, MARGIN, b.y, true, 0x0f172a);
    b.y -= 8.0;
    b.text_color(
        &format!(
            "{} | {} s.d. {} | {} bar harian | strategi {}",
            man.symbol,
            time::format_date(man.start_ts),
            time::format_date(man.end_ts),
            man.bars_count,
            strategy_label
        ),
        8.0,
        MARGIN,
        b.y,
        false,
        0x475569,
    );
    b.y -= 5.0;
    b.text_color(
        &format!(
            "Run {} | Engine {} | Data {} (adjusted={}) | Benchmark {}",
            man.id,
            man.engine_version,
            man.data_source.as_deref().unwrap_or("lokal"),
            man.adjusted,
            man.benchmark_symbol.as_deref().unwrap_or("-")
        ),
        6.8,
        MARGIN,
        b.y,
        false,
        0x64748b,
    );
    b.y -= 5.0;

    let pct = |x: f64| format!("{:+.2}%", x * 100.0);
    let opt = |x: Option<f64>, d: usize| x.map(|v| format!("{v:.d$}")).unwrap_or_else(|| "-".into());
    let kpis = vec![
        ("Modal Awal".into(), format!("Rp {:.0}", m.initial_equity), String::new()),
        ("Ekuitas Akhir".into(), format!("Rp {:.0}", m.final_equity), String::new()),
        ("Total Return".into(), pct(m.total_return), String::new()),
        ("CAGR".into(), pct(m.cagr), String::new()),
        ("Max Drawdown".into(), pct(m.max_drawdown), format!("{} bar", m.max_drawdown_duration_bars)),
        ("Sharpe".into(), opt(m.sharpe, 2), String::new()),
        ("Sortino".into(), opt(m.sortino, 2), String::new()),
        ("Calmar".into(), opt(m.calmar, 2), String::new()),
        ("Jumlah Trade".into(), format!("{}", m.trades), format!("win rate {:.1}%", m.win_rate * 100.0)),
        ("Profit Factor".into(), opt(m.profit_factor, 2), String::new()),
        ("Expectancy".into(), format!("Rp {:.0}", m.expectancy), String::new()),
        ("Komisi".into(), format!("Rp {:.0}", m.total_commission), format!("slippage Rp {:.0}", m.total_slippage)),
        ("Benchmark".into(), m.benchmark_return.map(pct).unwrap_or_else(|| "-".into()), String::new()),
        ("Alpha".into(), m.alpha.map(|x| pct(x)).unwrap_or_else(|| "-".into()), String::new()),
        ("Beta".into(), opt(m.beta, 2), String::new()),
        ("Exposure".into(), format!("{:.1}%", m.exposure * 100.0), String::new()),
        ("K-Ratio".into(), opt(m.k_ratio, 3), String::new()),
        ("Ulcer Index".into(), opt(m.ulcer_index, 2), String::new()),
        ("Recovery Factor".into(), opt(m.recovery_factor, 2), String::new()),
        ("Sharpe Trades".into(), opt(m.sharpe_of_trades, 2), String::new()),
    ];
    b.kpi_grid(&kpis, 4);

    if !r.custom_metrics.is_empty() {
        b.heading("Metrik Kustom");
        for (k, v) in &r.custom_metrics {
            b.line(&format!("{k}: {v:.6}"), 7.5, 0x0f172a);
        }
    }

    // Grafik ekuitas & drawdown.
    b.heading("Kurva Ekuitas & Drawdown");
    if !r.equity_curve.is_empty() {
        let eq: Vec<(f64, f64)> = r
            .equity_curve
            .iter()
            .enumerate()
            .map(|(i, p)| (i as f64, p.equity))
            .collect();
        let mut series = vec![(eq.clone(), 0x0284c7u32)];
        if r.equity_curve.iter().any(|p| p.benchmark.is_some()) {
            let bench: Vec<(f64, f64)> = r
                .equity_curve
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.benchmark.map(|v| (i as f64, v)))
                .collect();
            series.push((bench, 0x94a3b8));
        }
        let eq_min = r
            .equity_curve
            .iter()
            .map(|p| p.equity.min(p.benchmark.unwrap_or(f64::INFINITY)))
            .fold(f64::INFINITY, f64::min);
        let eq_max = r
            .equity_curve
            .iter()
            .map(|p| p.equity.max(p.benchmark.unwrap_or(f64::NEG_INFINITY)))
            .fold(f64::NEG_INFINITY, f64::max);
        let pad = (eq_max - eq_min).abs() * 0.05 + 1.0;
        b.polyline_chart(&series, eq_min - pad, eq_max + pad, 55.0);
        let dd: Vec<(f64, f64)> = r
            .equity_curve
            .iter()
            .enumerate()
            .map(|(i, p)| (i as f64, p.drawdown * 100.0))
            .collect();
        let dd_min = dd.iter().map(|p| p.1).fold(0.0f64, f64::min);
        b.polyline_chart(&[(dd, 0xe11d48)], dd_min * 1.05, 0.0, 28.0);
    }

    b.new_page();
    b.heading("Return Bulanan (%)");
    b.monthly_heatmap(r);
    b.symbol_stats_table(r);
    b.heading(&format!("Daftar Trade ({})", r.trades.len()));
    b.trades_table(r);

    b.heading("Formula & Setelan");
    for line in match &man.strategy {
        ab_core::StrategySelection::Formula { code, params } => {
            let mut v = vec![code.clone()];
            if !params.is_empty() {
                v.push(format!("params: {:?}", params));
            }
            v
        }
        ab_core::StrategySelection::Builtin { name, params } => {
            vec![format!("builtin {} params {}", name, params)]
        }
    } {
        for l in line.lines() {
            b.line(l, 6.5, 0x334155);
        }
    }
    b.line(
        &format!(
            "initial_cash={} execution={:?} close_at_end={} benchmark={:?}",
            man.config.initial_cash, man.config.execution, man.config.close_at_end, man.config.benchmark
        ),
        6.5,
        0x475569,
    );
    if !man.warnings.is_empty() {
        b.heading("Peringatan");
        for w in &man.warnings {
            b.line(w, 7.0, 0xbe123c);
        }
    }
    b.save()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_fold_replaces_symbols() {
        assert_eq!(ascii_fold("Rp 100 — >= 5 × 2 • Ü"), "Rp 100 - >= 5 x 2 - U");
        assert!(ascii_fold("é ñ ç").is_ascii());
    }

    #[test]
    fn pdf_native_single_and_many_trades_paginate() {
        let mut r = crate::tests::sample_result_for_pdf();
        let bytes = report_pdf(&r);
        assert!(bytes.starts_with(b"%PDF-"), "header pdf tidak valid");
        assert!(bytes.windows(5).any(|w| w == b"%%EOF"), "EOF hilang");
        assert!(bytes.len() > 1024, "pdf terlalu kecil: {}", bytes.len());
        let pages1 = count_pages(&bytes);
        assert!(pages1 >= 1);
        // Banyak trade -> lebih dari 1 halaman.
        let mut t = r.trades[0].clone();
        let base = r.trades.clone();
        r.trades.clear();
        for i in 0..180 {
            let mut x = base[i % base.len()].clone();
            x.id = i + 1;
            x.entry_ts += i as i64 * 1000;
            x.exit_ts += i as i64 * 1000;
            x.pnl = (i as f64 - 90.0) * 1234.5;
            r.trades.push(x);
        }
        r.symbol_stats.push(ab_engine::SymbolStat {
            symbol: "BBCA".into(),
            bars: 1000,
            start_ts: t.entry_ts,
            end_ts: t.exit_ts,
            trades: 180,
            wins: 90,
            win_rate: 0.5,
            net_pnl: 123456.0,
            profit_factor: Some(1.5),
            commission: 12.0,
            slippage: 3.0,
            gross_profit: 200000.0,
            gross_loss: 76544.0,
            expectancy: 685.0,
            avg_win: Some(2000.0),
            avg_loss: Some(-900.0),
            largest_win: Some(9000.0),
            largest_loss: Some(-5000.0),
            avg_holding_bars: 12.0,
        });
        r.custom_metrics.insert("myscore".into(), 42.0);
        let bytes2 = report_pdf(&r);
        assert!(bytes2.starts_with(b"%PDF-"));
        assert!(bytes2.windows(5).any(|w| w == b"%%EOF"));
        let pages2 = count_pages(&bytes2);
        assert!(pages2 > pages1, "paginasi trade gagal: {pages1} -> {pages2}");
        assert!(bytes2.len() > 2048);
        let _ = &mut t;
    }

    fn count_pages(bytes: &[u8]) -> usize {
        // PDF dari lopdf tidak dikompresi untuk struktur halaman; hitung "/Type /Page"
        // atau "/Type/Page". Fallback: hitung "/Contents".
        let s = String::from_utf8_lossy(bytes);
        let n1 = s.matches("/Type /Page").count() + s.matches("/Type/Page").count();
        let pages_obj = s.matches("/Type /Pages").count() + s.matches("/Type/Pages").count();
        let count = n1.saturating_sub(pages_obj);
        if count > 0 {
            count
        } else {
            s.matches("/Contents").count().max(1)
        }
    }
}
