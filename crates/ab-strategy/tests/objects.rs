use ab_core::{Bar, StrategySelection};
use ab_strategy::{generate, RunState};
use std::collections::BTreeMap;

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| Bar {
            ts: 1_600_000_000_000 + i as i64 * 86_400_000,
            open: 100.0 + i as f64,
            high: 101.0 + i as f64,
            low: 99.0 + i as f64,
            close: 100.0 + i as f64,
            volume: 1000.0,
        })
        .collect()
}

#[test]
fn object_properties_methods_and_errors() {
    let bars = bars(10);
    let code = r#"
function f(x) { return x * 2; }
o.x = 1;
o.y = o.f(o.x);
Out = o.y;
if (Status("action") == actionPortfolio) { Out = 999; }
"#;
    let sig = generate(&StrategySelection::Formula { code: code.into(), params: BTreeMap::new() }, &bars).unwrap();
    assert_eq!(sig.series.get("OUT").unwrap()[0], 2.0);
    assert_eq!(sig.series.get("OUT").unwrap()[9], 2.0);

    // method tidak dikenal -> error dengan baris/kolom
    let bad = "o.x = 1; o.tidakAda(); Buy = 1;";
    let err = generate(&StrategySelection::Formula { code: bad.into(), params: BTreeMap::new() }, &bars).unwrap_err().to_string();
    assert!(err.contains("baris 1") && err.contains("method"), "{err}");

    // objek generik pass-by-reference
    let code2 = r#"
function bump(obj) { obj.x = obj.x + 5; return obj.x; }
o.x = 1;
r = bump(o);
Out = o.x + r;
"#;
    let sig2 = generate(&StrategySelection::Formula { code: code2.into(), params: BTreeMap::new() }, &bars).unwrap();
    assert_eq!(sig2.series.get("OUT").unwrap()[0], 6.0 + 6.0);

    // Status constants & undetected branch
    let mut run = RunState::default();
    run.action = 6.0;
    let code3 = "Buy = Status(\"action\") == actionPortfolio;";
    let sig3 = ab_strategy::eval_formula_ctx(code3, "X", &bars, &BTreeMap::new(), &Default::default(), &mut run).unwrap();
    assert!(sig3.entry_long.iter().all(|x| *x));
}
