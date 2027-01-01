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
                "PRICEBOUNDCHECKING" | "ALLOWSAMEBAREXIT" | "REVERSESIGNALFORCESEXIT"
                | "DISABLERUINSTOP" => {
                    vm.directives
                        .options
                        .insert(key, OptionValue::Num(if x != 0.0 { 1.0 } else { 0.0 }));
                }
                "HOLDMINBARS" | "HOLDMINDAYS" | "SETTLEMENTDELAY" | "EARLYEXITBARS" | "EARLYEXITDAYS" => {
                    let r = x.round();
                    if !x.is_finite() || (r - x).abs() > 1e-9 || r < 0.0 || r > 1_000_000.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            format!("SetOption(\"{name}\"): nilai harus bilangan bulat 0..1000000"),
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(r));
                }
                "FUTURESMODE" => {
                    vm.directives
                        .options
                        .insert(key, OptionValue::Num(if x != 0.0 { 1.0 } else { 0.0 }));
                }
                "ACCOUNTMARGIN" => {
                    if !x.is_finite() || !(0.0..=100.0).contains(&x) {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"AccountMargin\"): nilai harus 0..100",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(x));
                }
                "MARGINDEPOSIT" | "MINSHARES" | "MINPOSVALUE" | "INTERESTRATE" => {
                    if !x.is_finite() || x < 0.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            format!("SetOption(\"{name}\"): nilai harus >= 0"),
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(x));
                }
                "POINTVALUE" => {
                    if !x.is_finite() || x <= 0.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"PointValue\"): nilai harus > 0",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(x));
                }
                "TICKSIZE" => {
                    if !x.is_finite() || x < 0.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"TickSize\"): nilai harus >= 0",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(x));
                }
                "COMMISSIONMODE" => {
                    let r = x.round();
                    if !x.is_finite() || (r - x).abs() > 1e-9 || !(0.0..=3.0).contains(&r) {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"CommissionMode\"): nilai harus bilangan bulat 0..3",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(r));
                }
                "ORDERTYPE" => {
                    let r = x.round();
                    if !x.is_finite() || (r - x).abs() > 1e-9 || !(0.0..=3.0).contains(&r) {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"OrderType\"): nilai harus bilangan bulat 0..3 (0=Market,1=Limit,2=Stop,3=StopLimit)",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(r));
                }
                "TIMEINFORCE" => {
                    let r = x.round();
                    if !x.is_finite() || (r - x).abs() > 1e-9 || !(0.0..=1.0).contains(&r) {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"TimeInForce\"): nilai harus 0 (Day) atau 1 (GTC)",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(r));
                }
                "MAXVOLUMEPERCENT" => {
                    if !x.is_finite() || !(0.0..=100.0).contains(&x) {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"MaxVolumePercent\"): nilai harus 0..100",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(x));
                }
                "MINFILLQTY" => {
                    if !x.is_finite() || x < 0.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"MinFillQty\"): nilai harus >= 0",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(x));
                }
                "ALLOWPARTIALFILLS" => {
                    vm.directives
                        .options
                        .insert(key, OptionValue::Num(if x != 0.0 { 1.0 } else { 0.0 }));
                }
                "MAXPENDINGBARS" => {
                    let r = x.round();
                    if !x.is_finite() || (r - x).abs() > 1e-9 || r < 0.0 || r > 1_000_000.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"MaxPendingBars\"): nilai harus bilangan bulat 0..1000000",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(r));
                }
                "MAXTRADED" => {
                    if !x.is_finite() || x < 0.0 || x > 100.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"MaxTraded\"): nilai harus 0..100 (persen volume bar)",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(x));
                }
                "EARLYEXITFEE" => {
                    if !x.is_finite() || x < 0.0 || x > 100.0 {
                        return Err(err(
                            args[1].line,
                            args[1].col,
                            "SetOption(\"EarlyExitFee\"): nilai harus 0..100 (persen)",
                        ));
                    }
                    vm.directives.options.insert(key, OptionValue::Num(x));
                }
                other => {
                    return Err(err(
                        args[0].line,
                        args[0].col,
                        format!(
                            "SetOption tidak didukung: \"{other}\". Opsi yang didukung: InitialEquity, RoundLotSize, MaxOpenPositions, AllowPositionShrinking, ActivateStopsImmediately, PriceBoundChecking, AllowSameBarExit, ReverseSignalForcesExit, HoldMinBars, HoldMinDays, MaxTraded, SettlementDelay, EarlyExitBars, EarlyExitDays, EarlyExitFee, DisableRuinStop, FuturesMode, AccountMargin, MarginDeposit, PointValue, TickSize, MinShares, MinPosValue, InterestRate, CommissionMode, OrderType, TimeInForce, MaxVolumePercent, MinFillQty, AllowPartialFills, MaxPendingBars"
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
        "SETSTOPPRECEDENCE" => {
            if args.len() != 4 && args.len() != 5 {
                return Err(err(
                    line,
                    col,
                    format!(
                        "SetStopPrecedence butuh 4 argumen (loss, profit, trailing, nbar) atau 5 (+ruin), diberikan {}",
                        args.len()
                    ),
                ));
            }
            // Terima kode alasan (2..6) atau kode tipe stop AmiBroker (0..3, 4=ruin).
            let mut out: [u8; 5] = crate::DEFAULT_STOP_PRECEDENCE;
            let mut seen = [false; 7];
            let mut n = 0usize;
            let parse_one = |x: f64| -> Option<u8> {
                let r = x.round() as i64;
                if (x - x.round()).abs() > 1e-9 { return None; }
                match r {
                    0 => Some(2), // stopTypeLoss
                    1 => Some(3), // stopTypeProfit
                    2 => Some(4), // stopTypeTrailing
                    3 => Some(5), // stopTypeNBar
                    4 | 6 => Some(6), // ruin
                    2..=5 => Some(r as u8),
                    _ => None,
                }
            };
            for a in args.iter() {
                let x = scalar_arg(vm, a, "precedence", "SetStopPrecedence")?;
                let code = parse_one(x).ok_or_else(|| {
                    err(a.line, a.col, "SetStopPrecedence: nilai harus kode stop 0..4 atau kode alasan 2..6")
                })?;
                if seen[code as usize] {
                    return Err(err(a.line, a.col, "SetStopPrecedence: nilai duplikat"));
                }
                seen[code as usize] = true;
                out[n] = code;
                n += 1;
            }
            // Jika 4 argumen, sisipkan ruin (6) di depan (default paling prioritas).
            if n == 4 {
                // geser ke kanan dan taruh ruin di depan
                let mut full = [6u8, 0, 0, 0, 0];
                full[1..5].copy_from_slice(&out[0..4]);
                out = full;
            }
            // Pastikan semua kode 2..6 ada.
            let mut has = [false; 7];
            for c in out { has[c as usize] = true; }
            for c in 2u8..=6 {
                if !has[c as usize] {
                    return Err(err(line, col, "SetStopPrecedence: harus memuat semua stop (loss/profit/trailing/nbar/ruin)"));
                }
            }
            vm.directives.stop_precedence = out;
            Ok(Some(Value::Scalar(1.0)))
        }
        "OPTIMIZERSETENGINE" => {
            if args.len() != 1 {
                return Err(err(
                    line,
                    col,
                    format!("OptimizerSetEngine butuh 1 argumen string, diberikan {}", args.len()),
                ));
            }
            let name = literal_str(&args[0], "nama engine", "OptimizerSetEngine")?;
            let name = name.trim().to_string();
            if name.is_empty() {
                return Err(err(args[0].line, args[0].col, "OptimizerSetEngine: nama engine tidak boleh kosong"));
            }
            vm.directives.optimizer_engine = Some(name);
            Ok(Some(Value::Scalar(1.0)))
        }
        "OPTIMIZERSETOPTION" => {
            if args.len() != 2 {
                return Err(err(
                    line,
                    col,
                    format!("OptimizerSetOption butuh 2 argumen: (nama, nilai), diberikan {}", args.len()),
                ));
            }
            let name = literal_str(&args[0], "nama opsi", "OptimizerSetOption")?;
            let key = name.trim().to_string();
            if key.is_empty() {
                return Err(err(args[0].line, args[0].col, "OptimizerSetOption: nama opsi tidak boleh kosong"));
            }
            match &args[1].kind {
                ExprKind::Str(s) => {
                    vm.directives.optimizer_option_strings.insert(key.clone(), s.clone());
                    vm.directives.optimizer_options.remove(&key);
                }
                _ => {
                    let x = scalar_arg(vm, &args[1], "nilai opsi", "OptimizerSetOption")?;
                    if !x.is_finite() {
                        return Err(err(args[1].line, args[1].col, "OptimizerSetOption: nilai harus hingga"));
                    }
                    vm.directives.optimizer_options.insert(key.clone(), x);
                    vm.directives.optimizer_option_strings.remove(&key);
                }
            }
            Ok(Some(Value::Scalar(1.0)))
        }
        "APPLYSTOP" => {
            if !(3..=9).contains(&args.len()) {
                return Err(err(
                    line,
                    col,
                    format!(
                        "ApplyStop butuh 3..9 argumen: (stopType, stopMode, amount[, exitAtStop, volatile, reentryDelay, validFrom, validTo, activationFloor]), diberikan {}",
                        args.len()
                    ),
                ));
            }
            let exit_at_stop = if args.len() >= 4 {
                let v = scalar_arg(vm, &args[3], "exitAtStop", "ApplyStop")?;
                let r = v.round() as i64;
                if (v - v.round()).abs() > 1e-9 || !(0..=2).contains(&r) {
                    return Err(err(args[3].line, args[3].col, "ApplyStop: exitAtStop harus 0, 1, atau 2"));
                }
                r as u8
            } else {
                1
            };
            let volatile = if args.len() >= 5 {
                scalar_arg(vm, &args[4], "volatile", "ApplyStop")? != 0.0
            } else {
                true
            };
            let reentry_delay = if args.len() >= 6 {
                let v = scalar_arg(vm, &args[5], "reentryDelay", "ApplyStop")?;
                let r = v.round();
                if (v - r).abs() > 1e-9 || r < 0.0 || r > 10_000.0 {
                    return Err(err(args[5].line, args[5].col, "ApplyStop: reentryDelay harus bilangan bulat 0..10000"));
                }
                r as usize
            } else {
                0
            };
            let valid_from = if args.len() >= 7 {
                let v = scalar_arg(vm, &args[6], "validFrom", "ApplyStop")?;
                let r = v.round();
                if (v - r).abs() > 1e-9 || r < 0.0 || r > 10_000.0 {
                    return Err(err(args[6].line, args[6].col, "ApplyStop: validFrom harus bilangan bulat 0..10000 (bar)"));
                }
                let rr = r as usize;
                if rr == 0 { None } else { Some(rr) }
            } else {
                None
            };
            let valid_to = if args.len() >= 8 {
                let v = scalar_arg(vm, &args[7], "validTo", "ApplyStop")?;
                let r = v.round();
                if (v - r).abs() > 1e-9 || r < 0.0 || r > 10_000.0 {
                    return Err(err(args[7].line, args[7].col, "ApplyStop: validTo harus bilangan bulat 0..10000 (bar)"));
                }
                let rr = r as usize;
                if rr == 0 { None } else { Some(rr) }
            } else {
                None
            };
            if let (Some(vf), Some(vt)) = (valid_from, valid_to) {
                if vf > vt {
                    return Err(err(args[6].line, args[6].col, "ApplyStop: validFrom tidak boleh lebih besar dari validTo"));
                }
            }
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
                for (i, x) in amount.iter().enumerate() {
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
                    exit_at_stop,
                    volatile,
                    reentry_delay,
                    valid_from,
                    valid_to,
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
                exit_at_stop,
                volatile,
                reentry_delay,
                valid_from,
                valid_to,
            });
            Ok(Some(Value::Scalar(1.0)))
        }
        _ => Ok(None),
    }
}
