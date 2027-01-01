use ab_core::{Bar, BarSeries, StrategySelection};
use ab_strategy::{
    generate_symbol_signals_with_run, generate_with_ctx, RunState,
};
use std::collections::{BTreeMap, HashMap};

fn day_ms(day: i64) -> i64 {
    day * 86_400_000
}

fn bars_dates(dates: &[i64], closes: &[f64]) -> Vec<Bar> {
    dates
        .iter()
        .zip(closes.iter())
        .map(|(ts, c)| Bar {
            ts: *ts,
            open: *c - 0.5,
            high: *c + 1.0,
            low: *c - 1.0,
            close: *c,
            volume: 1000.0 + *c,
        })
        .collect()
}

fn ser(sym: &str, dates: &[i64], closes: &[f64]) -> BarSeries {
    BarSeries::new(sym, false, bars_dates(dates, closes))
}

fn formula(code: &str) -> StrategySelection {
    StrategySelection::Formula {
        code: code.into(),
        params: BTreeMap::new(),
    }
}

fn ctx_of(series: &[BarSeries]) -> HashMap<String, BarSeries> {
    let mut m = HashMap::new();
    for s in series {
        m.insert(s.symbol.to_ascii_uppercase(), s.clone());
    }
    m
}

#[test]
fn foreign_aligns_forward_fill_and_no_lookahead() {
    let base = ser("BASE", &[day_ms(10), day_ms(30), day_ms(50)], &[100.0, 101.0, 102.0]);
    let f1 = ser("FOR", &[day_ms(0), day_ms(20), day_ms(40), day_ms(60)], &[1.0, 2.0, 3.0, 4.0]);
    let f2 = ser("FOR", &[day_ms(0), day_ms(20), day_ms(40), day_ms(60)], &[1.0, 2.0, 3.0, 999.0]);
    let mut run = RunState::default();
    let code = r#"F = Foreign("FOR", "C"); Buy = F > 1.5; Overlay = F;"#;
    let sig = generate_with_ctx(&formula(code), "BASE", &base.bars, Some(&ctx_of(&[base.clone(), f1.clone()])), &mut run).unwrap();
    let ov = sig.series.get("OVERLAY").unwrap();
    assert_eq!(ov, &vec![1.0, 2.0, 3.0]);
    assert_eq!(sig.entry_long, vec![false, true, true]);
    // Perubahan data foreign di timestamp setelah bar base terakhir tidak boleh mempengaruhi (no lookahead).
    let sig2 = generate_with_ctx(&formula(code), "BASE", &base.bars, Some(&ctx_of(&[base.clone(), f2])), &mut run).unwrap();
    assert_eq!(sig2.series.get("OVERLAY").unwrap(), &vec![1.0, 2.0, 3.0]);
    // Data base berubah tidak mempengaruhi nilai foreign.
    let base2 = ser("BASE", &[day_ms(10), day_ms(30), day_ms(50)], &[50.0, 60.0, 70.0]);
    let sig3 = generate_with_ctx(&formula(code), "BASE", &base2.bars, Some(&ctx_of(&[base2.clone(), f1])), &mut run).unwrap();
    assert_eq!(sig3.series.get("OVERLAY").unwrap(), &vec![1.0, 2.0, 3.0]);
    // Sebelum bar pertama foreign = NaN.
    let base_early = ser("BASE", &[day_ms(5), day_ms(15), day_ms(25)], &[1.0, 2.0, 3.0]);
    let f3 = ser("FOR", &[day_ms(10), day_ms(20)], &[7.0, 9.0]);
    let code2 = r#"F = Foreign("FOR", "C"); Overlay = F;"#;
    let sig4 = generate_with_ctx(&formula(code2), "BASE", &base_early.bars, Some(&ctx_of(&[base_early.clone(), f3])), &mut run).unwrap();
    let ov4 = sig4.series.get("OVERLAY").unwrap();
    assert!(ov4[0].is_nan());
    assert_eq!(ov4[1], 7.0);
    assert_eq!(ov4[2], 9.0);
    // Forward-fill celah tanggal.
    let base_gap = ser("BASE", &[day_ms(10), day_ms(20), day_ms(30)], &[1.0, 2.0, 3.0]);
    let f4 = ser("FOR", &[day_ms(10), day_ms(30)], &[7.0, 9.0]);
    let sig5 = generate_with_ctx(&formula(code2), "BASE", &base_gap.bars, Some(&ctx_of(&[base_gap.clone(), f4])), &mut run).unwrap();
    assert_eq!(sig5.series.get("OVERLAY").unwrap(), &vec![7.0, 7.0, 9.0]);
}

#[test]
fn foreign_fields_default_and_missing_symbol_warning() {
    let base = ser("BASE", &[day_ms(10), day_ms(20)], &[100.0, 101.0]);
    let f = ser("FOR", &[day_ms(10), day_ms(20)], &[10.0, 20.0]);
    let mut run = RunState::default();
    let code = r#"FH = Foreign("FOR", "High"); FO = Foreign("FOR", 0); M = Foreign("NOPE", "C", 42); Overlay = FH + FO + M;"#;
    let sig = generate_with_ctx(&formula(code), "BASE", &base.bars, Some(&ctx_of(&[base.clone(), f.clone()])), &mut run).unwrap();
    // High = close+1 => [11,21]; Open = close-0.5 => [9.5,19.5]; missing default 42.
    let ov = sig.series.get("OVERLAY").unwrap();
    assert_eq!(ov, &vec![11.0 + 9.5 + 42.0, 21.0 + 19.5 + 42.0]);
    assert!(run.warnings.iter().any(|w| w.contains("NOPE")), "{:?}", run.warnings);
    // Missing tanpa default -> NaN dan Buy false.
    let mut run2 = RunState::default();
    let sig2 = generate_with_ctx(&formula(r#"Buy = Foreign("NOPE", "C") > 0;"#), "BASE", &base.bars, Some(&ctx_of(&[base.clone()])), &mut run2).unwrap();
    assert!(!sig2.entry_long.iter().any(|x| *x));
    assert!(run2.warnings.iter().any(|w| w.contains("NOPE")));
}

#[test]
fn set_foreign_replaces_ohlcv_and_restores() {
    let base = ser("BASE", &[day_ms(10), day_ms(20), day_ms(30)], &[100.0, 101.0, 102.0]);
    let f = ser("FOR", &[day_ms(10), day_ms(20), day_ms(30)], &[10.0, 20.0, 30.0]);
    let mut run = RunState::default();
    let code = r#"
SetForeign("FOR");
A = C;
HH = High;
SetForeign();
B = C;
OverlayA = A; OverlayB = B; OverlayH = HH;
"#;
    let sig = generate_with_ctx(&formula(code), "BASE", &base.bars, Some(&ctx_of(&[base.clone(), f.clone()])), &mut run).unwrap();
    assert_eq!(sig.series.get("OVERLAYA").unwrap(), &vec![10.0, 20.0, 30.0]);
    assert_eq!(sig.series.get("OVERLAYH").unwrap(), &vec![11.0, 21.0, 31.0]);
    assert_eq!(sig.series.get("OVERLAYB").unwrap(), &vec![100.0, 101.0, 102.0]);
    // SetForeign dengan field override
    let sig2 = generate_with_ctx(&formula("SetForeign(\"FOR\", \"V\"); OO = C; OverlayO = OO;"), "BASE", &base.bars, Some(&ctx_of(&[base.clone(), f.clone()])), &mut run).unwrap();
    assert_eq!(sig2.series.get("OVERLAYO").unwrap(), &vec![1010.0, 1020.0, 1030.0]);
    // Simbol tidak ada -> error runtime berbaris/kolom
    let err = generate_with_ctx(&formula("SetForeign(\"NOPE\"); Buy = C > 0;"), "BASE", &base.bars, Some(&ctx_of(&[base.clone()])), &mut run).unwrap_err().to_string();
    assert!(err.contains("baris 1") && err.contains("NOPE"), "{err}");
}

#[test]
fn static_vars_shared_across_symbols_and_reset_between_runs() {
    let a = ser("A", &[day_ms(10), day_ms(20)], &[10.0, 20.0]);
    let b = ser("B", &[day_ms(10), day_ms(20)], &[1.0, 2.0]);
    let symbols = vec!["A".to_string(), "B".to_string()];
    let series = vec![a.clone(), b.clone()];
    let code = r#"
if (Name() == "A") { } // no-op placeholder; gunakan perbandingan via C
"#;
    let _ = code;
    // Simbol A menyimpan nilai; simbol B membaca.
    let code_both = r#"
StaticVarSet("sum", C);
StaticVarAdd("acc", 1);
StaticVarSetText("label", "hello");
Buy = C > 0;
"#;
    let strat = formula(code_both);
    let mut run = RunState::default();
    let _ = generate_symbol_signals_with_run(&symbols, &strat, &series, &mut run).unwrap();
    // B overwrote "sum" dengan C milik B; akumulasi acc = 1+1 = 2.
    match run.static_vars.get("acc") {
        Some(ab_strategy::StaticVarValue::Value(ab_strategy::Value::Scalar(x))) => assert_eq!(*x, 2.0),
        other => panic!("acc={other:?}"),
    }
    match run.static_vars.get("label") {
        Some(ab_strategy::StaticVarValue::Text(t)) => assert_eq!(t, "hello"),
        other => panic!("label={other:?}"),
    }
    // Run baru di-reset.
    let mut run2 = RunState::default();
    let _ = generate_symbol_signals_with_run(&symbols, &strat, &series, &mut run2).unwrap();
    match run2.static_vars.get("acc") {
        Some(ab_strategy::StaticVarValue::Value(ab_strategy::Value::Scalar(x))) => assert_eq!(*x, 2.0),
        other => panic!("acc2={other:?}"),
    }
    // StaticVarGet/GetAt/SetAt/Inc/Remove + cross-symbol.
    let mut run3 = RunState::default();
    let f1 = formula(r#"
x = C * 2;
StaticVarSet("x", x);
StaticVarInc("n", 5);
Buy = 1;
"#);
    generate_with_ctx(&f1, "A", &a.bars, Some(&ctx_of(&series)), &mut run3).unwrap();
    let f2 = formula(r#"
Y = StaticVarGet("x");
vv = StaticVarGetAt("x", 1);
ww = StaticVarGetAt("n", 0);
StaticVarSetAt("x", 0, 99);
zz = StaticVarGet("x");
StaticVarRemove("n");
gone = StaticVarGet("n");
O1 = Y; O2 = vv; O3 = ww; O4 = zz; O5 = gone;
"#);
    let sig = generate_with_ctx(&f2, "B", &b.bars, Some(&ctx_of(&series)), &mut run3).unwrap();
    assert_eq!(sig.series.get("O1").unwrap(), &vec![20.0, 40.0]);
    assert_eq!(sig.series.get("O2").unwrap(), &vec![40.0, 40.0]);
    assert_eq!(sig.series.get("O3").unwrap(), &vec![5.0, 5.0]);
    assert_eq!(sig.series.get("O4").unwrap(), &vec![99.0, 40.0]);
    assert_eq!(sig.series.get("O5").unwrap(), &vec![0.0, 0.0]);
}

#[test]
fn add_to_composite_accumulates_and_foreign_reads_virtual_symbol() {
    let a = ser("A", &[day_ms(10), day_ms(20)], &[10.0, 20.0]);
    let b = ser("B", &[day_ms(10), day_ms(20)], &[1.0, 2.0]);
    let out = ser("OUT", &[day_ms(10), day_ms(20)], &[100.0, 100.0]);
    let series = vec![a.clone(), b.clone(), out.clone()];
    let mut run = RunState::default();
    let atc = formula(r#"AddToComposite(C, "~COMP", "C", atcFlagEnableInBacktest); Buy = 1;"#);
    generate_with_ctx(&atc, "A", &a.bars, Some(&ctx_of(&series)), &mut run).unwrap();
    generate_with_ctx(&atc, "B", &b.bars, Some(&ctx_of(&series)), &mut run).unwrap();
    let read = formula(r#"F = Foreign("~COMP", "C"); Overlay = F; Buy = F > 0;"#);
    let sig = generate_with_ctx(&read, "OUT", &out.bars, Some(&ctx_of(&series)), &mut run).unwrap();
    assert_eq!(sig.series.get("OVERLAY").unwrap(), &vec![11.0, 22.0]);
    // Flags explore saat action backtest: tidak menulis.
    let mut run2 = RunState::default();
    let atc_explore = formula(r#"AddToComposite(C, "~X", "C", atcFlagEnableInExplore); Buy = 1;"#);
    generate_with_ctx(&atc_explore, "A", &a.bars, Some(&ctx_of(&series)), &mut run2).unwrap();
    assert!(!run2.composites.contains_key("~X"));
    // Field O dan H terpisah.
    let mut run3 = RunState::default();
    let atc2 = formula(r#"AddToComposite(O, "~C2", "O", 0); AddToComposite(H, "~C2", "H", 0); Buy = 1;"#);
    generate_with_ctx(&atc2, "A", &a.bars, Some(&ctx_of(&series)), &mut run3).unwrap();
    assert!((run3.composites["~C2"].fields["O"][&day_ms(10)] - 9.5).abs() < 1e-9);
    assert!((run3.composites["~C2"].fields["H"][&day_ms(10)] - 11.0).abs() < 1e-9);
}

#[test]
fn scan_filter_explore_columns_sort_and_plot() {
    let dates: Vec<i64> = (0..30).map(|i| day_ms(10 + i)).collect();
    let closes: Vec<f64> = (0..30).map(|i| {
        if i < 10 { 100.0 - i as f64 } else { 90.0 + (i - 10) as f64 * 3.0 }
    }).collect();
    let base = ser("BASE", &dates, &closes);
    let mut run = RunState::default();
    run.action = 4.0; // actionExplore
    let code = r#"
fast = MA(C, 5);
slow = MA(C, 12);
Filter = Cross(fast, slow);
AddColumn(C, "Close", 1.2);
AddTextColumn("rising", "Note", 1.0);
SetSortColumns("-Close");
Plot(fast, "FastMA", colorRed, styleLine);
PlotShapes(Cross(fast, slow) * shapeUpArrow, colorGreen, 0, Filter);
"#;
    let sig = generate_with_ctx(&formula(code), "BASE", &base.bars, None, &mut run).unwrap();
    let filter = sig.filter.as_ref().unwrap();
    assert!(filter.iter().any(|x| *x));
    assert_eq!(sig.columns.len(), 1);
    assert_eq!(sig.columns[0].name, "Close");
    assert_eq!(sig.columns[0].values.len(), 30);
    assert_eq!(sig.columns[0].values[0], 100.0);
    assert_eq!(sig.text_columns[0].name, "Note");
    assert_eq!(sig.text_columns[0].values[0], "rising");
    assert_eq!(sig.sort_columns, vec![("Close".to_string(), false)]);
    assert!(sig.series.contains_key("FASTMA"));
    assert!(!sig.plot_shapes.is_empty());
    // Status constants dan string literal.
    let mut run2 = RunState::default();
    let sig2 = generate_with_ctx(&formula(r#"is_explore = Status("action") == actionExplore; Buy = is_explore;"#), "BASE", &base.bars, None, &mut run2).unwrap();
    assert!(!sig2.entry_long.iter().any(|x| *x)); // default actionBacktest (5) bukan explore (4)
    let mut run3 = RunState::default();
    run3.action = 4.0;
    let sig3 = generate_with_ctx(&formula(r#"Buy = Status("action") == actionExplore;"#), "BASE", &base.bars, None, &mut run3).unwrap();
    assert!(sig3.entry_long.iter().all(|x| *x));
}
