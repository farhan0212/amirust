//! Lapisan data: penyimpanan lokal (CSV + metadata JSON + run history),
//! importer CSV/ASCII generik, dan adapter Yahoo Finance (ticker IDX `.JK`).

use ab_core::{BarSeries, Instrument};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub mod csv_import;
pub mod store;
pub mod yahoo;

pub use csv_import::parse_csv;
pub use store::{RunSummary, Store, SymbolMeta};
pub use yahoo::fetch_yahoo;

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("IO: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("HTTP: {0}")]
    Http(String),
    #[error("parse: {0}")]
    Parse(String),
    #[error("data tidak ditemukan: {0}")]
    NotFound(String),
}

/// Ringkasan simbol untuk API / watchlist.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SymbolInfo {
    pub symbol: String,
    pub bars: usize,
    pub start_ts: i64,
    pub end_ts: i64,
    pub adjusted: bool,
    pub source: String,
    pub updated_at: i64,
}

impl SymbolInfo {
    pub fn from_parts(inst: &Instrument, series: &BarSeries, source: &str, updated_at: i64) -> Self {
        let (start_ts, end_ts) = match (series.bars.first(), series.bars.last()) {
            (Some(a), Some(b)) => (a.ts, b.ts),
            _ => (0, 0),
        };
        Self {
            symbol: inst.symbol.clone(),
            bars: series.bars.len(),
            start_ts,
            end_ts,
            adjusted: series.adjusted,
            source: source.to_string(),
            updated_at,
        }
    }
}

pub type DataResult<T> = Result<T, DataError>;

/// Helper untuk direktori data default: `AMIRUST_DATA` atau `./data`.
pub fn default_data_dir() -> PathBuf {
    std::env::var("AMIRUST_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data"))
}