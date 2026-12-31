//! Importer CSV/ASCII generik dengan deteksi delimiter, header, dan format tanggal.

use crate::{DataError, DataResult};
use ab_core::{Bar, BarSeries, time};

pub struct CsvImportResult {
    pub series: BarSeries,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

fn parse_num(raw: &str, decimal_comma: bool) -> Option<f64> {
    let s = raw.trim().trim_matches('"').trim();
    if s.is_empty() || s == "-" || s.eq_ignore_ascii_case("null") || s.eq_ignore_ascii_case("nan") {
        return None;
    }
    let cleaned = if s.contains(',') && s.contains('.') {
        // anggap pemisah ribuan adalah yang muncul lebih dulu / terbanyak
        let last_comma = s.rfind(',').unwrap();
        let last_dot = s.rfind('.').unwrap();
        if last_comma > last_dot {
            // 1.234.567,89 -> format Indonesia
            s.replace('.', "").replace(',', ".")
        } else {
            s.replace(',', "")
        }
    } else if s.contains(',') {
        if decimal_comma {
            s.replace(',', ".")
        } else {
            // koma tanpa titik: bisa desimal atau ribuan; ukuran segmen terakhir = 3 berarti ribuan
            let frac = s.rsplit(',').next().unwrap_or("");
            if frac.len() == 3 && s.matches(',').count() >= 1 && s.split(',').next().map_or(false, |p| !p.is_empty()) {
                s.replace(',', "")
            } else {
                s.replace(',', ".")
            }
        }
    } else if s.contains('.') {
        // 1.234 (ribuan) vs 1.5 (desimal): >=2 titik atau pola digit 3 di belakang -> ribuan
        let parts: Vec<&str> = s.split('.').collect();
        if parts.len() > 2 || (parts.len() == 2 && parts[1].len() == 3 && decimal_comma) {
            s.replace('.', "")
        } else {
            s.to_string()
        }
    } else {
        s.to_string()
    };
    cleaned.parse::<f64>().ok().filter(|x| x.is_finite())
}

fn find_col(headers: &[String], names: &[&str]) -> Option<usize> {
    headers.iter().position(|h| {
        let lh = h.trim().trim_matches('"').to_ascii_lowercase();
        names.iter().any(|n| lh == *n || lh.starts_with(n))
    })
}

/// Parse teks CSV menjadi `BarSeries` untuk `symbol`.
pub fn parse_csv(input: &str, symbol: &str, adjusted: bool) -> DataResult<CsvImportResult> {
    let content = input.trim_start_matches('\u{feff}');
    let first_nonempty = content.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let delim = {
        let c = first_nonempty.matches(',').count();
        let s = first_nonempty.matches(';').count();
        let t = first_nonempty.matches('\t').count();
        if s >= c && s >= t && s > 0 {
            b';'
        } else if t > c && t > s {
            b'\t'
        } else {
            b','
        }
    };
    let decimal_comma = delim != b',';

    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(content.as_bytes());

    let mut records: Vec<csv::StringRecord> = Vec::new();
    for rec in rdr.records() {
        let rec = rec.map_err(|e| DataError::Parse(format!("CSV: {e}")))?;
        if rec.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        records.push(rec);
    }
    if records.is_empty() {
        return Err(DataError::Parse("CSV kosong".into()));
    }

    // Deteksi header dari baris pertama.
    let first: Vec<String> = records[0].iter().map(|s| s.trim().to_ascii_lowercase()).collect();
    let date_col = find_col(&first, &["date", "tanggal", "datetime", "time", "timestamp", "waktu"]);
    let has_header = date_col.is_some() || find_col(&first, &["close", "tutup"]).is_some();
    let (idx_date, idx_o, idx_h, idx_l, idx_c, idx_v) = if has_header {
        let d = date_col.unwrap_or(0);
        let closed = find_col(&first, &["close", "tutup"]).unwrap_or(4);
        let o = find_col(&first, &["open", "buka"]).unwrap_or(d + 1);
        let h = find_col(&first, &["high", "tertinggi"]).unwrap_or(d + 2);
        let l = find_col(&first, &["low", "terendah"]).unwrap_or(d + 3);
        let v = find_col(&first, &["volume", "vol", "v"]).unwrap_or(closed + 1);
        (d, o, h, l, closed, v)
    } else {
        // Asumsi kolom: date, open, high, low, close, volume
        (0, 1, 2, 3, 4, 5)
    };
    let start_row = if has_header { 1 } else { 0 };

    let mut bars: Vec<Bar> = Vec::new();
    let mut skipped = 0usize;
    let mut warnings: Vec<String> = Vec::new();
    for rec in records.iter().skip(start_row) {
        let get = |i: usize| rec.get(i).map(|s| s.trim()).unwrap_or("");
        let date_s = get(idx_date);
        let Some(ts) = time::parse_date_ms(date_s) else {
            skipped += 1;
            if warnings.len() < 12 {
                warnings.push(format!("baris dilewati, tanggal tidak valid: '{date_s}'"));
            }
            continue;
        };
        let close = parse_num(get(idx_c), decimal_comma);
        let open = parse_num(get(idx_o), decimal_comma).or(close);
        let high = parse_num(get(idx_h), decimal_comma).or(close);
        let low = parse_num(get(idx_l), decimal_comma).or(close);
        let volume = parse_num(get(idx_v), decimal_comma).unwrap_or(0.0);
        let (Some(open), Some(high), Some(low), Some(close)) = (open, high, low, close) else {
            skipped += 1;
            continue;
        };
        if close <= 0.0 || open <= 0.0 {
            skipped += 1;
            continue;
        }
        let high = high.max(open).max(close);
        let low = low.min(open).min(close).max(0.0);
        bars.push(Bar {
            ts,
            open,
            high,
            low,
            close,
            volume: volume.max(0.0),
        });
    }
    if bars.is_empty() {
        return Err(DataError::Parse(
            "tidak ada bar valid; pastikan file memiliki kolom tanggal & OHLC".into(),
        ));
    }
    bars.sort_by_key(|b| b.ts);
    // Hapus duplikat timestamp (pertahankan yang terakhir).
    let mut dedup: Vec<Bar> = Vec::with_capacity(bars.len());
    for b in bars {
        if let Some(last) = dedup.last_mut() {
            if last.ts == b.ts {
                *last = b;
                continue;
            }
        }
        dedup.push(b);
    }
    Ok(CsvImportResult {
        series: BarSeries {
            symbol: crate::Store::key(symbol),
            timeframe: "1D".into(),
            adjusted,
            bars: dedup,
        },
        skipped,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_semicolon_id_dates_and_decimal_comma() {
        let csv = "Tanggal;Open;High;Low;Close;Volume\n02/01/2024;9.900,5;10.000;9.800;9.950,25;1.200.000\n03/01/2024;9.950;10.100;9.900;10.050;900.000\n";
        let res = parse_csv(csv, "BBCA", true).unwrap();
        assert_eq!(res.series.bars.len(), 2);
        assert_eq!(res.series.bars[0].open, 9900.5);
        assert_eq!(res.series.bars[0].close, 9950.25);
        assert_eq!(res.series.bars[1].volume, 900000.0);
        assert_eq!(time::format_date(res.series.bars[0].ts), "2024-01-02");
    }

    #[test]
    fn parses_yahoo_style_csv() {
        let csv = "Date,Open,High,Low,Close,Adj Close,Volume\n2024-01-02,100,105,99,104,103.5,1234567\n2024-01-03,104,106,102,105,104.5,2345678\n";
        let res = parse_csv(csv, "TEST", false).unwrap();
        assert_eq!(res.series.bars.len(), 2);
        assert_eq!(res.series.bars[1].close, 105.0);
        assert_eq!(res.series.bars[1].volume, 2345678.0);
    }

    #[test]
    fn headerless_and_dedupe() {
        let csv = "2024-01-02,100,101,99,100,1000\n2024-01-02,101,102,100,101,2000\n2024-01-03,101,103,100,102,1500\n";
        let res = parse_csv(csv, "TEST", false).unwrap();
        assert_eq!(res.series.bars.len(), 2);
        assert_eq!(res.series.bars[0].close, 101.0);
    }
}