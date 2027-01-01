//! Fungsi bawaan AFL-like (indikator, matematika, waktu, utilitas seri).

use super::eval::{as_series, const_period, const_val, Value, Vm};
use super::err;
use crate::StrategyError;
use ab_core::time;
use ab_indicators as ta;
use std::rc::Rc;

fn vs(v: Vec<f64>) -> Value {
    Value::Series(Rc::new(v))
}

fn arity(
    args: &[Value],
    min: usize,
    max: usize,
    name: &str,
    line: usize,
    col: usize,
) -> Result<(), StrategyError> {
    if args.len() < min || args.len() > max {
        Err(err(
            line,
            col,
            format!(
                "fungsi {name} butuh {}..{} argumen (diberikan {})",
                min,
                max,
                args.len()
            ),
        ))
    } else {
        Ok(())
    }
}

fn period(v: &Value, what: &str, line: usize, col: usize) -> Result<usize, StrategyError> {
    const_period(v, what).map_err(|e| {
        let msg = e.to_string();
        let msg = msg.strip_prefix("kesalahan formula: ").unwrap_or(&msg);
        err(line, col, msg.to_string())
    })
}

fn scalar(v: &Value, what: &str, line: usize, col: usize) -> Result<f64, StrategyError> {
    const_val(v, what).map_err(|e| {
        let msg = e.to_string();
        let msg = msg.strip_prefix("kesalahan formula: ").unwrap_or(&msg);
        err(line, col, msg.to_string())
    })
}

fn map1(v: &Value, f: impl Fn(f64) -> f64) -> Value {
    match v {
        Value::Scalar(x) => Value::Scalar(f(*x)),
        Value::Series(a) => vs(a.iter().map(|x| f(*x)).collect()),
        Value::Str(_) | Value::Object(_) => Value::Scalar(f64::NAN),
    }
}

fn bool_f(b: bool) -> f64 {
    if b {
        1.0
    } else {
        0.0
    }
}

fn nth_arg(args: &[Value], idx: usize, default: usize, what: &str, line: usize, col: usize) -> Result<usize, StrategyError> {
    match args.get(idx) {
        None => Ok(default),
        Some(v) => {
            let x = scalar(v, what, line, col)?;
            let r = x.round();
            if r < 1.0 || r > 100_000.0 {
                Err(err(line, col, format!("{what} harus bulat positif")))
            } else {
                Ok(r as usize)
            }
        }
    }
}

fn time_series(vm: &Vm, f: impl Fn(i64) -> f64) -> Value {
    vs(vm.ts.iter().map(|ts| f(*ts)).collect())
}

fn ymd(ts: i64) -> (i64, i64, i64) {
    let days = ts.div_euclid(86_400_000);
    time::civil_from_days(days)
}

/// Return `None` bila nama bukan fungsi bawaan.
pub fn call_builtin(
    vm: &mut Vm,
    up: &str,
    name: &str,
    args: &[Value],
    line: usize,
    col: usize,
) -> Result<Option<Value>, StrategyError> {
    let n = vm.n;
    let out: Value = match up {
        "MA" | "SMA" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::sma(&src, p))
        }
        "EMA" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::ema(&src, p))
        }
        "WMA" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::wma(&src, p))
        }
        "DEMA" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::dema(&src, p))
        }
        "TEMA" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::tema(&src, p))
        }
        "WILDERS" | "SMMA" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::wilder(&src, p))
        }
        "RSI" => {
            arity(args, 1, 2, name, line, col)?;
            if args.len() == 1 {
                let p = period(&args[0], "periode", line, col)?;
                vs(ta::rsi(&vm.c, p))
            } else {
                let src = as_series(&args[0], n);
                let p = period(&args[1], "periode", line, col)?;
                vs(ta::rsi(&src, p))
            }
        }
        "ATR" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            vs(ta::atr(&vm.h, &vm.l, &vm.c, p))
        }
        "HHV" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::hhv(&src, p))
        }
        "LLV" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::llv(&src, p))
        }
        "REF" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let s = scalar(&args[1], "shift", line, col)?;
            if !s.is_finite() || s < 0.0 || s.round() > 10_000.0 {
                return Err(err(line, col, "Ref: shift harus >= 0"));
            }
            vs(ta::shift(&src, s.round() as usize))
        }
        "CROSS" | "CROSSUP" => {
            arity(args, 2, 2, name, line, col)?;
            let a = as_series(&args[0], n);
            let b = as_series(&args[1], n);
            vs(ta::cross_up(&a, &b).iter().map(|x| bool_f(*x)).collect())
        }
        "CROSSDOWN" => {
            arity(args, 2, 2, name, line, col)?;
            let a = as_series(&args[0], n);
            let b = as_series(&args[1], n);
            vs(ta::cross_down(&a, &b).iter().map(|x| bool_f(*x)).collect())
        }
        "IIF" => {
            arity(args, 3, 3, name, line, col)?;
            let c = as_series(&args[0], n);
            let a = as_series(&args[1], n);
            let b = as_series(&args[2], n);
            vs((0..n)
                .map(|i| {
                    if c[i].is_finite() && c[i] != 0.0 {
                        a[i]
                    } else {
                        b[i]
                    }
                })
                .collect())
        }
        "ABS" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.abs())
        }
        "MAX" => {
            arity(args, 2, 2, name, line, col)?;
            let a = as_series(&args[0], n);
            let b = as_series(&args[1], n);
            vs((0..n).map(|i| a[i].max(b[i])).collect())
        }
        "MIN" => {
            arity(args, 2, 2, name, line, col)?;
            let a = as_series(&args[0], n);
            let b = as_series(&args[1], n);
            vs((0..n).map(|i| a[i].min(b[i])).collect())
        }
        "STDDEV" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::stddev(&src, p))
        }
        "MACD" => {
            arity(args, 2, 3, name, line, col)?;
            let f = period(&args[0], "fast", line, col)?;
            let s = period(&args[1], "slow", line, col)?;
            let sg = if args.len() >= 3 {
                period(&args[2], "signal", line, col)?
            } else {
                9
            };
            let (line_v, _signal, _hist) = ta::macd(&vm.c, f, s, sg);
            vs(line_v)
        }
        "MACDSIGNAL" => {
            arity(args, 2, 3, name, line, col)?;
            let f = period(&args[0], "fast", line, col)?;
            let s = period(&args[1], "slow", line, col)?;
            let sg = if args.len() >= 3 {
                period(&args[2], "signal", line, col)?
            } else {
                9
            };
            let (_line_v, signal, _hist) = ta::macd(&vm.c, f, s, sg);
            vs(signal)
        }
        "MACDHIST" => {
            arity(args, 2, 3, name, line, col)?;
            let f = period(&args[0], "fast", line, col)?;
            let s = period(&args[1], "slow", line, col)?;
            let sg = if args.len() >= 3 {
                period(&args[2], "signal", line, col)?
            } else {
                9
            };
            let (_line_v, _signal, hist) = ta::macd(&vm.c, f, s, sg);
            vs(hist)
        }
        "SUM" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::sum(&src, p))
        }
        "CUM" => {
            arity(args, 1, 1, name, line, col)?;
            let src = as_series(&args[0], n);
            vs(ta::cum(&src))
        }
        "ROC" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::roc(&src, p))
        }
        "MOM" => {
            arity(args, 2, 2, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            vs(ta::mom(&src, p))
        }
        "CCI" => {
            arity(args, 1, 2, name, line, col)?;
            if args.len() == 1 {
                let p = period(&args[0], "periode", line, col)?;
                let tp: Vec<f64> = (0..n).map(|i| (vm.h[i] + vm.l[i] + vm.c[i]) / 3.0).collect();
                vs(ta::cci(&tp, p))
            } else {
                let src = as_series(&args[0], n);
                let p = period(&args[1], "periode", line, col)?;
                vs(ta::cci(&src, p))
            }
        }
        "STOCHK" => {
            arity(args, 1, 2, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            let smooth = if args.len() >= 2 {
                period(&args[1], "smooth", line, col)?
            } else {
                1
            };
            vs(ta::stoch_k(&vm.h, &vm.l, &vm.c, p, smooth))
        }
        "STOCHD" => {
            arity(args, 1, 3, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            let smooth = if args.len() >= 2 {
                period(&args[1], "smooth", line, col)?
            } else {
                1
            };
            let d = if args.len() >= 3 {
                period(&args[2], "Dperiod", line, col)?
            } else {
                3
            };
            vs(ta::stoch_d(&vm.h, &vm.l, &vm.c, p, smooth, d))
        }
        "ADX" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            let (a, _, _) = ta::adx(&vm.h, &vm.l, &vm.c, p);
            vs(a)
        }
        "PLUSDI" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            let (_, a, _) = ta::adx(&vm.h, &vm.l, &vm.c, p);
            vs(a)
        }
        "MINUSDI" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            let (_, _, a) = ta::adx(&vm.h, &vm.l, &vm.c, p);
            vs(a)
        }
        "MFI" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            vs(ta::mfi(&vm.h, &vm.l, &vm.c, &vm.v, p))
        }
        "OBV" => {
            arity(args, 0, 0, name, line, col)?;
            vs(ta::obv(&vm.c, &vm.v))
        }
        "TRIX" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            vs(ta::trix(&vm.c, p))
        }
        "WILLIAMSPERCENTR" | "WILLR" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            vs(ta::williams_r(&vm.h, &vm.l, &vm.c, p))
        }
        "BBANDTOP" | "BBANDBOT" | "BBANDMID" => {
            arity(args, 2, 3, name, line, col)?;
            let src = as_series(&args[0], n);
            let p = period(&args[1], "periode", line, col)?;
            let mult = if args.len() >= 3 {
                scalar(&args[2], "deviasi", line, col)?
            } else {
                2.0
            };
            let (upper, mid, lower) = ta::bollinger(&src, p, mult);
            let chosen = if up == "BBANDTOP" {
                upper
            } else if up == "BBANDMID" {
                mid
            } else {
                lower
            };
            vs(chosen)
        }
        "DONCHIANTOP" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            vs(ta::hhv(&vm.h, p))
        }
        "DONCHIANBOT" => {
            arity(args, 1, 1, name, line, col)?;
            let p = period(&args[0], "periode", line, col)?;
            vs(ta::llv(&vm.l, p))
        }
        "VALUEWHEN" => {
            arity(args, 2, 3, name, line, col)?;
            let cond = as_series(&args[0], n);
            let src = as_series(&args[1], n);
            let nth = nth_arg(args, 2, 1, "n", line, col)?;
            vs(ta::value_when(&cond, &src, nth))
        }
        "BARSSINCE" => {
            arity(args, 1, 1, name, line, col)?;
            let cond = as_series(&args[0], n);
            vs(ta::bars_since(&cond))
        }
        "HIGHESTSINCE" => {
            arity(args, 2, 3, name, line, col)?;
            let cond = as_series(&args[0], n);
            let src = as_series(&args[1], n);
            let nth = nth_arg(args, 2, 1, "n", line, col)?;
            vs(ta::highest_since(&cond, &src, nth))
        }
        "LOWESTSINCE" => {
            arity(args, 2, 3, name, line, col)?;
            let cond = as_series(&args[0], n);
            let src = as_series(&args[1], n);
            let nth = nth_arg(args, 2, 1, "n", line, col)?;
            vs(ta::lowest_since(&cond, &src, nth))
        }
        "EXREM" => {
            arity(args, 2, 2, name, line, col)?;
            let a = as_series(&args[0], n);
            let b = as_series(&args[1], n);
            vs(ta::ex_rem(&a, &b))
        }
        "FLIP" => {
            arity(args, 2, 2, name, line, col)?;
            let a = as_series(&args[0], n);
            let b = as_series(&args[1], n);
            vs(ta::flip(&a, &b))
        }
        "LOG" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.ln())
        }
        "LOG10" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.log10())
        }
        "EXP" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.exp())
        }
        "SQRT" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.sqrt())
        }
        "FLOOR" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.floor())
        }
        "CEIL" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.ceil())
        }
        "ROUND" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.round())
        }
        "SIGN" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| {
                if x > 0.0 {
                    1.0
                } else if x < 0.0 {
                    -1.0
                } else {
                    0.0
                }
            })
        }
        "SIN" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.sin())
        }
        "COS" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.cos())
        }
        "TAN" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| x.tan())
        }
        "POW" => {
            arity(args, 2, 2, name, line, col)?;
            let a = as_series(&args[0], n);
            let b = as_series(&args[1], n);
            vs((0..n).map(|i| a[i].powf(b[i])).collect())
        }
        "BETWEEN" => {
            arity(args, 3, 3, name, line, col)?;
            let x = as_series(&args[0], n);
            let lo = as_series(&args[1], n);
            let hi = as_series(&args[2], n);
            vs((0..n)
                .map(|i| bool_f(x[i].is_finite() && x[i] >= lo[i] && x[i] <= hi[i]))
                .collect())
        }
        "ISNAN" => {
            arity(args, 1, 1, name, line, col)?;
            map1(&args[0], |x| bool_f(!x.is_finite()))
        }
        "YEAR" => {
            arity(args, 0, 0, name, line, col)?;
            time_series(vm, |ts| ymd(ts).0 as f64)
        }
        "MONTH" => {
            arity(args, 0, 0, name, line, col)?;
            time_series(vm, |ts| ymd(ts).1 as f64)
        }
        "DAY" => {
            arity(args, 0, 0, name, line, col)?;
            time_series(vm, |ts| ymd(ts).2 as f64)
        }
        "DAYOFWEEK" => {
            arity(args, 0, 0, name, line, col)?;
            // 0 = Minggu .. 6 = Sabtu
            time_series(vm, |ts| (ts.div_euclid(86_400_000) + 4).rem_euclid(7) as f64)
        }
        "DATENUM" => {
            arity(args, 0, 0, name, line, col)?;
            time_series(vm, |ts| {
                let (y, m, d) = ymd(ts);
                (y * 10_000 + m * 100 + d) as f64
            })
        }
        "TIMENUM" => {
            arity(args, 0, 0, name, line, col)?;
            time_series(vm, |ts| ts.rem_euclid(86_400_000) as f64)
        }
        "LASTVALUE" => {
            arity(args, 1, 1, name, line, col)?;
            match &args[0] {
                Value::Scalar(x) => Value::Scalar(*x),
                Value::Series(a) => Value::Scalar(a.last().copied().unwrap_or(f64::NAN)),
                Value::Str(_) | Value::Object(_) => Value::Scalar(f64::NAN),
            }
        }
        "BARINDEX" => {
            arity(args, 0, 0, name, line, col)?;
            vs((0..n).map(|i| i as f64).collect())
        }
        "BARCOUNT" => {
            arity(args, 0, 0, name, line, col)?;
            Value::Scalar(n as f64)
        }
        _ => return Ok(None),
    };
    Ok(Some(out))
}
