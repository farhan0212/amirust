//! Direktif backtest AFL: `SetOption`, `SetTradeDelays`, `ApplyStop`.

use super::ast::{Expr, ExprKind};
use super::eval::{as_series, const_val, OptionValue, StopDirective, Value, Vm};
use super::{err, StrategyError};

fn strip(msg: String) -> String {
    msg.strip_prefix("kesalahan formula: ")
        .unwrap_or(&msg)
        .to_string()
}

fn literal_str(e: &Expr, what: &str, func: &str) -> Result<String, StrategyError> {
    match &e.kind {
        ExprKind::Str(s) => Ok(s.clone()),
        _ => Err(err(
            e.line,
            e.col,
            format!("{func}: {what} harus berupa string literal"),
        )),
    }
}

fn scalar_arg(vm: &mut Vm, e: &Expr, what: &str, func: &str) -> Result<f64, StrategyError> {
    let v = vm.eval(e)?;
    const_val(&v, &format!("{func}: {what}")).map_err(|er| err(e.line, e.col, strip(er.to_string())))
}

pub fn handle_directive(
    vm: &mut Vm,
    up: &str,
    args: &[Expr],
    line: usize,
    col: usize,
) -> Result<Option<Value>, StrategyError> {
    match up {
        "SETOPTION" => {
            if args.len() != 2 {
                return Err(err(
                    line,
                    col,
                    format!("SetOption butuh 2 argumen: (nama, nilai), diberikan {}", args.len()),
                ));
            }
            let name = literal_str(&args[0], "nama opsi", "SetOption")?;
            let x = scalar_arg(vm, &args[1], "nilai opsi", "SetOption")?;
            let key = name.trim().to_ascii_uppercase();
            match key.as_str() {
                "INITIALEQUITY" => {
                    if x <= 0.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"InitialEquity\"): nilai harus > 0",
                        ));
                    }
                    vm.directives
                        .options
                        .insert(key, OptionValue::Num(x));
                }
                "ROUNDLOTSIZE" => {
                    let r = x.round();
                    if r < 1.0 || (r - x).abs() > 1e-9 || r > 1_000_000.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"RoundLotSize\"): nilai harus bilangan bulat 1..1000000",
                        ));
                    }
                    vm.directives
                        .options
                        .insert(key, OptionValue::Num(r));
                }
                "MAXOPENPOSITIONS" => {
                    if x.round() != 1.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"MaxOpenPositions\"): engine single-symbol hanya mendukung nilai 1",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(1.0));
                }
                "ALLOWPOSITIONSHRINKING" => {
                    // Nilai dipakai engine: true = potong qty ke kas tersedia; false = tolak entry bila kas tidak cukup.
                    // Default: single-symbol = true (kompatibel lama), portfolio = PortfolioConfig.allow_position_shrinking.
                    vm.directives
                        .options
                        .insert(key, OptionValue::Num(if x != 0.0 { 1.0 } else { 0.0 }));
                }
                "ACTIVATESTOPSIMMEDIATELY" => {
                    if x == 0.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"ActivateStopsImmediately\", False) tidak didukung: stop selalu aktif sejak bar entry",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(1.0));
                }
                other => {
                    return Err(err(
                        args[0].line,
                        args[0].col,
                        format!(
                            "SetOption tidak didukung: \"{other}\". Opsi yang didukung: InitialEquity, RoundLotSize, MaxOpenPositions, AllowPositionShrinking, ActivateStopsImmediately"
                        ),
                    ));
                }
            }
            Ok(Some(Value::Scalar(1.0)))
        }
        "SETTRADEDELAYS" => {
            if args.len() != 4 {
                return Err(err(
                    line,
                    col,
                    format!(
                        "SetTradeDelays butuh 4 argumen: (buy, sell, short, cover), diberikan {}",
                        args.len()
                    ),
                ));
            }
            let names = ["buy", "sell", "short", "cover"];
            let mut out = [0i64; 4];
            for (i, a) in args.iter().enumerate() {
                let x = scalar_arg(vm, a, names[i], "SetTradeDelays")?;
                let r = x.round();
                if r < 0.0 || (r - x).abs() > 1e-9 || r > 1000.0 {
                    return Err(err(
                        a.line,
                        a.col,
                        format!(
                            "SetTradeDelays: delay {} harus bilangan bulat 0..1000",
                            names[i]
                        ),
                    ));
                }
                out[i] = r as i64;
            }
            vm.directives.trade_delays = Some(out);
            Ok(Some(Value::Scalar(1.0)))
        }
        "APPLYSTOP" => {
            if !(3..=9).contains(&args.len()) {
                return Err(err(
                    line,
                    col,
                    format!(
                        "ApplyStop butuh 3..9 argumen: (stopType, stopMode, amount[, exitAtStop, volatile, Function, validFrom, validTo, activationFloor]), diberikan {}",
                        args.len()
                    ),
                ));
            }
            // Argumen ke-9: ActivationFloor (opsional). Argumen 4..8 masih diterima
            // untuk kompatibilitas formula AmiBroker dan belum dipakai engine.
            let activation_floor = if args.len() >= 9 {
                let f = scalar_arg(vm, &args[8], "activationFloor", "ApplyStop")?;
                if !f.is_finite() || f < 0.0 {
                    return Err(err(
                        args[8].line,
                        args[8].col,
                        format!("ApplyStop: activationFloor harus >= 0 dan hingga (ditemukan {f})"),
                    ));
                }
                if f == 0.0 { None } else { Some(f) }
            } else {
                None
            };
            let stop_type = scalar_arg(vm, &args[0], "stopType", "ApplyStop")?;
            let st = stop_type.round();
            if (st - stop_type).abs() > 1e-9 || !(0.0..=3.0).contains(&st) {
                return Err(err(
                    args[0].line,
                    args[0].col,
                    format!(
                        "ApplyStop: stopType tidak dikenal ({stop_type}); gunakan stopTypeLoss=0, stopTypeProfit=1, stopTypeTrailing=2, stopTypeNBar=3"
                    ),
                ));
            }
            let mode_raw = scalar_arg(vm, &args[1], "stopMode", "ApplyStop")?;
            let mr = mode_raw.round();
            if (mr - mode_raw).abs() > 1e-9 || !(0.0..=3.0).contains(&mr) {
                return Err(err(
                    args[1].line,
                    args[1].col,
                    format!(
                        "ApplyStop: stopMode tidak dikenal ({mode_raw}); gunakan stopModeDisable=0, stopModePercent=1, stopModePoint=2, stopModeBars=3"
                    ),
                ));
            }
            let mode = mr as i32;
            // Mode disable: hapus stop dengan tipe yang sama.
            if mode == 0 {
                vm.directives.stops.retain(|s| s.stop_type != st);
                return Ok(Some(Value::Scalar(1.0)));
            }
            let amount_v = vm.eval(&args[2])?;
            let amount = as_series(&amount_v, vm.n);
            let is_nbar = st == 3.0;
            if is_nbar {
                // NBar: mode apa pun selain disable = jumlah bar; normalisasi ke mode 3.
                for (i, x) in amount.iter().enumerate() {
                    // NaN = stop nonaktif pada bar tersebut (mis. hasil IIf/indikator warmup).
                    if x.is_nan() {
                        continue;
                    }
                    if !x.is_finite() || x.round() < 1.0 || x.round() > 10_000.0 {
                        return Err(err(
                            args[2].line,
                            args[2].col,
                            format!("ApplyStop NBar: amount bar ke-{i} harus bulat 1..10000 (ditemukan {x})"),
                        ));
                    }
                }
                vm.directives.stops.retain(|s| s.stop_type != st);
                vm.directives.stops.push(StopDirective {
                    stop_type: 3.0,
                    mode: 3.0,
                    amount: (*amount).clone(),
                    activation_floor,
                });
                return Ok(Some(Value::Scalar(1.0)));
            }
            if mode != 1 && mode != 2 {
                return Err(err(
                    args[1].line,
                    args[1].col,
                    "ApplyStop: stopModeBars hanya berlaku untuk stopTypeNBar; gunakan stopModePercent (1) atau stopModePoint (2)",
                ));
            }
            for (i, x) in amount.iter().enumerate() {
                // NaN atau 0 = stop nonaktif pada bar tersebut (mis. warmup indikator).
                if x.is_nan() || *x == 0.0 {
                    continue;
                }
                if !x.is_finite() || *x < 0.0 {
                    return Err(err(
                        args[2].line,
                        args[2].col,
                        format!("ApplyStop: amount bar ke-{i} harus >= 0 dan hingga, atau NaN untuk nonaktif (ditemukan {x})"),
                    ));
                }
                if mode == 1 && (st == 0.0 || st == 2.0) && *x > 100.0 {
                    return Err(err(
                        args[2].line,
                        args[2].col,
                        format!("ApplyStop: persentase stop loss/trailing harus 0..100 (ditemukan {x})"),
                    ));
                }
            }
            vm.directives.stops.retain(|s| s.stop_type != st);
            vm.directives.stops.push(StopDirective {
                stop_type: st,
                mode: mr,
                amount: (*amount).clone(),
                activation_floor,
            });
            Ok(Some(Value::Scalar(1.0)))
        }
        _ => Ok(None),
    }
}
