use crate::{DataError, DataResult, SymbolInfo};
use ab_core::{Bar, BarSeries, Instrument, time};
use ab_engine::BacktestResult;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Metadata simbol yang disimpan di samping CSV bar.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SymbolMeta {
    pub instrument: Instrument,
    pub adjusted: bool,
    pub source: String,
    pub updated_at: i64,
    pub bars: usize,
    pub start_ts: i64,
    pub end_ts: i64,
}

impl SymbolMeta {
    pub fn info(&self) -> SymbolInfo {
        SymbolInfo {
            symbol: self.instrument.symbol.clone(),
            bars: self.bars,
            start_ts: self.start_ts,
            end_ts: self.end_ts,
            adjusted: self.adjusted,
            source: self.source.clone(),
            updated_at: self.updated_at,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunSummary {
    pub id: String,
    pub created_at: i64,
    pub symbol: String,
    pub strategy: String,
    pub total_return: f64,
    pub cagr: f64,
    pub max_drawdown: f64,
    pub trades: usize,
    pub initial_cash: f64,
}

/// Penyimpanan lokal: `<dir>/<KEY>.csv`, `<dir>/<KEY>.meta.json`, `<dir>/runs/<id>.json`.
#[derive(Clone, Debug)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn ensure(&self) -> DataResult<()> {
        fs::create_dir_all(&self.dir)?;
        fs::create_dir_all(self.dir.join("runs"))?;
        Ok(())
    }

    /// Kunci kanonik: huruf besar, tanpa sufiks `.JK`, `^JKSE`/`JKSE`/`IHSG` -> `IHSG`.
    pub fn key(symbol: &str) -> String {
        let s = symbol.trim().to_ascii_uppercase();
        let s = s.strip_suffix(".JK").unwrap_or(&s).to_string();
        let s = s.strip_prefix('^').unwrap_or(&s).to_string();
        if s == "JKSE" || s == "IHSG" || s == "COMPOSITE" {
            "IHSG".into()
        } else {
            s
        }
    }

    /// Simbol yang dikirim ke Yahoo Finance.
    pub fn yahoo_symbol(symbol: &str) -> String {
        let k = Self::key(symbol);
        if k == "IHSG" {
            "^JKSE".into()
        } else {
            format!("{k}.JK")
        }
    }

    fn bars_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.csv"))
    }
    fn meta_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.meta.json"))
    }

    pub fn save_series(
        &self,
        instrument: &Instrument,
        series: &BarSeries,
        source: &str,
        updated_at: i64,
    ) -> DataResult<SymbolMeta> {
        self.ensure()?;
        let key = Self::key(&instrument.symbol);
        let mut out = String::from("ts,open,high,low,close,volume\n");
        for b in &series.bars {
            out.push_str(&format!(
                "{},{},{},{},{},{}\n",
                b.ts, b.open, b.high, b.low, b.close, b.volume
            ));
        }
        fs::write(self.bars_path(&key), out)?;
        let (start_ts, end_ts) = match (series.bars.first(), series.bars.last()) {
            (Some(a), Some(b)) => (a.ts, b.ts),
            _ => (0, 0),
        };
        let meta = SymbolMeta {
            instrument: instrument.clone(),
            adjusted: series.adjusted,
            source: source.to_string(),
            updated_at,
            bars: series.bars.len(),
            start_ts,
            end_ts,
        };
        fs::write(self.meta_path(&key), serde_json::to_string_pretty(&meta)?)?;
        Ok(meta)
    }

    pub fn load_meta(&self, symbol: &str) -> DataResult<SymbolMeta> {
        let key = Self::key(symbol);
        let p = self.meta_path(&key);
        let txt = fs::read_to_string(&p).map_err(|_| DataError::NotFound(key.clone()))?;
        Ok(serde_json::from_str(&txt)?)
    }

    pub fn load_series(&self, symbol: &str) -> DataResult<(Instrument, BarSeries, SymbolMeta)> {
        let meta = self.load_meta(symbol)?;
        let key = Self::key(symbol);
        let txt = fs::read_to_string(self.bars_path(&key))?;
        let mut bars = Vec::new();
        for line in txt.lines().skip(1) {
            let mut it = line.split(',');
            let (Some(ts), Some(o), Some(h), Some(l), Some(c), Some(v)) = (
                it.next(),
                it.next(),
                it.next(),
                it.next(),
                it.next(),
                it.next(),
            ) else {
                continue;
            };
            let (Ok(ts), Ok(open), Ok(high), Ok(low), Ok(close), Ok(volume)) = (
                ts.parse::<i64>(),
                o.parse::<f64>(),
                h.parse::<f64>(),
                l.parse::<f64>(),
                c.parse::<f64>(),
                v.parse::<f64>(),
            ) else {
                continue;
            };
            bars.push(Bar {
                ts,
                open,
                high,
                low,
                close,
                volume,
            });
        }
        bars.sort_by_key(|b| b.ts);
        let mut inst = meta.instrument.clone();
        inst.symbol = key.clone();
        let series = BarSeries {
            symbol: key,
            timeframe: "1D".into(),
            adjusted: meta.adjusted,
            bars,
        };
        Ok((inst, series, meta))
    }

    pub fn list_series(&self) -> DataResult<Vec<SymbolInfo>> {
        self.ensure()?;
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(key) = name.strip_suffix(".meta.json") {
                if let Ok(meta) = self.load_meta(key) {
                    out.push(meta.info());
                }
            }
        }
        out.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        Ok(out)
    }

    /// Muat semua deret simbol yang tersimpan (untuk Foreign/multi-simbol).
    pub fn load_all_series(&self) -> DataResult<Vec<ab_core::BarSeries>> {
        let list = self.list_series()?;
        let mut out = Vec::with_capacity(list.len());
        for info in list {
            if let Ok((_inst, series, _meta)) = self.load_series(&info.symbol) {
                out.push(series);
            }
        }
        Ok(out)
    }

    pub fn delete_series(&self, symbol: &str) -> DataResult<()> {
        let key = Self::key(symbol);
        let _ = fs::remove_file(self.bars_path(&key));
        let _ = fs::remove_file(self.meta_path(&key));
        Ok(())
    }

    /// Simpan hasil backtest ke riwayat run.
    pub fn save_run(&self, result: &BacktestResult) -> DataResult<()> {
        self.ensure()?;
        let path = self.dir.join("runs").join(format!("{}.json", result.manifest.id));
        fs::write(path, serde_json::to_string(result)?)?;
        Ok(())
    }

    pub fn list_runs(&self) -> DataResult<Vec<RunSummary>> {
        self.ensure()?;
        let mut out = Vec::new();
        for entry in fs::read_dir(self.dir.join("runs"))? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(txt) = fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    let m = &v["manifest"];
                    let met = &v["metrics"];
                    if let (Some(id), Some(symbol), Some(created)) = (
                        m["id"].as_str(),
                        m["symbol"].as_str(),
                        m["created_at"].as_i64(),
                    ) {
                        out.push(RunSummary {
                            id: id.to_string(),
                            created_at: created,
                            symbol: symbol.to_string(),
                            strategy: m["strategy"]["name"]
                                .as_str()
                                .or_else(|| m["strategy"]["kind"].as_str())
                                .unwrap_or("?")
                                .to_string(),
                            total_return: met["total_return"].as_f64().unwrap_or(0.0),
                            cagr: met["cagr"].as_f64().unwrap_or(0.0),
                            max_drawdown: met["max_drawdown"].as_f64().unwrap_or(0.0),
                            trades: met["trades"].as_u64().unwrap_or(0) as usize,
                            initial_cash: m["config"]["initial_cash"].as_f64().unwrap_or(0.0),
                        });
                    }
                }
            }
        }
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(out)
    }

    pub fn load_run(&self, id: &str) -> DataResult<BacktestResult> {
        let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        let path = self.dir.join("runs").join(format!("{safe}.json"));
        let txt = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => {
                // Dukung prefiks ID (mis. 12 karakter pertama dari `amirust runs`).
                let runs_dir = self.dir.join("runs");
                let mut found: Option<PathBuf> = None;
                let mut count = 0usize;
                if let Ok(rd) = fs::read_dir(&runs_dir) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        if p.extension().and_then(|e| e.to_str()) != Some("json") {
                            continue;
                        }
                        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                        if !safe.is_empty() && stem.starts_with(&safe) {
                            let exact = stem == safe;
                            count += 1;
                            found = Some(p);
                            if exact {
                                break;
                            }
                        }
                    }
                }
                match (found, count) {
                    (Some(p), 1) => fs::read_to_string(&p)?,
                    (Some(_), n) if n > 1 => {
                        return Err(DataError::Parse(format!(
                            "ID run ambigu ({n} kandidat): {id}"
                        )));
                    }
                    _ => return Err(DataError::NotFound(id.to_string())),
                }
            }
        };
        Ok(serde_json::from_str(&txt)?)
    }
}

/// Timestamp sekarang helper (detik/milidetik).
pub fn now_ms() -> i64 {
    time::now_ms()
}