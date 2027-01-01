use super::*;
use ab_core::{time, Bar};
use std::collections::BTreeMap;

fn mk_bars(closes: &[f64]) -> Vec<Bar> {
    let base = time::parse_date_ms("2020-01-01").unwrap();
    closes
        .iter()
        .enumerate()
        .map(|(i, c)| Bar {
            ts: base + (i as i64) * 86_400_000,
            open: *c,
            high: *c + 1.0,
            low: *c - 1.0,
            close: *c,
            volume: 1000.0 + i as f64,
        })
        .collect()
}

fn bools(sig: &SignalSet, key: &str) -> Vec<bool> {
    match key {
        "buy" => sig.entry_long.clone(),
        "sell" => sig.exit_long.clone(),
        "short" => sig.entry_short.clone(),
        "cover" => sig.exit_short.clone(),
        _ => panic!("key"),
    }
}

#[test]
fn loop_index_assign_if_compound() {
    let bars = mk_bars(&[8.0, 9.0, 10.0, 11.0, 12.0, 9.0, 8.0]);
    let code = r#"
out = 0;
s = 0;
for (i = 0; i < BarCount; i++) {
    if (C[i] > 9) { s += 1; } else { s -= 1; }
    out[i] = s;
}
Buy = out > 0;
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert_eq!(bools(&sig, "buy"), vec![false, false, false, false, true, false, false]);
    let out = sig.series.get("OUT").expect("overlay OUT");
    assert_eq!(out, &vec![-1.0, -2.0, -1.0, 0.0, 1.0, 0.0, -1.0]);
}

#[test]
fn while_break_continue_and_index_promote() {
    let bars = mk_bars(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    let code = r#"
Buy = 0;
Buy[2] = 1;
Mark = 0;
i = 0;
while (i < BarCount) {
    i++;
    if (i == 1) { continue; }
    if (i == 4) { break; }
    Mark[i] = i * 10;
}
Sell[1] = 1;
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert_eq!(bools(&sig, "buy"), vec![false, false, true, false, false, false]);
    assert_eq!(bools(&sig, "sell"), vec![false, true, false, false, false, false]);
    let mark = sig.series.get("MARK").unwrap();
    // i=1 lanjut sebelum assignment; i=2 -> 20, i=3 -> 30, i=4 break.
    assert_eq!(mark, &vec![0.0, 0.0, 20.0, 30.0, 0.0, 0.0]);
}

#[test]
fn user_functions_and_optimize_inside_function() {
    let bars = mk_bars(&[10.0, 9.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 13.0, 12.0, 11.0, 10.0, 9.0]);
    let code = r#"
function Above(x, n) {
    return x > n;
}
function Trend() {
    p = Optimize("p", 2, 1, 5, 1);
    return MA(C, p) > 10;
}
Buy = Above(C, 10) AND (Cross(MA(C, 2), MA(C, 4)) OR Trend());
Sell = NOT Above(C, 10);
"#;
    let declared = formula_params(code).unwrap();
    assert_eq!(declared.len(), 1);
    assert_eq!(declared[0].name, "p");
    let sig = eval_formula(code, &bars).unwrap();
    assert_eq!(sig.entry_long.len(), bars.len());
    assert!(sig.entry_long.iter().any(|x| *x));
    assert!(sig.exit_long.iter().any(|x| *x));

    let mut params = BTreeMap::new();
    params.insert("p".to_string(), 5.0);
    let sig5 = eval_formula_with_params(code, &bars, &params).unwrap();
    assert!(sig5.entry_long.len() == bars.len());
}

#[test]
fn ternary_power_keywords_block_comment() {
    let bars = mk_bars(&[5.0, 10.0, 15.0]);
    let code = r#"
/* komentar blok
   beberapa baris */
x = 2 ^ 3 ^ 2;        // right-assoc = 512
y = -2 ^ 2;           // = -(2^2) = -4
Buy = x == 512 AND y == -4 OR NOT (C > 100);
Sell = C > 10 ? 1 : 0;
z = C >= 10 && C <= 15;
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert_eq!(bools(&sig, "buy"), vec![true, true, true]);
    assert_eq!(bools(&sig, "sell"), vec![false, false, true]);
    assert_eq!(sig.series.get("Z").unwrap(), &vec![0.0, 1.0, 1.0]);
}

#[test]
fn phase2_builtins_series() {
    let bars = mk_bars(&[10.0, 11.0, 12.0, 13.0, 12.0, 11.0, 10.0, 11.0, 12.0, 13.0]);
    let code = r#"
s = Sum(C, 3);
r = ROC(C, 1);
e = ExRem(C > 12, C < 12);
f = Flip(C > 12, C < 12);
vw = ValueWhen(C > 12, C, 1);
hs = HighestSince(C > 12, C, 1);
bs = BarsSince(C > 12);
lg = Log(Exp(2));
lg10 = Log10(1000);
pw = Pow(2, 10);
bt = Between(C, 10, 13);
k = StochK(3);
ad = ADX(3);
d = DEMA(C, 2);
bb = BBandTop(C, 5, 2);
yr = Year();
mo = Month();
dy = Day();
wd = DayOfWeek();
dn = DateNum();
lv = LastValue(C);
bi = BarIndex();
Buy = lg > 1.99 AND lg10 == 3 AND pw == 1024 AND bt AND lv == 13 AND bi[9] == 9;
"#;
    let sig = eval_formula(code, &bars).unwrap();
    let s = sig.series.get("S").unwrap();
    assert!(s[0].is_nan() && s[1].is_nan());
    assert_eq!(s[2], 33.0);
    let r = sig.series.get("R").unwrap();
    assert!(r[0].is_nan());
    assert!((r[1] - 10.0).abs() < 1e-9);
    let e = sig.series.get("E").unwrap();
    assert_eq!(e, &vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    let f = sig.series.get("F").unwrap();
    assert_eq!(f, &vec![0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    let vw = sig.series.get("VW").unwrap();
    assert!(vw[2].is_nan());
    assert_eq!(vw[3], 13.0);
    assert_eq!(vw[8], 13.0);
    assert_eq!(sig.series.get("HS").unwrap()[4], 13.0);
    assert_eq!(sig.series.get("BS").unwrap()[4], 1.0);
    assert_eq!(sig.series.get("WD").unwrap()[0], 3.0); // Rabu
    assert_eq!(sig.series.get("WD").unwrap()[4], 0.0); // Minggu
    assert_eq!(sig.series.get("DN").unwrap()[0], 20200101.0);
    assert!(sig.series.get("K").unwrap()[9].is_finite());
    assert!(sig.series.get("AD").unwrap()[9].is_finite());
    assert!(sig.series.get("BB").unwrap()[9].is_finite());
    assert!(bools(&sig, "buy").iter().all(|x| *x));
}

#[test]
fn scalar_expression_and_barssince_latest() {
    let bars = mk_bars(&[1.0, 2.0, 3.0, 4.0]);
    let code = r#"
cnt = 0;
for (i = 0; i < BarCount; i++) { cnt = cnt + 1; }
Buy = cnt == BarCount AND LastValue(C) == 4;
x = 5;
x /= 2;
x -= 0.5;
x *= 4;
x++;
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert!(bools(&sig, "buy").iter().all(|x| *x));
    assert_eq!(sig.series.get("X").unwrap()[3], 9.0);
}

#[test]
fn errors_have_line_and_column() {
    let bars = mk_bars(&[1.0, 2.0, 3.0]);
    let e = eval_formula("Buy = 1;\nFoo = Bar + 1;", &bars).unwrap_err().to_string();
    assert!(e.contains("baris 2"), "pesan: {e}");
    assert!(e.contains("kolom"), "pesan: {e}");
    assert!(e.contains("Bar"), "pesan: {e}");

    let e2 = eval_formula("/* tidak ditutup\nBuy = 1;", &bars).unwrap_err().to_string();
    assert!(e2.contains("baris 1"), "pesan: {e2}");

    let e3 = eval_formula("Buy = IIf(C > 1, 1, 0);\nif (C > 1) { Buy = 1; }", &bars)
        .unwrap_err()
        .to_string();
    assert!(e3.contains("IIf"), "pesan: {e3}");

    assert!(eval_formula("   ", &bars).is_err());
    assert!(eval_formula("x = ;", &bars).is_err());
    assert!(eval_formula("for (i = 0; i < 3; i++ { }", &bars).is_err());
    assert!(eval_formula("function F(a) { return a; }\nfunction f(a) { return a; }\nBuy = 1;", &bars).is_err());
    assert!(eval_formula("function MA(a) { return a; }\nBuy = 1;", &bars).is_err());
}

#[test]
fn break_continue_return_outside_context_error() {
    let bars = mk_bars(&[1.0, 2.0, 3.0]);
    assert!(eval_formula("break; Buy = 1;", &bars).is_err());
    assert!(eval_formula("continue; Buy = 1;", &bars).is_err());
    assert!(eval_formula("Buy = 1; return 1;", &bars).is_err());
    assert!(eval_formula("function F() { x = 1; }\nBuy = F();", &bars).is_err());
    assert!(eval_formula("function F(a) { return a + 1; }\nBuy = F(1, 2);", &bars).is_err());
}

#[test]
fn phase3_directives_collected_and_validated() {
    use crate::{StopKind, StopMode};
    let bars = mk_bars(&[10.0, 11.0, 12.0, 13.0, 12.0]);
    let code = r#"
Buy = BarIndex() == 0;
Sell = 0;
ApplyStop(stopTypeLoss, stopModePercent, 8, True);
ApplyStop(stopTypeTrailing, stopModePoint, ATR(2));
ApplyStop(stopTypeProfit, stopModePercent, 20);
ApplyStop(stopTypeNBar, stopModeBars, 5);
SetTradeDelays(2, 1, 0, 0);
SetOption("InitialEquity", 5000000);
SetOption("RoundLotSize", 1);
BuyPrice = Open;
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert_eq!(sig.directives.trade_delays, Some([2, 1, 0, 0]));
    assert_eq!(sig.directives.initial_equity, Some(5_000_000.0));
    assert_eq!(sig.directives.round_lot_size, Some(1));
    assert_eq!(sig.directives.stops.len(), 4);
    assert_eq!(sig.directives.stops[0].kind, StopKind::Loss);
    assert_eq!(sig.directives.stops[0].mode, StopMode::Percent);
    assert!((sig.directives.stops[0].amount[0] - 8.0).abs() < 1e-12);
    assert_eq!(sig.directives.stops[1].kind, StopKind::Trailing);
    assert_eq!(sig.directives.stops[1].mode, StopMode::Point);
    assert!(sig.directives.stops[1].amount[0].is_nan());
    assert!(sig.directives.stops[1].amount[4].is_finite());
    assert_eq!(sig.directives.stops[2].kind, StopKind::Profit);
    assert_eq!(sig.directives.stops[3].kind, StopKind::NBar);
    assert_eq!(sig.directives.stops[3].mode, StopMode::Bars);
    let bp = sig.buy_price.as_ref().unwrap();
    assert_eq!(bp[0], 10.0);
    assert!(sig.series.get("BUYPRICE").is_none());

    // stopModeDisable menghapus stop bertipe sama.
    let sig2 = eval_formula(
        "ApplyStop(stopTypeLoss, stopModePercent, 5); ApplyStop(stopTypeLoss, stopModeDisable, 0); Buy = 1;",
        &bars,
    )
    .unwrap();
    assert!(sig2.directives.stops.is_empty());

    // Validasi direktif.
    assert!(eval_formula("SetOption(\"FuturesMode\", 1); Buy = 1;", &bars).is_ok());
    assert!(eval_formula("SetOption(\"AccountMargin\", 150); Buy = 1;", &bars).is_err());
    assert!(eval_formula("SetOption(\"CommissionMode\", 5); Buy = 1;", &bars).is_err());
    assert!(eval_formula("ApplyStop(stopTypeLoss, stopModeBars, 5); Buy = 1;", &bars).is_err());
    assert!(eval_formula("ApplyStop(stopTypeLoss, stopModePercent, 150); Buy = 1;", &bars).is_err());
    assert!(eval_formula("SetOption(\"InitialEquity\", 0); Buy = 1;", &bars).is_err());
    assert!(eval_formula("SetTradeDelays(1, 1); Buy = 1;", &bars).is_err());
    assert!(eval_formula("ApplyStop(stopTypeLoss, stopModePercent, 5, True, False, 1); Buy = 1;", &bars).is_ok());
}

#[test]
fn index_compound_assignment_and_increment() {
    let bars = mk_bars(&[1.0, 2.0, 3.0, 4.0]);
    let code = r#"
acc = 0;
for (i = 0; i < BarCount; i++) { acc[i] = C[i] * 10; }
acc[0] += 5;
acc[1] -= 5;
acc[2] *= 2;
acc[3] /= 2;
acc[1]++;
acc[2]--;
Buy = acc[0] == 15 AND acc[1] == 16 AND acc[2] == 59 AND acc[3] == 20;
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert!(bools(&sig, "buy").iter().all(|x| *x));
    assert_eq!(sig.series.get("ACC").unwrap(), &vec![15.0, 16.0, 59.0, 20.0]);
}

#[test]
fn scale_in_scale_out_variables_become_signal_fields_not_overlays() {
    let bars = mk_bars(&[10.0, 11.0, 12.0, 13.0, 14.0]);
    let code = r#"
Buy = C == 10;
Sell = C == 14;
ScaleIn[2] = 1;
ScaleOut[3] = 1;
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert_eq!(
        sig.scale_in.as_ref().unwrap(),
        &vec![false, false, true, false, false]
    );
    assert_eq!(
        sig.scale_out.as_ref().unwrap(),
        &vec![false, false, false, true, false]
    );
    assert!(!sig.series.contains_key("SCALEIN"));
    assert!(!sig.series.contains_key("SCALEOUT"));
    // Tanpa variabel scaling: tetap None (perilaku lama).
    let sig2 = eval_formula("Buy = C == 10;", &bars).unwrap();
    assert!(sig2.scale_in.is_none());
    assert!(sig2.scale_out.is_none());
}

#[test]
fn apply_stop_trailing_activation_floor_parsed() {
    use crate::{StopKind, StopMode};
    let bars = mk_bars(&[10.0, 11.0, 12.0, 13.0, 12.0]);
    let code = r#"
Buy = BarIndex() == 0;
Sell = 0;
ApplyStop(stopTypeTrailing, stopModePoint, 5, 1, 0, 0, 0, 0, 12);
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert_eq!(sig.directives.stops.len(), 1);
    let s = &sig.directives.stops[0];
    assert_eq!(s.kind, StopKind::Trailing);
    assert_eq!(s.mode, StopMode::Point);
    assert_eq!(s.activation_floor, Some(12.0));

    // Tanpa argumen ke-9 -> None; melebihi 9 argumen ditolak.
    let sig2 = eval_formula("Buy = 1; ApplyStop(stopTypeTrailing, stopModePoint, 5);", &bars).unwrap();
    assert_eq!(sig2.directives.stops[0].activation_floor, None);
    assert!(eval_formula("Buy = 1; ApplyStop(stopTypeTrailing, stopModePoint, 5, 1, 0, 0, 0, 0, 10, 99);", &bars).is_err());
    assert!(eval_formula("Buy = 1; ApplyStop(stopTypeTrailing, stopModePoint, 5, 1, 0, 0, 0, 0, -1);", &bars).is_err());
}


#[test]
fn optimizer_directives_parsed_and_validated() {
    let bars = mk_bars(&[10.0, 11.0, 12.0, 13.0, 14.0]);
    let code = r#"
function Config() {
    OptimizerSetEngine("spso");
    OptimizerSetOption("Runs", 2);
    OptimizerSetOption("MaxEval", 150);
    return 1;
}
Config();
fast = Optimize("fast", 2, 1, 5, 1);
Buy = C > MA(C, fast);
"#;
    let sig = eval_formula(code, &bars).unwrap();
    assert_eq!(sig.directives.optimizer_engine.as_deref(), Some("spso"));
    assert_eq!(sig.directives.optimizer_options.get("Runs"), Some(&2.0));
    assert_eq!(sig.directives.optimizer_options.get("MaxEval"), Some(&150.0));

    // argumen salah tipe -> error baris/kolom
    let e1 = eval_formula("OptimizerSetEngine(123); Buy = 1;", &bars).unwrap_err().to_string();
    assert!(e1.contains("baris 1"), "{e1}");
    let e2 = eval_formula("OptimizerSetOption(\"Runs\", \"x\"); Buy = 1;", &bars).unwrap();
    assert_eq!(e2.directives.optimizer_option_strings.get("Runs").map(|s| s.as_str()), Some("x"));
    let e3 = eval_formula("OptimizerSetOption(1, 2); Buy = 1;", &bars).unwrap_err().to_string();
    assert!(e3.contains("string"), "{e3}");

    // direktif di dalam if dan loop
    let code2 = "if (1) { OptimizerSetEngine(\"cmae\"); } for (i = 0; i < 1; i++) { OptimizerSetOption(\"Runs\", 3); } Buy = 1;";
    let sig2 = eval_formula(code2, &bars).unwrap();
    assert_eq!(sig2.directives.optimizer_engine.as_deref(), Some("cmae"));
    assert_eq!(sig2.directives.optimizer_options.get("Runs"), Some(&3.0));

    // formula tanpa direktif tidak berubah
    let sig3 = eval_formula("Buy = C > 0;", &bars).unwrap();
    assert!(sig3.directives.optimizer_engine.is_none());
    assert!(sig3.directives.optimizer_options.is_empty());
}
