use ab_core::*;
use ab_engine::custom::SingleCustomHost;
use ab_engine::portfolio::run_backtest_portfolio;
use ab_engine::{run_backtest, run_backtest_with_series, BacktestResult};
use ab_strategy::backtester::BacktesterHost;
use ab_strategy::{generate_symbol_signals, SignalSet};
use std::collections::BTreeMap;

fn synth(n: usize) -> Vec<Bar> {
    let start = time::parse_date_ms("2020-01-02").unwrap();
    let mut bars = Vec::new();
    let mut p = 1000.0;
    for i in 0..n {
        let w = ((i as f64) / 7.0).sin() * 0.03 + ((i as f64) / 3.0).sin() * 0.015;
        p *= 1.0 + w + 0.0005;
        bars.push(Bar {
            ts: start + i as i64 * 86_400_000,
            open: p * 0.999,
            high: p * 1.012,
            low: p * 0.988,
            close: p,
            volume: 1_000_000.0,
        });
    }
    bars
}

fn cfg() -> BacktestConfig {
    BacktestConfig {
        initial_cash: 100_000_000.0,
        commission: CommissionModel::Percent { buy_pct: 0.15, sell_pct: 0.25, min_fee: 0.0 },
        benchmark: None,
        ..Default::default()
    }
}

fn formula(code: &str) -> StrategySelection {
    StrategySelection::Formula { code: code.into(), params: BTreeMap::new() }
}

const SIGNALS: &str = r#"
fast = MA(C, 4);
slow = MA(C, 9);
Buy = Cross(fast, slow);
Sell = Cross(slow, fast);
ApplyStop(stopTypeLoss, stopModePercent, 5);
PositionSize = -60;
"#;

const SCRIPT_BT: &str = r#"
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        bo.HandleStops();
        bo.ProcessTradeSignals(i);
    }
    bo.PostProcess();
}
"#;

const SCRIPT_PF: &str = r#"
if (Status("action") == actionPortfolio) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        bo.HandleStops();
        bo.ProcessTradeSignals(i);
    }
    bo.PostProcess();
}
"#;

fn assert_same(a: &BacktestResult, b: &BacktestResult) {
    assert_eq!(a.trades.len(), b.trades.len(), "jumlah trade beda");
    for (x, y) in a.trades.iter().zip(b.trades.iter()) {
        assert_eq!(x.entry_ts, y.entry_ts);
        assert_eq!(x.exit_ts, y.exit_ts);
        assert!((x.entry_price - y.entry_price).abs() < 1e-9);
        assert!((x.exit_price - y.exit_price).abs() < 1e-9);
        assert!((x.pnl - y.pnl).abs() < 1e-6, "pnl {} vs {}", x.pnl, y.pnl);
        assert!((x.qty - y.qty).abs() < 1e-9);
    }
    assert_eq!(a.equity_curve.len(), b.equity_curve.len());
    for (x, y) in a.equity_curve.iter().zip(b.equity_curve.iter()) {
        assert!((x.equity - y.equity).abs() < 1e-4, "equity {} vs {}", x.equity, y.equity);
    }
    assert!((a.metrics.final_equity - b.metrics.final_equity).abs() < 1e-4);
}

#[test]
fn custom_backtester_single_equivalent_to_default_engine() {
    let bars = synth(200);
    let inst = Instrument::idx("SYM");
    let default_code = SIGNALS.to_string();
    let custom_code = format!("{SIGNALS}\n{SCRIPT_BT}");
    let a = run_backtest("SYM", &inst, &bars, &formula(&default_code), &cfg(), None, false, None).unwrap();
    let b = run_backtest("SYM", &inst, &bars, &formula(&custom_code), &cfg(), None, false, None).unwrap();
    assert!(a.trades.len() > 2, "fixture harus menghasilkan trade: {}", a.trades.len());
    assert_same(&a, &b);
}

#[test]
fn custom_single_script_skip_bar_and_idempotent_process() {
    let bars = synth(60);
    let inst = Instrument::idx("SYM");
    let code = r#"
Buy = BarIndex() == 10;
Sell = BarIndex() == 20;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        bo.ProcessTradeSignals(i);
        bo.ProcessTradeSignals(i);
    }
    bo.PostProcess();
}
"#;
    let r = run_backtest("SYM", &inst, &bars, &formula(code), &cfg(), None, false, None).unwrap();
    assert_eq!(r.trades.len(), 1);
    assert_eq!(r.trades[0].entry_ts, bars[11].ts);
    // Idempotensi ProcessTradeSignals: trade tetap 1 (tidak dobel).
    let skip_code = r#"
Buy = BarIndex() == 10;
Sell = BarIndex() == 20;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        if (i != 10) { bo.ProcessTradeSignals(i); }
    }
    bo.PostProcess();
}
"#;
    let r2 = run_backtest("SYM", &inst, &bars, &formula(skip_code), &cfg(), None, false, None).unwrap();
    assert_eq!(r2.trades.len(), 0, "melewati sinyal bar 10 harus mencegah entry");
}

#[test]
fn custom_single_low_level_entertrade_and_iteration_and_metrics() {
    let bars = synth(20);
    let inst = Instrument::idx("SYM");
    let mut c = cfg();
    c.commission = CommissionModel::None;
    c.slippage = SlippageModel::None;
    let code = r#"
Buy = 0; Sell = 0;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        bo.ProcessTradeSignals(i);
        if (i == 5) { bo.EnterTrade("SYM", C, 300, 1); }
        if (i == 8) { bo.ExitTrade("SYM", C, 300); }
    }
    bo.PostProcess();
    cnt = 0;
    t = bo.GetFirstTrade();
    while (IsObject(t)) { cnt++; last = t.PnL; t = bo.GetNextTrade(); }
    AddCustomMetric("sumx", 10, combineSum);
    AddCustomMetric("sumx", 5, combineSum);
    AddCustomMetric("maxx", 3, combineMax);
    AddCustomMetric("maxx", 9, combineMax);
    AddCustomMetric("avgx", 2, combineAvg);
    AddCustomMetric("avgx", 4, combineAvg);
    AddCustomMetric("lastx", 7, combineLast);
    AddCustomMetric("tradecnt", cnt, combineLast);
    AddCustomMetric("stats_trades", bo.Stats.NumTrades, combineLast);
    AddCustomMetric("lastpnl", last, combineLast);
}
"#;
    let r = run_backtest("SYM", &inst, &bars, &formula(code), &c, None, false, None).unwrap();
    assert_eq!(r.trades.len(), 1);
    assert_eq!(r.trades[0].qty, 300.0);
    assert!((r.trades[0].entry_price - bars[5].close).abs() < 1e-9);
    assert!((r.trades[0].exit_price - bars[8].close).abs() < 1e-9);
    let expected_pnl = (bars[8].close - bars[5].close) * 300.0;
    assert!((r.trades[0].pnl - expected_pnl).abs() < 1e-6);
    assert_eq!(r.custom_metrics.get("sumx"), Some(&15.0));
    assert_eq!(r.custom_metrics.get("maxx"), Some(&9.0));
    assert!((r.custom_metrics["avgx"] - 3.0).abs() < 1e-9);
    assert_eq!(r.custom_metrics.get("lastx"), Some(&7.0));
    assert_eq!(r.custom_metrics.get("tradecnt"), Some(&1.0));
    assert_eq!(r.custom_metrics.get("stats_trades"), Some(&1.0));
    assert!((r.custom_metrics["lastpnl"] - expected_pnl).abs() < 1e-6);

    // Iterasi GetFirstTrade/GetNextTrade tanpa duplikat pada banyak trade.
    let mut c2 = cfg();
    c2.commission = CommissionModel::None;
    c2.slippage = SlippageModel::None;
    let code2 = format!(r#"
{SIGNALS}
{SCRIPT_BT}
if (Status("action") == actionBacktest) {{
    bo = GetBacktesterObject();
    cnt = 0;
    t = bo.GetFirstTrade();
    while (IsObject(t)) {{ cnt++; t = bo.GetNextTrade(); }}
    AddCustomMetric("iter", cnt, combineLast);
}}
"#);
    let bars2 = synth(120);
    let r2 = run_backtest("SYM", &inst, &bars2, &formula(&code2), &c2, None, false, None).unwrap();
    assert_eq!(r2.custom_metrics.get("iter"), Some(&(r2.trades.len() as f64)));

    // EnterTrade ditolak bila kas tidak cukup (100 @100 dengan kas 5000).
    let mut c3 = BacktestConfig::default();
    c3.initial_cash = 5_000.0;
    c3.commission = CommissionModel::None;
    c3.slippage = SlippageModel::None;
    c3.benchmark = None;
    let code3 = r#"
Buy = 0; Sell = 0;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    bo.ProcessTradeSignals(0);
    filled = bo.EnterTrade("SYM", 100, 100, 1);
    AddCustomMetric("filled", filled, combineLast);
    bo.PostProcess();
}
"#;
    let r3 = run_backtest("SYM", &inst, &bars, &formula(code3), &c3, None, false, None).unwrap();
    assert_eq!(r3.custom_metrics.get("filled"), Some(&0.0));
    assert_eq!(r3.trades.len(), 0);

    // Properti read-only dan method tak dikenal -> error runtime berbaris/kolom.
    let code4 = r#"
Buy = 0;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    bo.Cash = 1;
}
"#;
    let err = run_backtest("SYM", &inst, &bars, &formula(code4), &c3, None, false, None).unwrap_err().to_string();
    assert!(err.to_string().contains("read-only"), "{err}");
    let code5 = r#"
Buy = 0;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.MethodAcak();
}
"#;
    let err2 = run_backtest("SYM", &inst, &bars, &formula(code5), &c3, None, false, None).unwrap_err().to_string();
    assert!(err2.contains("tidak dikenal"), "{err2}");
}

#[test]
fn custom_backtester_portfolio_equivalent_to_default_and_skip_bar() {
    let bars = synth(120);
    let symbols: Vec<String> = vec!["AAA".into(), "BBB".into(), "CCC".into()];
    let series: Vec<BarSeries> = symbols
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut b = bars.clone();
            // variasi harga per simbol agar ranking berbeda
            for (k, bar) in b.iter_mut().enumerate() {
                let scale = 1.0 + 0.05 * i as f64 + 0.01 * ((k as f64) / 5.0 + i as f64).sin();
                bar.open *= scale;
                bar.high *= scale;
                bar.low *= scale;
                bar.close *= scale;
            }
            BarSeries::new(s.clone(), false, b)
        })
        .collect();
    let inst = Instrument::idx("AAA");
    let mut cf = cfg();
    cf.portfolio = Some(PortfolioConfig { max_open_positions: 2, ..Default::default() });
    let default_strat = formula(SIGNALS);
    let custom_strat = formula(&format!("{SIGNALS}\n{SCRIPT_PF}"));
    let cands = generate_symbol_signals(&symbols, &default_strat, &series).unwrap();
    let a = run_backtest_portfolio(cands, &series, &inst, &default_strat, &cf, None, false, None).unwrap();
    let cands2 = generate_symbol_signals(&symbols, &custom_strat, &series).unwrap();
    let b = run_backtest_portfolio(cands2, &series, &inst, &custom_strat, &cf, None, false, None).unwrap();
    assert!(!a.trades.is_empty(), "fixture harus menghasilkan trade");
    assert_same(&a, &b);

    // Skip ProcessTradeSignals pada bar 0..10 -> sinyal Buy bar 2 tidak pernah diproses.
    let skip_strat = formula(r#"
Buy = BarIndex() == 2;
Sell = BarIndex() == 20;
PositionSize = -30;
if (Status("action") == actionPortfolio) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        if (i > 10) { bo.ProcessTradeSignals(i); }
    }
    bo.PostProcess();
}
"#);
    let cands3 = generate_symbol_signals(&symbols, &skip_strat, &series).unwrap();
    let c = run_backtest_portfolio(cands3, &series, &inst, &skip_strat, &cf, None, false, None).unwrap();
    assert!(c.trades.is_empty(), "tidak boleh ada entry bila bar sinyal dilewati");
}

#[test]
fn custom_single_matches_with_foreign_context_and_warnings() {
    let base_bars = synth(40);
    let inst = Instrument::idx("BASE");
    let f = BarSeries::new("FOR", false, synth(40));
    let code = r#"
F = Foreign("FOR", "C");
Buy = BarIndex() == 2 AND F > 0;
Sell = BarIndex() == 6;
if (Status("action") == actionBacktest) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) { bo.ProcessTradeSignals(i); }
    bo.PostProcess();
}
"#;
    let r = run_backtest_with_series("BASE", &inst, &base_bars, &formula(code), &cfg(), None, false, None, &[f]).unwrap();
    assert_eq!(r.trades.len(), 1);
}

#[test]
fn host_entertrade_partial_shrink_and_cancel() {
    let bars = synth(10);
    let inst = Instrument::idx("SYM");
    let mut sig = SignalSet {
        entry_long: vec![false; 10],
        exit_long: vec![false; 10],
        entry_short: vec![false; 10],
        exit_short: vec![false; 10],
        position_pct: None,
        position_amount: None,
        buy_price: None,
        sell_price: None,
        short_price: None,
        cover_price: None,
        scale_in: None,
        scale_out: None,
        buy_order_type: None,
        sell_order_type: None,
        short_order_type: None,
        cover_order_type: None,
        buy_limit_price: None,
        buy_stop_price: None,
        sell_limit_price: None,
        sell_stop_price: None,
        short_limit_price: None,
        short_stop_price: None,
        cover_limit_price: None,
        cover_stop_price: None,
        directives: Default::default(),
        series: BTreeMap::new(),
        filter: None,
        columns: Vec::new(),
        text_columns: Vec::new(),
        sort_columns: Vec::new(),
        plot_shapes: Vec::new(),
    };
    let _ = &mut sig;
    // gunakan formula kosong lewat generate untuk mendapatkan SignalSet
    let bars_vec = bars.clone();
    let sig = ab_strategy::generate(&formula("Buy = 0; Sell = 0;"), &bars_vec).unwrap();
    let mut c = BacktestConfig::default();
    c.initial_cash = 15_000.0;
    c.commission = CommissionModel::None;
    c.slippage = SlippageModel::None;
    c.benchmark = None;
    let mut host = SingleCustomHost::new("SYM", &inst, &bars, sig, &formula("Buy=0;"), &c, None, false, None, Vec::new());
    host.pre_process().unwrap();
    host.process_trade_signals(0).unwrap();
    // 200 lembar @100 = 20.000 > kas 15.000; shrink ke 100 lembar (10.000).
    let filled = host.enter_trade("SYM", 100.0, 200.0, true).unwrap();
    assert_eq!(filled, 100.0);
    // Exit sebagian 40 lembar.
    let exited = host.exit_trade("SYM", 110.0, 40.0).unwrap();
    assert_eq!(exited, 40.0);
    let _ = &mut host;
}
