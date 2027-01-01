//! Fixture data kecil untuk pengujian portofolio (T0.4).
//! 3 simbol, 8 bar, tanggal sama, harga mudah dihitung.
//! Dipakai ulang oleh Fase 1 (portofolio multi-simbol) dan fase berikutnya.

use ab_core::{
    BacktestConfig, Bar, BarSeries, CommissionModel, Instrument, OrderState, OrderType,
    PortfolioConfig, SizingModel, SlippageModel, StrategySelection, time,
};
use ab_strategy::generate_symbol_signals;

/// Bar ke-0 dimulai 2020-01-01 (epoch ms UTC 00:00).
fn ts(day: i64) -> i64 {
    time::parse_date_ms("2020-01-01").unwrap() + day * 86_400_000
}

/// Peta harga close per simbol. Harga "mudah dihitung".
pub fn closes(symbol: &str) -> Vec<f64> {
    match symbol {
        "SYM_A" => vec![100.0, 110.0, 105.0, 120.0, 115.0, 130.0, 125.0, 140.0],
        "SYM_B" => vec![200.0, 190.0, 210.0, 205.0, 220.0, 215.0, 230.0, 225.0],
        "SYM_C" => vec![50.0, 45.0, 55.0, 40.0, 60.0, 35.0, 65.0, 30.0],
        other => panic!("symbol fixture tidak dikenal: {other}"),
    }
}

/// Bar dari close: open=close, high=close+5, low=close-5, volume=1_000.
pub fn bar(day: i64, close: f64) -> Bar {
    Bar {
        ts: ts(day),
        open: close,
        high: close + 5.0,
        low: close - 5.0,
        close,
        volume: 1_000.0,
    }
}

/// Deret bar untuk satu simbol (8 bar, tanggal sama).
pub fn series(symbol: &str) -> BarSeries {
    let c = closes(symbol);
    let bars = c.iter().enumerate().map(|(i, &c)| bar(i as i64, c)).collect();
    BarSeries {
        symbol: symbol.to_string(),
        timeframe: "1D".into(),
        adjusted: false,
        bars,
    }
}

#[test]
fn fixture_shape_three_symbols_eight_bars_same_dates() {
    let syms = ["SYM_A", "SYM_B", "SYM_C"];
    let mut expected: Vec<i64> = Vec::new();
    for i in 0..8 {
        expected.push(ts(i as i64));
    }
    for s in syms {
        let ser = series(s);
        assert!(ser.bars.len() >= 8, "{s} harus punya >= 8 bar");
        assert_eq!(ser.bars.len(), expected.len(), "{s} bar count");
        for (i, b) in ser.bars.iter().enumerate() {
            assert_eq!(b.ts, expected[i], "{s} bar {i} tanggal");
        }
    }
}

// ---- T1.3: acceptance loop portofolio (fixture 3 simbol, max_open_positions=2,
// skor A=3, B=2, C=1; hanya A dan B entry; setelah A exit, C entry memakai kas tersisa) ----

#[test]
fn portfolio_loop_acceptance() {
    let symbols: Vec<String> = vec!["SYM_A".into(), "SYM_B".into(), "SYM_C".into()];
    let series: Vec<BarSeries> = symbols.iter().map(|s| series(s)).collect();
    let selection = StrategySelection::Builtin {
        name: "buy_hold".into(),
        params: serde_json::json!({}),
    };
    let mut candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    // Skor kandidat: A=3, B=2, C=1.
    let scores = [("SYM_A", 3.0), ("SYM_B", 2.0), ("SYM_C", 1.0)];
    for (i, c) in candidates.iter_mut().enumerate() {
        c.position_score = scores[i].1;
        c.signal.entry_long = vec![false; 8];
        c.signal.exit_long = vec![false; 8];
        c.signal.entry_short = vec![false; 8];
        c.signal.exit_short = vec![false; 8];
    }
    // SYM_A: entry bar 0, exit bar 3. SYM_B: entry bar 0.
    // SYM_C: entry bar 0 dan bar 3.
    candidates[0].signal.entry_long[0] = true;
    candidates[0].signal.exit_long[3] = true;
    candidates[1].signal.entry_long[0] = true;
    candidates[2].signal.entry_long[0] = true;
    candidates[2].signal.entry_long[3] = true;

    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_500.0;
    cfg.sizing = SizingModel::FixedShares { shares: 5.0 };
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.close_at_end = false;
    cfg.portfolio = Some(PortfolioConfig {
        max_open_positions: 2,
        ..Default::default()
    });
    let instrument = Instrument {
        symbol: "SYM".into(),
        name: None,
        exchange: "IDX".into(),
        currency: "IDR".into(),
        tz: "Asia/Jakarta".into(),
        lot_size: 1,
        tick_size: 1.0,
        use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates,
        &series,
        &instrument,
        &selection,
        &cfg,
        None,
        false,
        None,
    )
    .unwrap();

    // Hanya A dan B entry (max_open_positions=2, C score lebih rendah).
    // A exit (sinyal bar 3, delay 1 -> eksekusi bar 4); C entry setelah A exit.
    // Trade yang tertutup: A (entry bar 1 @110, exit bar 4 @115).
    assert_eq!(res.trades.len(), 1, "hanya trade A yang tertutup");
    let tr = &res.trades[0];
    assert_eq!(tr.side, "long");
    assert_eq!(tr.qty, 5.0);
    assert_eq!(tr.entry_price, 110.0);
    assert_eq!(tr.exit_price, 115.0);
    assert_eq!(tr.entry_ts, ts(1), "entry tidak boleh pada bar yang sama dengan sinyal (delay 1)");
    assert_eq!(tr.exit_ts, ts(4));
    assert!((tr.pnl - 25.0).abs() < 1e-9);
    assert_eq!(tr.symbol.as_deref(), Some("SYM_A"), "trade portofolio membawa simbol asal");

    // Titik bar 1: posisi A dan B (5+5 lembar), kas habis (0).
    let p1 = res.equity_curve.iter().find(|p| p.ts == ts(1)).unwrap();
    assert_eq!(p1.position, 10.0);
    assert!((p1.cash - 0.0).abs() < 1e-6);

    // Akhir: kas 275 + nilai 2 posisi (B: 5*225=1125, C: 5*30=150) = 1550.
    let last = res.equity_curve.last().unwrap();
    assert_eq!(last.position, 10.0);
    assert!((last.cash - 275.0).abs() < 1e-6, "kas akhir: {}", last.cash);
    assert!((last.equity - 1550.0).abs() < 1e-6, "ekuitas akhir: {}", last.equity);
}


// ---- T1.4: acceptance scaling (entry 100, scale-in 50, exit menutup 150;
// PnL rata-rata tertimbang; scale-in tidak memakai slot baru) ----

#[test]
fn portfolio_scaling_acceptance_weighted_pnl() {
    let symbols: Vec<String> = vec!["SYM_A".into(), "SYM_B".into()];
    let series: Vec<BarSeries> = symbols.iter().map(|s| series(s)).collect();
    let selection = StrategySelection::Builtin {
        name: "buy_hold".into(),
        params: serde_json::json!({}),
    };
    let mut candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    for c in candidates.iter_mut() {
        c.signal.entry_long = vec![false; 8];
        c.signal.exit_long = vec![false; 8];
        c.signal.entry_short = vec![false; 8];
        c.signal.exit_short = vec![false; 8];
        c.signal.scale_in = None;
        c.signal.scale_out = None;
    }
    // SYM_A skor 2 (dapat slot), SYM_B skor 1 (ditolak karena max_open_positions=1).
    candidates[0].position_score = 2.0;
    candidates[1].position_score = 1.0;
    candidates[0].signal.entry_long[0] = true; // entry bar 1 @110
    candidates[0].signal.scale_in = Some(vec![false, false, true, false, false, false, false, false]); // scale-in bar 3 @120
    candidates[0].signal.position_amount = Some(vec![f64::NAN, f64::NAN, 6_000.0, f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN]); // 6000/120 = 50 lembar
    candidates[0].signal.exit_long[5] = true; // exit bar 6 @125
    candidates[1].signal.entry_long[0] = true; // B tidak dapat slot

    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_000_000.0;
    cfg.sizing = SizingModel::FixedShares { shares: 100.0 };
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.close_at_end = true;
    cfg.portfolio = Some(PortfolioConfig {
        max_open_positions: 1,
        ..Default::default()
    });
    let instrument = Instrument {
        symbol: "SYM".into(),
        name: None,
        exchange: "IDX".into(),
        currency: "IDR".into(),
        tz: "Asia/Jakarta".into(),
        lot_size: 1,
        tick_size: 1.0,
        use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates,
        &series,
        &instrument,
        &selection,
        &cfg,
        None,
        false,
        None,
    )
    .unwrap();

    // Dua leg untuk SYM_A; SYM_B tidak pernah entry (slot tetap 1 simbol).
    assert_eq!(res.trades.len(), 2, "dua leg trade A");
    assert!(res.trades.iter().all(|t| t.symbol.as_deref() == Some("SYM_A")));
    let leg1 = &res.trades[0];
    let leg2 = &res.trades[1];
    assert_eq!(leg1.qty, 100.0);
    assert_eq!(leg1.entry_price, 110.0);
    assert_eq!(leg1.exit_price, 125.0);
    assert_eq!(leg2.qty, 50.0);
    assert_eq!(leg2.entry_price, 120.0);
    assert_eq!(leg2.exit_price, 125.0);
    // Metadata leg untuk tampilan UI/report: 1/2 dan 2/2, avg entry tertimbang.
    assert_eq!(leg1.leg_index, Some(1));
    assert_eq!(leg1.leg_count, Some(2));
    assert_eq!(leg2.leg_index, Some(2));
    assert_eq!(leg2.leg_count, Some(2));
    let avg_expected = (110.0 * 100.0 + 120.0 * 50.0) / 150.0;
    assert!((leg1.avg_entry_price.unwrap() - avg_expected).abs() < 1e-9);
    assert!((leg2.avg_entry_price.unwrap() - avg_expected).abs() < 1e-9);
    // PnL: (125-110)*100 + (125-120)*50 = 1500 + 250 = 1750.
    assert!((leg1.pnl - 1500.0).abs() < 1e-9, "pnl leg1={}", leg1.pnl);
    assert!((leg2.pnl - 250.0).abs() < 1e-9, "pnl leg2={}", leg2.pnl);
    let total: f64 = res.trades.iter().map(|t| t.pnl).sum();
    assert!((total - 1750.0).abs() < 1e-9, "total pnl={total}");
    // Kas akhir: 1_000_000 - 11_000 - 6_000 + 125*150 = 1_001_750.
    let last = res.equity_curve.last().unwrap();
    assert!((last.equity - 1_001_750.0).abs() < 1e-6, "ekuitas akhir={}", last.equity);
}
use ab_core::BacktestMode;

// ---- T1.6: RawMulti menambah leg pada simbol yang sudah punya posisi ----

#[test]
fn portfolio_raw_multi_adds_leg_on_held_symbol() {
    let symbols: Vec<String> = vec!["SYM_A".into(), "SYM_B".into()];
    let series: Vec<BarSeries> = symbols.iter().map(|s| series(s)).collect();
    let selection = StrategySelection::Builtin {
        name: "buy_hold".into(),
        params: serde_json::json!({}),
    };
    let mut candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    for c in candidates.iter_mut() {
        c.signal.entry_long = vec![false; 8];
        c.signal.exit_long = vec![false; 8];
        c.signal.entry_short = vec![false; 8];
        c.signal.exit_short = vec![false; 8];
        c.signal.scale_in = None;
        c.signal.scale_out = None;
    }
    candidates[0].position_score = 2.0;
    candidates[1].position_score = 1.0;
    // A: entry bar 0 (exec bar 1 @110) dan entry lagi bar 2 (exec bar 3 @120).
    candidates[0].signal.entry_long[0] = true;
    candidates[0].signal.entry_long[2] = true;
    candidates[0].signal.exit_long[5] = true; // exit bar 6 @125
    // B: ingin entry bar 0 tapi slot penuh (A sudah pegang slot simbol).
    candidates[1].signal.entry_long[0] = true;

    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_000_000.0;
    cfg.sizing = SizingModel::FixedShares { shares: 100.0 };
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.close_at_end = true;
    cfg.portfolio = Some(PortfolioConfig {
        max_open_positions: 1,
        backtest_mode: BacktestMode::RawMulti,
        ..Default::default()
    });
    let instrument = Instrument {
        symbol: "SYM".into(),
        name: None,
        exchange: "IDX".into(),
        currency: "IDR".into(),
        tz: "Asia/Jakarta".into(),
        lot_size: 1,
        tick_size: 1.0,
        use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates,
        &series,
        &instrument,
        &selection,
        &cfg,
        None,
        false,
        None,
    )
    .unwrap();

    // RawMulti: entry kedua A menambah leg; B tetap tidak dapat slot.
    assert_eq!(res.trades.len(), 2, "dua leg A dari dua sinyal entry");
    assert!(res.trades.iter().all(|t| t.symbol.as_deref() == Some("SYM_A")));
    assert_eq!(res.trades[0].qty, 100.0);
    assert_eq!(res.trades[0].entry_price, 110.0);
    assert_eq!(res.trades[0].exit_price, 125.0);
    assert_eq!(res.trades[1].qty, 100.0);
    assert_eq!(res.trades[1].entry_price, 120.0);
    assert_eq!(res.trades[1].exit_price, 125.0);
    assert!((res.trades[0].pnl - 1500.0).abs() < 1e-9);
    assert!((res.trades[1].pnl - 500.0).abs() < 1e-9);
    let last = res.equity_curve.last().unwrap();
    assert!((last.equity - 1_002_000.0).abs() < 1e-6, "ekuitas akhir={}", last.equity);
}

// ---- T1.6: Rotational mengganti posisi terburuk ----

#[test]
fn portfolio_rotational_replaces_worst_held() {
    let symbols: Vec<String> = vec!["SYM_A".into(), "SYM_B".into(), "SYM_C".into()];
    let series: Vec<BarSeries> = symbols.iter().map(|s| series(s)).collect();
    let selection = StrategySelection::Builtin {
        name: "buy_hold".into(),
        params: serde_json::json!({}),
    };
    let mut candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    for c in candidates.iter_mut() {
        c.signal.entry_long = vec![false; 8];
        c.signal.exit_long = vec![false; 8];
        c.signal.entry_short = vec![false; 8];
        c.signal.exit_short = vec![false; 8];
        c.signal.scale_in = None;
        c.signal.scale_out = None;
    }
    // Skor statis: B=2, A=1, C=3. Bar 0: A dan B entry (C tidak) -> B,A terpilih.
    // Bar 2: C entry -> C (rank 1) menggantikan A (terburuk, rank 3) pada bar 3.
    candidates[0].position_score = 1.0; // SYM_A
    candidates[1].position_score = 2.0; // SYM_B
    candidates[2].position_score = 3.0; // SYM_C
    candidates[0].signal.entry_long[0] = true; // A
    candidates[1].signal.entry_long[0] = true; // B
    candidates[2].signal.entry_long[2] = true; // C (delay 1 -> eksekusi bar 3)

    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_500.0;
    cfg.sizing = SizingModel::FixedShares { shares: 5.0 };
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.close_at_end = false;
    cfg.portfolio = Some(PortfolioConfig {
        max_open_positions: 2,
        rotational: true,
        backtest_mode: BacktestMode::Rotational,
        ..Default::default()
    });
    let instrument = Instrument {
        symbol: "SYM".into(),
        name: None,
        exchange: "IDX".into(),
        currency: "IDR".into(),
        tz: "Asia/Jakarta".into(),
        lot_size: 1,
        tick_size: 1.0,
        use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates,
        &series,
        &instrument,
        &selection,
        &cfg,
        None,
        false,
        None,
    )
    .unwrap();

    // A harus di-exit paksa (rotasi) saat C masuk: A entry bar1@110 exit bar3@120, pnl 50.
    assert_eq!(res.trades.len(), 1, "A dirotasi keluar");
    let tr = &res.trades[0];
    assert_eq!(tr.symbol.as_deref(), Some("SYM_A"));
    assert_eq!(tr.entry_price, 110.0);
    assert_eq!(tr.exit_price, 120.0);
    assert!((tr.pnl - 50.0).abs() < 1e-9, "pnl A={}", tr.pnl);

    // Setelah rotasi (bar 3): cash = 1500 - 550(A) - 950(B) + 600(A exit) - 200(C entry) = 400.
    let p3 = res.equity_curve.iter().find(|p| p.ts == ts(3)).unwrap();
    assert!((p3.cash - 400.0).abs() < 1e-6, "cash bar3={}", p3.cash);
    assert_eq!(p3.position, 10.0, "B dan C masih terbuka");

    // Akhir: cash 400 + B(5*225=1125) + C(5*30=150) = 1675.
    let last = res.equity_curve.last().unwrap();
    assert!((last.cash - 400.0).abs() < 1e-6, "cash akhir={}", last.cash);
    assert!((last.equity - 1675.0).abs() < 1e-6, "ekuitas akhir={}", last.equity);
}

// ---- T1.6: worst_rank_held menolak penggantian di atas batas ----

#[test]
fn portfolio_worst_rank_held_blocks_replacement() {
    let symbols: Vec<String> = vec!["SYM_A".into(), "SYM_B".into(), "SYM_C".into()];
    let series: Vec<BarSeries> = symbols.iter().map(|s| series(s)).collect();
    let selection = StrategySelection::Builtin {
        name: "buy_hold".into(),
        params: serde_json::json!({}),
    };
    let mut candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    for c in candidates.iter_mut() {
        c.signal.entry_long = vec![false; 8];
        c.signal.exit_long = vec![false; 8];
        c.signal.entry_short = vec![false; 8];
        c.signal.exit_short = vec![false; 8];
        c.signal.scale_in = None;
        c.signal.scale_out = None;
    }
    // Skor: B=3 (rank 1), C=2 (rank 2), A=1 (rank 3).
    // Bar 0: A dan B entry -> B,A terpilih. Bar 2: B dan C sinyal entry.
    // C lebih baik dari A (terburuk held) sehingga rotasi AKAN mengganti A,
    // TETAPI worst_rank_held=1 hanya mengizinkan rank 1 -> C (rank 2) ditolak.
    candidates[0].position_score = 1.0; // SYM_A rank 3
    candidates[1].position_score = 3.0; // SYM_B rank 1
    candidates[2].position_score = 2.0; // SYM_C rank 2
    candidates[0].signal.entry_long[0] = true;
    candidates[1].signal.entry_long[0] = true;
    candidates[1].signal.entry_long[2] = true; // B tetap sinyal (sudah held)
    candidates[2].signal.entry_long[2] = true; // C kandidat pengganti

    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_500.0;
    cfg.sizing = SizingModel::FixedShares { shares: 5.0 };
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.close_at_end = false;
    cfg.portfolio = Some(PortfolioConfig {
        max_open_positions: 2,
        rotational: true,
        worst_rank_held: Some(1),
        backtest_mode: BacktestMode::Rotational,
        ..Default::default()
    });
    let instrument = Instrument {
        symbol: "SYM".into(),
        name: None,
        exchange: "IDX".into(),
        currency: "IDR".into(),
        tz: "Asia/Jakarta".into(),
        lot_size: 1,
        tick_size: 1.0,
        use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates,
        &series,
        &instrument,
        &selection,
        &cfg,
        None,
        false,
        None,
    )
    .unwrap();

    // C rank 2 > worst_rank_held 1 -> tidak boleh menggantikan A. Tidak ada trade.
    assert!(res.trades.is_empty(), "C tidak boleh menggantikan (rank buruk)");
    let last = res.equity_curve.last().unwrap();
    // A dan B masih terbuka: cash 0 + A(5*140=700) + B(5*225=1125) = 1825.
    assert!((last.equity - 1825.0).abs() < 1e-6, "ekuitas akhir={}", last.equity);
    assert_eq!(last.position, 10.0);
}

#[test]
fn portfolio_allow_position_shrinking_default_rejects_when_cash_insufficient() {
    // Kas 600, harga 100, mau 10 lembar (butuh 1000) => hanya 60% kas.
    // Default (allow_position_shrinking false) => entry ditolak.
    let symbols: Vec<String> = vec!["SYM_A".into()];
    let series: Vec<BarSeries> = vec![series("SYM_A")];
    let selection = StrategySelection::Builtin {
        name: "buy_hold".into(),
        params: serde_json::json!({}),
    };
    let mut candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    candidates[0].signal.entry_long = vec![false; 8];
    candidates[0].signal.entry_long[0] = true;
    candidates[0].signal.exit_long = vec![false; 8];

    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 600.0;
    cfg.sizing = SizingModel::FixedShares { shares: 10.0 };
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.close_at_end = true;
    cfg.portfolio = Some(PortfolioConfig {
        max_open_positions: 1,
        ..Default::default() // allow_position_shrinking default false
    });
    let instrument = Instrument {
        symbol: "SYM".into(), name: None, exchange: "IDX".into(), currency: "IDR".into(),
        tz: "Asia/Jakarta".into(), lot_size: 1, tick_size: 1.0, use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(candidates, &series, &instrument, &selection, &cfg, None, false, None).unwrap();
    assert_eq!(res.trades.len(), 0, "default harus tolak entry saat kas tidak cukup");
    assert!((res.equity_curve.last().unwrap().equity - 600.0).abs() < 1e-6);
}

#[test]
fn portfolio_allow_position_shrinking_shrinks_qty_to_cash() {
    // Kas 600, harga 100, mau 10 lembar (butuh 1000) => hanya 60% kas.
    // allow_position_shrinking true => qty dipotong ke 6 lembar (60%).
    let symbols: Vec<String> = vec!["SYM_A".into()];
    let series: Vec<BarSeries> = vec![series("SYM_A")];
    let selection = StrategySelection::Builtin {
        name: "buy_hold".into(),
        params: serde_json::json!({}),
    };
    let mut candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    candidates[0].signal.entry_long = vec![false; 8];
    candidates[0].signal.entry_long[0] = true;
    candidates[0].signal.exit_long = vec![false; 8];

    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 600.0;
    cfg.sizing = SizingModel::FixedShares { shares: 10.0 };
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.execution = ab_core::ExecutionTiming::SameClose; // isi di bar sinyal (harga 100) agar deterministik
    cfg.close_at_end = true;
    cfg.portfolio = Some(PortfolioConfig {
        max_open_positions: 1,
        allow_position_shrinking: true,
        ..Default::default()
    });
    let instrument = Instrument {
        symbol: "SYM".into(), name: None, exchange: "IDX".into(), currency: "IDR".into(),
        tz: "Asia/Jakarta".into(), lot_size: 1, tick_size: 1.0, use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(candidates, &series, &instrument, &selection, &cfg, None, false, None).unwrap();
    assert_eq!(res.trades.len(), 1, "harus entry dengan qty terpotong");
    let t = &res.trades[0];
    assert!((t.qty - 6.0).abs() < 1e-6, "qty harus 6 (60% dari 10), got {}", t.qty);
    assert!((t.entry_price - 100.0).abs() < 1e-6);
}

#[test]
fn portfolio_benchmark_and_manifest_meta() {
    // 3 simbol, 8 bar. Benchmark IHSG-like: naik 100 -> 170 (return 70%).
    let symbols: Vec<String> = vec!["SYM_A".into(), "SYM_B".into(), "SYM_C".into()];
    let mut series: Vec<BarSeries> = symbols.iter().map(|s| series(s)).collect();
    // Tandai data sebagai adjusted (seperti Yahoo adjusted).
    for s in &mut series {
        s.adjusted = true;
    }
    let selection = StrategySelection::Builtin {
        name: "buy_hold".into(),
        params: serde_json::json!({}),
    };
    let candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_000_000.0;
    cfg.sizing = SizingModel::FixedShares { shares: 1.0 };
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.close_at_end = false;
    cfg.portfolio = Some(PortfolioConfig {
        max_open_positions: 2,
        ..Default::default()
    });
    let instrument = Instrument {
        symbol: "PORT".into(),
        name: None,
        exchange: "IDX".into(),
        currency: "IDR".into(),
        tz: "Asia/Jakarta".into(),
        lot_size: 1,
        tick_size: 1.0,
        use_idx_tick_bands: false,
    };
    // Benchmark: 100,110,120,130,140,150,160,170 pada tanggal yang sama.
    let bench = BarSeries {
        symbol: "IHSG".into(),
        timeframe: "1D".into(),
        adjusted: true,
        bars: (0..8).map(|i| bar(i as i64, 100.0 + (i as f64) * 10.0)).collect(),
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates,
        &series,
        &instrument,
        &selection,
        &cfg,
        Some("yahoo".into()),
        true,
        Some(&bench),
    )
    .unwrap();

    // Benchmark return manual: 170/100 - 1 = 0.7
    let br = res.metrics.benchmark_return.expect("benchmark_return harus ada");
    assert!((br - 0.7).abs() < 1e-9, "benchmark_return={br}");
    // Alpha/beta/correlation harus terisi (ada benchmark).
    assert!(res.metrics.beta.is_some(), "beta harus ada");
    assert!(res.metrics.alpha.is_some(), "alpha harus ada");
    assert!(res.metrics.correlation.is_some(), "correlation harus ada");
    // Kurva ekuitas punya benchmark normalisasi.
    let first = res.equity_curve.first().unwrap().benchmark.unwrap();
    let last = res.equity_curve.last().unwrap().benchmark.unwrap();
    assert!((first - 1_000_000.0).abs() < 1e-6, "benchmark awal={first}");
    assert!((last - 1_700_000.0).abs() < 1e-6, "benchmark akhir={last}");
    // Manifest meta.
    assert!(res.manifest.adjusted, "manifest adjusted harus true");
    assert_eq!(res.manifest.data_source.as_deref(), Some("yahoo"));
    assert_eq!(res.manifest.benchmark_symbol.as_deref(), Some("IHSG"));
    assert!(res.manifest.benchmark_hash.is_some());
    // Statistik per simbol ikut hasil (3 simbol, termasuk yang tanpa trade).
    assert_eq!(res.symbol_stats.len(), 3);
    let c = res.symbol_stats.iter().find(|s| s.symbol == "SYM_C").unwrap();
    assert_eq!(c.trades, 0);
    assert_eq!(c.expectancy, 0.0);
    assert!(c.profit_factor.is_none());
    let total_net: f64 = res.symbol_stats.iter().map(|s| s.net_pnl).sum();
    let trades_net: f64 = res.trades.iter().map(|t| t.pnl).sum();
    assert!((total_net - trades_net).abs() < 1e-6);
}

#[test]
fn portfolio_trailing_ratchet_when_distance_widens() {
    let rows = [
        (10.0, 10.0, 10.0, 10.0),
        (100.0, 110.0, 99.0, 108.0),
        (108.0, 112.0, 106.0, 110.0),
        (106.0, 107.0, 100.0, 101.0),
        (101.0, 102.0, 100.0, 101.0),
    ];
    let ser = BarSeries {
        symbol: "SYM_T".into(),
        timeframe: "1D".into(),
        adjusted: false,
        bars: rows
            .iter()
            .enumerate()
            .map(|(i, (o, h, l, c))| Bar { ts: ts(i as i64), open: *o, high: *h, low: *l, close: *c, volume: 1_000.0 })
            .collect(),
    };
    let symbols = vec!["SYM_T".to_string()];
    let series = vec![ser];
    let selection = StrategySelection::Formula {
        code: "d = IIf(BarIndex() == 2, 30, 5); Buy = BarIndex() == 0; Sell = 0; ApplyStop(stopTypeTrailing, stopModePoint, d);".into(),
        params: Default::default(),
    };
    let candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_000_000.0;
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.close_at_end = false;
    cfg.portfolio = Some(PortfolioConfig { max_open_positions: 1, ..Default::default() });
    let instrument = Instrument {
        symbol: "SYM".into(),
        name: None,
        exchange: "IDX".into(),
        currency: "IDR".into(),
        tz: "Asia/Jakarta".into(),
        lot_size: 1,
        tick_size: 1.0,
        use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates, &series, &instrument, &selection, &cfg, None, false, None,
    )
    .unwrap();
    assert_eq!(res.trades.len(), 1);
    assert_eq!(res.trades[0].exit_reason, "trailing_stop");
    assert!((res.trades[0].exit_price - 105.0).abs() < 1e-9, "exit {}", res.trades[0].exit_price);
    assert_eq!(res.trades[0].exit_ts, ts(3));
}

#[test]
fn portfolio_limit_order_skips_untouched_symbol_and_fills_touched() {
    let symbols: Vec<String> = vec!["SYM_A".into(), "SYM_B".into()];
    let series: Vec<BarSeries> = symbols.iter().map(|s| series(s)).collect();
    let selection = StrategySelection::Formula {
        code: "Buy = BarIndex() == 0; BuyOrderType = 1; BuyLimitPrice = Close * 1.01; Sell = BarIndex() == 3;".into(),
        params: Default::default(),
    };
    let candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_000_000.0;
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.sizing = SizingModel::FixedShares { shares: 10.0 };
    cfg.close_at_end = false;
    cfg.portfolio = Some(PortfolioConfig { max_open_positions: 2, ..Default::default() });
    let instrument = Instrument {
        symbol: "SYM".into(), name: None, exchange: "IDX".into(), currency: "IDR".into(),
        tz: "Asia/Jakarta".into(), lot_size: 1, tick_size: 1.0, use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates, &series, &instrument, &selection, &cfg, None, false, None,
    )
    .unwrap();
    // Hanya SYM_B yang limit-nya tersentuh (limit 202, bar1 low 185).
    assert_eq!(res.trades.len(), 1, "trades={:?}", res.trades);
    let tr = &res.trades[0];
    assert_eq!(tr.symbol.as_deref(), Some("SYM_B"));
    assert!((tr.entry_price - 190.0).abs() < 1e-9, "entry {}", tr.entry_price); // gap di bawah limit -> open
    assert!((tr.exit_price - 220.0).abs() < 1e-9, "exit {}", tr.exit_price); // bar4 open
    assert!((tr.pnl - 300.0).abs() < 1e-6, "pnl {}", tr.pnl);
    let ob = res.orders.iter().find(|o| o.symbol.as_deref() == Some("SYM_B") && o.purpose == "entry").unwrap();
    assert_eq!(ob.state, OrderState::Filled);
    assert_eq!(ob.order_type, OrderType::Limit);
    let oa = res.orders.iter().find(|o| o.symbol.as_deref() == Some("SYM_A") && o.purpose == "entry").unwrap();
    assert_eq!(oa.state, OrderState::Expired);
}

#[test]
fn portfolio_partial_fill_entry_gtc_fills_across_bars() {
    let symbols: Vec<String> = vec!["SYM_A".into()];
    let series: Vec<BarSeries> = symbols.iter().map(|s| series(s)).collect();
    let selection = StrategySelection::Formula {
        code: "SetOption(\"AllowPartialFills\", 1); SetOption(\"MaxVolumePercent\", 10); \
               SetOption(\"TimeInForce\", 1); \
               Buy = BarIndex() == 0; BuyOrderType = 1; BuyLimitPrice = Close * 1.05; \
               Sell = BarIndex() == 3;".into(),
        params: Default::default(),
    };
    let candidates = generate_symbol_signals(&symbols, &selection, &series).unwrap();
    let mut cfg = BacktestConfig::default();
    cfg.initial_cash = 1_000_000.0;
    cfg.commission = CommissionModel::None;
    cfg.slippage = SlippageModel::None;
    cfg.sizing = SizingModel::FixedShares { shares: 150.0 };
    cfg.close_at_end = false;
    cfg.portfolio = Some(PortfolioConfig { max_open_positions: 1, ..Default::default() });
    let instrument = Instrument {
        symbol: "SYM".into(), name: None, exchange: "IDX".into(), currency: "IDR".into(),
        tz: "Asia/Jakarta".into(), lot_size: 1, tick_size: 1.0, use_idx_tick_bands: false,
    };
    let res = ab_engine::portfolio::run_backtest_portfolio(
        candidates, &series, &instrument, &selection, &cfg, None, false, None,
    )
    .unwrap();
    // Tiap fill/leg dicatat sebagai trade portofolio (2 leg: 100 + 50).
    assert_eq!(res.trades.len(), 2, "trades={:?}", res.trades);
    let total_qty: f64 = res.trades.iter().map(|t| t.qty).sum();
    let total_pnl: f64 = res.trades.iter().map(|t| t.pnl).sum();
    assert!((total_qty - 150.0).abs() < 1e-9, "qty {total_qty}");
    for tr in &res.trades {
        assert!((tr.entry_price - 105.0).abs() < 1e-6, "entry {}", tr.entry_price);
        assert!((tr.exit_price - 115.0).abs() < 1e-9, "exit {}", tr.exit_price);
    }
    assert!((total_pnl - 1500.0).abs() < 1e-6, "pnl {total_pnl}");
    let oe = res.orders.iter().find(|o| o.purpose == "entry").unwrap();
    assert_eq!(oe.state, OrderState::Filled);
    assert_eq!(oe.fills.len(), 2);
    assert_eq!(oe.fills[0].qty, 100.0);
    assert_eq!(oe.fills[1].qty, 50.0);
}
