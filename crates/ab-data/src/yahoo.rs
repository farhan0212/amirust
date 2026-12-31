//! Adapter Yahoo Finance untuk saham IDX (ticker `KODE.JK`) & benchmark `^JKSE`.

use crate::{DataError, DataResult, Store};
use ab_core::{Bar, BarSeries, Instrument, time};
use serde_json::Value;
use std::time::Duration;

fn encode_symbol(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '.' | '-' | '_' => c.to_string(),
            other => format!("%{:02X}", other as u32 & 0xff),
        })
        .collect()
}

/// Ambil data harian dari Yahoo Finance.
/// `start_ms`/`end_ms` opsional; default mulai 2000-01-01 s.d. hari ini.
pub fn fetch_yahoo(
    symbol: &str,
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    adjusted: bool,
) -> DataResult<(Instrument, BarSeries, String)> {
    let key = Store::key(symbol);
    let ysym = Store::yahoo_symbol(symbol);
    let p1 = start_ms.map(|ms| ms / 1000).unwrap_or(946_684_800); // 2000-01-01
    let p2 = end_ms
        .map(|ms| ms / 1000 + 86_400)
        .unwrap_or_else(|| time::now_ms() / 1000 + 86_400);
    let url = format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{}?period1={}&period2={}&interval=1d&events=div%2Csplit&includeAdjustedClose=true",
        encode_symbol(&ysym),
        p1,
        p2
    );
    let agent = ureq::AgentBuilder::new()
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) AmeliaRust/0.1")
        .timeout(Duration::from_secs(25))
        .build();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| DataError::Http(format!("Yahoo {ysym}: {e}")))?;
    let body = resp
        .into_string()
        .map_err(|e| DataError::Http(format!("baca respons Yahoo: {e}")))?;
    let v: Value = serde_json::from_str(&body)?;
    let chart = &v["chart"];
    if !chart["error"].is_null() {
        return Err(DataError::Http(format!(
            "Yahoo error untuk {ysym}: {}",
            chart["error"]
        )));
    }
    let result = chart["result"]
        .get(0)
        .ok_or_else(|| DataError::Parse(format!("Yahoo tidak mengembalikan hasil untuk {ysym}")))?;
    let timestamps = result["timestamp"]
        .as_array()
        .ok_or_else(|| DataError::Parse("timestamp Yahoo tidak ada".into()))?;
    let quote = &result["indicators"]["quote"][0];
    let arr = |name: &str| -> Option<&Vec<Value>> { quote[name].as_array() };
    let (Some(opens), Some(highs), Some(lows), Some(closes)) =
        (arr("open"), arr("high"), arr("low"), arr("close"))
    else {
        return Err(DataError::Parse("data OHLC Yahoo tidak lengkap".into()));
    };
    let volumes = arr("volume");
    let adjcloses = result["indicators"]["adjclose"]
        .get(0)
        .and_then(|a| a["adjclose"].as_array());
    let n = timestamps.len();
    let mut bars: Vec<Bar> = Vec::with_capacity(n);
    for i in 0..n {
        let Some(ts_sec) = timestamps[i].as_i64() else {
            continue;
        };
        let num = |a: &Vec<Value>, i: usize| a.get(i).and_then(|x| x.as_f64());
        let (Some(o), Some(h), Some(l), Some(c)) = (
            num(opens, i),
            num(highs, i),
            num(lows, i),
            num(closes, i),
        ) else {
            continue;
        };
        if c <= 0.0 || o <= 0.0 {
            continue;
        }
        let vol = volumes.and_then(|a| num(a, i)).unwrap_or(0.0);
        let mut open = o;
        let mut high = h;
        let mut low = l;
        let mut close = c;
        if adjusted {
            if let Some(adj) = adjcloses {
                if let Some(ac) = num(adj, i) {
                    if ac > 0.0 && c > 0.0 {
                        let f = ac / c;
                        open *= f;
                        high *= f;
                        low *= f;
                        close = ac;
                    }
                }
            }
        }
        // Normalisasi ke tanggal UTC 00:00 (timestamp harian Yahoo berada di jam bursa).
        let day = ts_sec.div_euclid(86_400);
        bars.push(Bar {
            ts: day * 86_400_000,
            open,
            high: high.max(open).max(close),
            low: low.min(open).min(close).max(0.0),
            close,
            volume: vol.max(0.0),
        });
    }
    bars.sort_by_key(|b| b.ts);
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
    if dedup.is_empty() {
        return Err(DataError::Parse(format!(
            "Yahoo tidak mengembalikan bar valid untuk {ysym}"
        )));
    }

    let meta = &result["meta"];
    let currency = meta["currency"].as_str().unwrap_or("IDR").to_string();
    let name = meta["longName"]
        .as_str()
        .or_else(|| meta["shortName"].as_str())
        .map(|s| s.to_string());
    let mut inst = Instrument::idx(key.clone());
    inst.name = name;
    if currency != "IDR" {
        inst.currency = currency;
    }
    let series = BarSeries {
        symbol: key.clone(),
        timeframe: "1D".into(),
        adjusted,
        bars: dedup,
    };
    Ok((inst, series, format!("yahoo:{ysym}")))
}