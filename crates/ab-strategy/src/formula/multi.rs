//! Multi-simbol AFL: Foreign/SetForeign, StaticVar*, AddToComposite,
//! Scan/Explore (Filter/AddColumn/AddTextColumn/SetSortColumns), Status, Plot*.

use super::eval::{
    as_series, const_val, value_as_str, Composite, ForeignSel, PlotShapeMarker, StaticVarValue,
    Value, Vm,
};
use super::err;
use crate::{ExploreColumn, ExploreTextColumn, PlotShape, StrategyError};
use ab_core::{Bar, BarSeries};
use std::rc::Rc;

fn strip(msg: String) -> String {
    msg.strip_prefix("kesalahan formula: ")
        .unwrap_or(&msg)
        .to_string()
}

fn field_key_num(x: f64) -> Option<String> {
    if !x.is_finite() || (x - x.round()).abs() > 1e-9 {
        return None;
    }
    match x.round() as i64 {
        0 => Some("O".into()),
        1 => Some("H".into()),
        2 => Some("L".into()),
        3 => Some("C".into()),
        4 => Some("V".into()),
        5 => Some("I".into()),
        _ => None,
    }
}

fn field_key_str(s: &str) -> String {
    let u = s.trim().to_ascii_uppercase();
    match u.as_str() {
        "OPEN" => "O".into(),
        "HIGH" => "H".into(),
        "LOW" => "L".into(),
        "CLOSE" | "PRICE" => "C".into(),
        "VOLUME" => "V".into(),
        "OPENINTEREST" | "INTEREST" => "I".into(),
        other => other.to_string(),
    }
}

fn field_key(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(field_key_str(s)),
        Value::Scalar(x) => field_key_num(*x),
        Value::Series(a) => a.first().and_then(|x| field_key_num(*x)),
        Value::Object(_) => None,
    }
}

fn unless_nan(x: f64) -> f64 {
    if x.is_finite() { x } else { f64::NAN }
}

fn bar_field(b: &Bar, field: &str) -> f64 {
    match field {
        "O" => b.open,
        "H" => b.high,
        "L" => b.low,
        "C" => b.close,
        "V" => b.volume,
        "I" => b.volume.max(0.0),
        _ => f64::NAN,
    }
}

impl<'a> Vm<'a> {
    pub fn var_series(&mut self, key: &str, line: usize, col: usize) -> Result<Rc<Vec<f64>>, StrategyError> {
        if let Some(sel) = self.current_foreign.clone() {
            let field = match key {
                "C" => sel
                    .price_field
                    .clone()
                    .or_else(|| sel.field.clone())
                    .unwrap_or_else(|| "C".into()),
                other => sel
                    .field
                    .clone()
                    .unwrap_or_else(|| other.to_string()),
            };
            return self.foreign_series(&sel.symbol, &field, line, col);
        }
        Ok(match key {
            "O" => self.o.clone(),
            "H" => self.h.clone(),
            "L" => self.l.clone(),
            "C" => self.c.clone(),
            "V" => self.v.clone(),
            _ => self.c.clone(),
        })
    }

    /// Seri field simbol lain yang disejajarkan ke kalender base (forward-fill,
    /// NaN sebelum bar pertama, tanpa look-ahead: hanya timestamp <= ts base).
    pub fn foreign_series(
        &mut self,
        symbol: &str,
        field: &str,
        _line: usize,
        _col: usize,
    ) -> Result<Rc<Vec<f64>>, StrategyError> {
        let sym_u = symbol.trim().to_ascii_uppercase();
        let field_u = field_key_str(field);
        // Base symbol sendiri.
        if sym_u.is_empty() || (!self.base_symbol.is_empty() && sym_u == self.base_symbol) {
            let base: Option<Rc<Vec<f64>>> = match field_u.as_str() {
                "O" => Some(self.o.clone()),
                "H" => Some(self.h.clone()),
                "L" => Some(self.l.clone()),
                "C" => Some(self.c.clone()),
                "V" => Some(self.v.clone()),
                _ => None,
            };
            if let Some(v) = base {
                return Ok(Rc::new((*v).clone()));
            }
            // field I untuk base: bar index (1-based) sebagai fallback
            if field_u == "I" {
                return Ok(Rc::new((0..self.n).map(|i| (i + 1) as f64).collect()));
            }
        }
        let n = self.n;
        // Composite virtual symbol.
        if sym_u.starts_with('~') {
            if let Some(comp) = self.run.composites.get(&sym_u) {
                let mut out = vec![f64::NAN; n];
                if let Some(map) = comp.fields.get(&field_u) {
                    for i in 0..n {
                        let ts = self.ts[i];
                        if let Some((_, v)) = map.range(..=ts).next_back() {
                            out[i] = *v;
                        }
                    }
                }
                return Ok(Rc::new(out));
            }
            let msg = format!("Foreign: composite simbol '{sym_u}' tidak ditemukan (field {field_u})");
            if !self.run.warnings.iter().any(|w| w == &msg) {
                self.run.warnings.push(msg);
            }
            return Ok(Rc::new(vec![f64::NAN; n]));
        }
        let Some(series) = self.foreign.get(&sym_u).cloned() else {
            let msg = format!("Foreign: simbol '{sym_u}' tidak ditemukan (field {field_u})");
            if !self.run.warnings.iter().any(|w| w == &msg) {
                self.run.warnings.push(msg);
            }
            return Ok(Rc::new(vec![f64::NAN; n]));
        };
        let mut out = vec![f64::NAN; n];
        let fb = &series.bars;
        let mut j: Option<usize> = None;
        for i in 0..n {
            let ts = self.ts[i];
            // cari bar terakhir dengan ts <= ts base
            loop {
                let next = match j {
                    None => 0,
                    Some(k) => k + 1,
                };
                if next < fb.len() && fb[next].ts <= ts {
                    j = Some(next);
                } else {
                    break;
                }
            }
            if let Some(k) = j {
                out[i] = unless_nan(bar_field(&fb[k], &field_u));
            }
        }
        Ok(Rc::new(out))
    }
}

fn string_arg(v: &Value, what: &str, func: &str, line: usize, col: usize) -> Result<String, StrategyError> {
    value_as_str(v).ok_or_else(|| err(line, col, format!("{func}: {what} harus berupa string/nama")))
}

fn scalar_arg(v: &Value, what: &str, func: &str, line: usize, col: usize) -> Result<f64, StrategyError> {
    const_val(v, &format!("{func}: {what}")).map_err(|e| err(line, col, strip(e.to_string())))
}

fn arity_at(args: &[Value], min: usize, max: usize, func: &str, line: usize, col: usize) -> Result<(), StrategyError> {
    if args.len() < min || args.len() > max {
        Err(err(
            line,
            col,
            format!(
                "{func} butuh {min}..{max} argumen (diberikan {})",
                args.len()
            ),
        ))
    } else {
        Ok(())
    }
}

fn add_values(a: &Value, b: &Value, n: usize) -> Value {
    match (a, b) {
        (Value::Scalar(x), Value::Scalar(y)) => Value::Scalar(x + y),
        _ => {
            let av = as_series(a, n);
            let bv = as_series(b, n);
            Value::Series(Rc::new((0..n).map(|i| av[i] + bv[i]).collect()))
        }
    }
}

pub fn call_multi(
    vm: &mut Vm,
    up: &str,
    name: &str,
    args: &[Value],
    line: usize,
    col: usize,
) -> Result<Option<Value>, StrategyError> {
    let n = vm.n;
    let out = match up {
        "FOREIGN" => {
            arity_at(args, 2, 3, name, line, col)?;
            let sym = string_arg(&args[0], "simbol", name, line, col)?;
            let field = field_key(&args[1])
                .ok_or_else(|| err(line, col, "Foreign: field harus nama (\"C\",\"O\",\"H\",\"L\",\"V\") atau angka 0..5"))?;
            let mut s = vm.foreign_series(&sym, &field, line, col)?;
            if args.len() == 3 {
                let mut v = (*s).clone();
                match &args[2] {
                    Value::Scalar(x) => {
                        for y in &mut v {
                            if !y.is_finite() {
                                *y = *x;
                            }
                        }
                    }
                    Value::Series(d) => {
                        for i in 0..v.len() {
                            if !v[i].is_finite() {
                                v[i] = d.get(i).copied().unwrap_or(f64::NAN);
                            }
                        }
                    }
                    Value::Str(_) | Value::Object(_) => {
                        return Err(err(line, col, "Foreign: argumen default harus angka/series"));
                    }
                }
                s = Rc::new(v);
            }
            Value::Series(s)
        }
        "SETFOREIGN" => {
            arity_at(args, 0, 3, name, line, col)?;
            if args.is_empty() {
                vm.current_foreign = None;
            } else {
                let sym = string_arg(&args[0], "simbol", name, line, col)?
                    .trim()
                    .to_ascii_uppercase();
                let exists = vm.foreign.contains_key(&sym)
                    || (!vm.base_symbol.is_empty() && sym == vm.base_symbol);
                if !exists {
                    return Err(err(
                        line,
                        col,
                        format!("SetForeign: simbol '{sym}' tidak ditemukan"),
                    ));
                }
                let field = if args.len() >= 2 {
                    Some(field_key(&args[1]).ok_or_else(|| {
                        err(line, col, "SetForeign: field harus nama (\"C\",\"O\",\"H\",\"L\",\"V\") atau angka 0..5")
                    })?)
                } else {
                    None
                };
                let price_field = if args.len() >= 3 {
                    Some(field_key(&args[2]).ok_or_else(|| {
                        err(line, col, "SetForeign: priceField harus nama atau angka 0..5")
                    })?)
                } else {
                    None
                };
                vm.current_foreign = Some(ForeignSel {
                    symbol: sym,
                    field,
                    price_field,
                });
            }
            Value::Scalar(1.0)
        }
        "STATICVARGET" => {
            arity_at(args, 1, 1, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            match vm.run.static_vars.get(&key) {
                Some(StaticVarValue::Value(v)) => v.clone(),
                Some(StaticVarValue::Text(_)) => Value::Scalar(f64::NAN),
                None => Value::Scalar(0.0),
            }
        }
        "STATICVARSET" => {
            arity_at(args, 2, 2, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            vm.run
                .static_vars
                .insert(key, StaticVarValue::Value(args[1].clone()));
            args[1].clone()
        }
        "STATICVARSETTEXT" => {
            arity_at(args, 2, 2, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            let text = value_as_str(&args[1])
                .ok_or_else(|| err(line, col, "StaticVarSetText: nilai harus string"))?;
            vm.run
                .static_vars
                .insert(key, StaticVarValue::Text(text));
            Value::Scalar(1.0)
        }
        "STATICVARGETTEXT" => {
            arity_at(args, 1, 1, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            match vm.run.static_vars.get(&key) {
                Some(StaticVarValue::Text(t)) => Value::Str(t.clone()),
                Some(StaticVarValue::Value(Value::Str(t))) => Value::Str(t.clone()),
                _ => Value::Str(String::new()),
            }
        }
        "STATICVARREMOVE" => {
            arity_at(args, 1, 1, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            let had = vm.run.static_vars.remove(&key).is_some();
            Value::Scalar(if had { 1.0 } else { 0.0 })
        }
        "STATICVARADD" => {
            arity_at(args, 2, 2, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            let val = args[1].clone();
            let new_val = match vm.run.static_vars.get(&key) {
                Some(StaticVarValue::Value(cur)) => add_values(cur, &val, n),
                _ => val.clone(),
            };
            vm.run
                .static_vars
                .insert(key, StaticVarValue::Value(new_val.clone()));
            new_val
        }
        "STATICVARINC" => {
            arity_at(args, 2, 2, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            let delta = scalar_arg(&args[1], "delta", name, line, col)?;
            let dv = Value::Scalar(delta);
            let new_val = match vm.run.static_vars.get(&key) {
                Some(StaticVarValue::Value(cur)) => add_values(cur, &dv, n),
                _ => dv,
            };
            vm.run
                .static_vars
                .insert(key, StaticVarValue::Value(new_val.clone()));
            new_val
        }
        "STATICVARGETAT" => {
            arity_at(args, 2, 2, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            let idx_v = const_val(&args[1], "indeks").map_err(|e| err(line, col, strip(e.to_string())))?;
            if !idx_v.is_finite() || idx_v.fract() != 0.0 || idx_v < 0.0 {
                return Err(err(line, col, "StaticVarGetAt: indeks harus bilangan bulat >= 0"));
            }
            let idx = idx_v as usize;
            if idx >= n {
                return Err(err(line, col, format!("StaticVarGetAt: indeks {idx} di luar BarCount ({n})")));
            }
            match vm.run.static_vars.get(&key) {
                Some(StaticVarValue::Value(Value::Series(a))) => {
                    Value::Scalar(a.get(idx).copied().unwrap_or(f64::NAN))
                }
                Some(StaticVarValue::Value(Value::Scalar(x))) => Value::Scalar(*x),
                Some(StaticVarValue::Value(Value::Str(_)))
                | Some(StaticVarValue::Value(Value::Object(_)))
                | Some(StaticVarValue::Text(_)) => Value::Scalar(f64::NAN),
                None => Value::Scalar(f64::NAN),
            }
        }
        "STATICVARSETAT" => {
            arity_at(args, 3, 3, name, line, col)?;
            let key = string_arg(&args[0], "nama", name, line, col)?;
            let idx_v = const_val(&args[1], "indeks").map_err(|e| err(line, col, strip(e.to_string())))?;
            if !idx_v.is_finite() || idx_v.fract() != 0.0 || idx_v < 0.0 {
                return Err(err(line, col, "StaticVarSetAt: indeks harus bilangan bulat >= 0"));
            }
            let idx = idx_v as usize;
            if idx >= n {
                return Err(err(line, col, format!("StaticVarSetAt: indeks {idx} di luar BarCount ({n})")));
            }
            let x = scalar_arg(&args[2], "nilai", name, line, col)?;
            let mut series: Vec<f64> = match vm.run.static_vars.get(&key) {
                Some(StaticVarValue::Value(Value::Series(a))) => (**a).clone(),
                Some(StaticVarValue::Value(Value::Scalar(s))) => vec![*s; n],
                _ => vec![0.0; n],
            };
            if series.len() < n {
                series.resize(n, 0.0);
            }
            series[idx] = x;
            let nv = Value::Series(Rc::new(series));
            vm.run
                .static_vars
                .insert(key, StaticVarValue::Value(nv));
            Value::Scalar(x)
        }
        "ADDTOCOMPOSITE" => {
            arity_at(args, 3, 4, name, line, col)?;
            let arr = as_series(&args[0], n);
            let sym = string_arg(&args[1], "simbol", name, line, col)?
                .trim()
                .to_ascii_uppercase();
            let field = field_key(&args[2]).ok_or_else(|| {
                err(line, col, "AddToComposite: field harus C/O/H/L/V/I (string atau angka 0..5)")
            })?;
            let flags = if args.len() == 4 {
                scalar_arg(&args[3], "flags", name, line, col)?.round() as i64
            } else {
                0
            };
            let action_bit = match vm.run.action.round() as i64 {
                5 | 6 => 1,
                4 => 2,
                3 => 4,
                _ => 1,
            };
            let enabled = flags == 0 || (flags & action_bit) != 0;
            if enabled {
                let comp = vm
                    .run
                    .composites
                    .entry(sym)
                    .or_insert_with(Composite::default);
                let map = comp.fields.entry(field).or_default();
                for i in 0..n {
                    let x = arr[i];
                    if x.is_finite() {
                        *map.entry(vm.ts[i]).or_insert(0.0) += x;
                    }
                }
            }
            Value::Scalar(1.0)
        }
        "ADDTEXTCOLUMN" => {
            arity_at(args, 2, 3, name, line, col)?;
            let text = value_as_str(&args[0]).unwrap_or_default();
            let cname = string_arg(&args[1], "nama kolom", name, line, col)?;
            let vals = vec![text; n];
            if let Some(existing) = vm.text_columns.iter_mut().find(|c| c.name == cname) {
                existing.values = vals;
            } else {
                vm.text_columns.push(ExploreTextColumn {
                    name: cname,
                    values: vals,
                });
            }
            Value::Scalar(1.0)
        }
        "ADDCOLUMN" => {
            arity_at(args, 2, 4, name, line, col)?;
            let vals = as_series(&args[0], n);
            let cname = string_arg(&args[1], "nama kolom", name, line, col)?;
            if let Some(existing) = vm.columns.iter_mut().find(|c| c.name == cname) {
                existing.values = (*vals).clone();
            } else {
                vm.columns.push(ExploreColumn {
                    name: cname,
                    values: (*vals).clone(),
                });
            }
            Value::Scalar(1.0)
        }
        "SETSORTCOLUMNS" => {
            if args.is_empty() {
                vm.sort_columns.clear();
            } else {
                let mut specs = Vec::new();
                for a in args {
                    match a {
                        Value::Str(s) => {
                            let mut s = s.trim().to_string();
                            let mut asc = true;
                            if let Some(rest) = s.strip_prefix('-') {
                                asc = false;
                                s = rest.to_string();
                            } else if let Some(rest) = s.strip_prefix('+') {
                                s = rest.to_string();
                            }
                            specs.push((s, asc));
                        }
                        Value::Scalar(x) => {
                            // +1 ascending / -1 descending untuk kolom terakhir
                            let asc = *x >= 0.0;
                            if let Some(last) = specs.last_mut() {
                                last.1 = asc;
                            }
                        }
                        _ => {}
                    }
                }
                vm.sort_columns = specs;
            }
            Value::Scalar(1.0)
        }
        "STATUS" => {
            arity_at(args, 1, 1, name, line, col)?;
            let key = string_arg(&args[0], "kunci", name, line, col)?.to_ascii_lowercase();
            let v = match key.as_str() {
                "action" => vm.run.action,
                "actionex" => 0.0,
                "barindex" => vm.run.bar_index,
                "lastbarinrange" => vm.run.last_bar_in_range,
                _ => 0.0,
            };
            Value::Scalar(v)
        }
        "ADDCUSTOMMETRIC" => {
            arity_at(args, 2, 3, name, line, col)?;
            let mname = string_arg(&args[0], "nama metric", name, line, col)?;
            let value = const_val(&args[1], "nilai").map_err(|e| err(line, col, strip(e.to_string())))?;
            let combine = if args.len() == 3 {
                const_val(&args[2], "combineMethod").map_err(|e| err(line, col, strip(e.to_string())))?
            } else {
                0.0
            };
            let Some(host) = vm.host.as_deref_mut() else {
                return Err(err(line, col, "AddCustomMetric hanya tersedia di custom backtester"));
            };
            host.add_custom_metric(&mname, value, combine).map_err(|m| err(line, col, m))?;
            Value::Scalar(1.0)
        }
        "PLOT" => {
            arity_at(args, 2, 4, name, line, col)?;
            let vals = as_series(&args[0], n);
            let label = string_arg(&args[1], "nama plot", name, line, col)?;
            let key = label.trim().to_ascii_uppercase();
            if !key.is_empty() {
                vm.scopes
                    .first_mut()
                    .expect("scope")
                    .insert(key, Value::Series(vals.clone()));
            }
            Value::Series(vals)
        }
        "PLOTSHAPES" => {
            arity_at(args, 1, 4, name, line, col)?;
            let shapes = as_series(&args[0], n);
            let color = if args.len() >= 2 {
                scalar_arg(&args[1], "warna", name, line, col)?
            } else {
                0.0
            };
            let cond = if args.len() >= 4 {
                as_series(&args[3], n)
            } else {
                Rc::new(vec![1.0; n])
            };
            for i in 0..n {
                if shapes[i].is_finite() && shapes[i] != 0.0 && cond[i].is_finite() && cond[i] != 0.0 {
                    vm.plot_shapes.push(PlotShape::from(PlotShapeMarker {
                        ts: vm.ts[i],
                        bar: i,
                        shape: shapes[i],
                        color,
                        price: vm.c[i],
                    }));
                }
            }
            Value::Scalar(1.0)
        }
        _ => return Ok(None),
    };
    Ok(Some(out))
}

impl From<PlotShapeMarker> for PlotShape {
    fn from(m: PlotShapeMarker) -> Self {
        Self {
            ts: m.ts,
            bar: m.bar,
            shape: m.shape,
            color: m.color,
            price: m.price,
        }
    }
}

/// Placeholder helper menjaga modul tetap kompatibel jika n<=0.
#[allow(dead_code)]
fn _unused(bar: &Bar, s: &BarSeries) -> f64 {
    let _ = (bar, s);
    0.0
}
