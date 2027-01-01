//! Evaluator/interpreter AFL-like: nilai skalar atau seri, scope bertingkat
//! (global + lokal fungsi), control flow, dan pengumpulan direktif backtest.

use super::ast::*;
use super::builtins;
use super::parser::parse_optimize_args;
use super::{err, FormulaParam};
use crate::{SignalSet, StrategyError};
use ab_core::Bar;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum ObjectKind {
    Generic,
    Backtester,
    Trade(crate::backtester::TradeView),
    OpenPos(crate::backtester::OpenPosView),
    Signal(crate::backtester::SignalView),
    Stats(crate::backtester::StatsView),
}

#[derive(Clone, Debug)]
pub struct ObjectVal {
    pub props: BTreeMap<String, Value>,
    pub kind: ObjectKind,
    pub read_only: bool,
}

#[derive(Clone, Debug)]
pub enum Value {
    Scalar(f64),
    Series(Rc<Vec<f64>>),
    Str(String),
    Object(Rc<std::cell::RefCell<ObjectVal>>),
}

/// Nilai `StaticVar*`: angka/series atau teks.
#[derive(Clone, Debug)]
pub enum StaticVarValue {
    Value(Value),
    Text(String),
}

#[derive(Clone, Debug, Default)]
pub struct Composite {
    /// field (O/H/L/C/V/I) -> timestamp -> nilai akumulasi.
    pub fields: BTreeMap<String, BTreeMap<i64, f64>>,
}

/// State per-run yang dipakai lintas evaluasi simbol:
/// StaticVar*, composite AddToComposite, peringatan, mode aksi.
#[derive(Clone, Debug)]
pub struct RunState {
    pub static_vars: std::collections::HashMap<String, StaticVarValue>,
    pub composites: std::collections::HashMap<String, Composite>,
    pub warnings: Vec<String>,
    pub action: f64,
    pub bar_index: f64,
    pub last_bar_in_range: f64,
}

impl Default for RunState {
    fn default() -> Self {
        Self {
            static_vars: std::collections::HashMap::new(),
            composites: std::collections::HashMap::new(),
            warnings: Vec::new(),
            action: 5.0, // actionBacktest
            bar_index: -1.0,
            last_bar_in_range: -1.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ForeignSel {
    pub symbol: String,
    pub field: Option<String>,
    pub price_field: Option<String>,
}

/// Hasil tambahan formula untuk Scan/Explore/Plot.
#[derive(Clone, Debug)]
pub struct PlotShapeMarker {
    pub ts: i64,
    pub bar: usize,
    pub shape: f64,
    pub color: f64,
    pub price: f64,
}

#[derive(Clone, Debug)]
pub enum Flow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

#[derive(Clone, Debug)]
pub struct StopDirective {
    pub stop_type: f64,
    pub mode: f64,
    pub amount: Vec<f64>,
    pub activation_floor: Option<f64>,
    pub exit_at_stop: u8,
    pub volatile: bool,
    pub reentry_delay: usize,
    pub valid_from: Option<usize>,
    pub valid_to: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Directives {
    /// SetOption: nama (uppercase) -> nilai numerik/string.
    pub options: BTreeMap<String, OptionValue>,
    pub trade_delays: Option<[i64; 4]>,
    pub stops: Vec<StopDirective>,
    /// Urutan evaluasi stop (kode alasan). Default = crate::DEFAULT_STOP_PRECEDENCE.
    pub stop_precedence: [u8; 5],
    pub optimizer_engine: Option<String>,
    pub optimizer_options: BTreeMap<String, f64>,
    pub optimizer_option_strings: BTreeMap<String, String>,
}

impl Default for Directives {
    fn default() -> Self {
        Self {
            options: BTreeMap::new(),
            trade_delays: None,
            stops: Vec::new(),
            stop_precedence: crate::DEFAULT_STOP_PRECEDENCE,
            optimizer_engine: None,
            optimizer_options: BTreeMap::new(),
            optimizer_option_strings: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum OptionValue {
    Num(f64),
}

pub fn as_series(v: &Value, n: usize) -> Rc<Vec<f64>> {
    match v {
        Value::Scalar(x) => Rc::new(vec![*x; n]),
        Value::Series(a) => a.clone(),
        Value::Str(s) => {
            let x = s.trim().parse::<f64>().unwrap_or(f64::NAN);
            Rc::new(vec![x; n])
        }
        Value::Object(_) => Rc::new(vec![f64::NAN; n]),
    }
}

pub fn value_as_str(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.clone()),
        Value::Scalar(x) => {
            if x.fract() == 0.0 {
                Some(format!("{}", *x as i64))
            } else {
                Some(format!("{x}"))
            }
        }
        Value::Series(a) => a.first().map(|x| format!("{x}")),
        Value::Object(_) => None,
    }
}

pub fn const_val(v: &Value, what: &str) -> Result<f64, StrategyError> {
    match v {
        Value::Scalar(x) => {
            if x.is_finite() {
                Ok(*x)
            } else {
                Err(err(0, 0, format!("{what} harus berupa konstanta")))
            }
        }
        Value::Series(a) => {
            let first = *a.first().ok_or_else(|| err(0, 0, "deret kosong"))?;
            if !first.is_finite() || a.iter().any(|x| !x.is_finite() || (*x - first).abs() > 1e-9) {
                return Err(err(0, 0, format!("{what} harus berupa konstanta")));
            }
            Ok(first)
        }
        Value::Str(_) => Err(err(0, 0, format!("{what} harus berupa angka, bukan string"))),
        Value::Object(_) => Err(err(0, 0, format!("{what} harus berupa angka, bukan objek"))),
    }
}

pub fn const_period(v: &Value, what: &str) -> Result<usize, StrategyError> {
    let x = const_val(v, what)?;
    let r = x.round();
    if r < 1.0 || r > 10_000.0 {
        return Err(err(0, 0, format!("{what} harus bulat positif 1..10000")));
    }
    Ok(r as usize)
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Scalar(x) => x.is_finite() && *x != 0.0,
        Value::Series(a) => a.iter().any(|x| x.is_finite() && *x != 0.0),
        Value::Str(s) => !s.is_empty(),
        Value::Object(_) => true,
    }
}

fn bool_f(b: bool) -> f64 {
    if b {
        1.0
    } else {
        0.0
    }
}

fn builtin_var(key: &str) -> bool {
    matches!(
        key,
        "C" | "CLOSE"
            | "O"
            | "OPEN"
            | "H"
            | "HIGH"
            | "L"
            | "LOW"
            | "V"
            | "VOLUME"
            | "BARCOUNT"
            | "TRUE"
            | "FALSE"
            | "STOPTYPELOSS"
            | "STOPTYPEPROFIT"
            | "STOPTYPETRAILING"
            | "STOPTYPENBAR"
            | "STOPMODEDISABLE"
            | "STOPMODEPERCENT"
            | "STOPMODEPOINT"
            | "STOPMODEBARS"
    )
}

fn scalar_op(op: &str, x: f64, y: f64) -> f64 {
    match op {
        "+" => x + y,
        "-" => x - y,
        "*" => x * y,
        "/" => {
            if y == 0.0 {
                f64::NAN
            } else {
                x / y
            }
        }
        "%" => {
            if y == 0.0 {
                f64::NAN
            } else {
                x % y
            }
        }
        "^" => x.powf(y),
        "<" => bool_f(x < y),
        ">" => bool_f(x > y),
        "<=" => bool_f(x <= y),
        ">=" => bool_f(x >= y),
        "==" => bool_f(x == y),
        "!=" => bool_f(x != y),
        "&&" => bool_f(x.is_finite() && y.is_finite() && x != 0.0 && y != 0.0),
        "||" => bool_f(x.is_finite() && y.is_finite() && (x != 0.0 || y != 0.0)),
        _ => f64::NAN,
    }
}

fn apply_binary(op: &str, a: Value, b: Value, n: usize) -> Value {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => Value::Scalar(match op {
            "==" => bool_f(Rc::ptr_eq(&x, &y)),
            "!=" => bool_f(!Rc::ptr_eq(&x, &y)),
            _ => f64::NAN,
        }),
        (Value::Object(_), _) | (_, Value::Object(_)) => Value::Scalar(match op {
            "==" => 0.0,
            "!=" => 1.0,
            _ => f64::NAN,
        }),
        (Value::Str(x), Value::Str(y)) => Value::Scalar(match op {
            "==" => bool_f(x == y),
            "!=" => bool_f(x != y),
            "<" => bool_f(x < y),
            "<=" => bool_f(x <= y),
            ">" => bool_f(x > y),
            ">=" => bool_f(x >= y),
            "+" => return Value::Str(format!("{x}{y}")),
            _ => f64::NAN,
        }),
        (Value::Str(_), _) | (_, Value::Str(_)) => match op {
            "==" => Value::Scalar(0.0),
            "!=" => Value::Scalar(1.0),
            _ => Value::Scalar(f64::NAN),
        },
        (Value::Scalar(x), Value::Scalar(y)) => Value::Scalar(scalar_op(op, x, y)),
        (a, b) => {
            let av = as_series(&a, n);
            let bv = as_series(&b, n);
            Value::Series(Rc::new(
                (0..n).map(|i| scalar_op(op, av[i], bv[i])).collect(),
            ))
        }
    }
}

fn apply_unary(op: &str, a: Value, _n: usize) -> Value {
    let f = |x: f64| match op {
        "-" => -x,
        "+" => x,
        "!" => {
            if x.is_finite() && x == 0.0 {
                1.0
            } else {
                0.0
            }
        }
        _ => f64::NAN,
    };
    match a {
        Value::Scalar(x) => Value::Scalar(f(x)),
        Value::Series(s) => Value::Series(Rc::new(s.iter().map(|x| f(*x)).collect())),
        Value::Str(_) | Value::Object(_) => Value::Scalar(f64::NAN),
    }
}

pub struct Vm<'a> {
    pub n: usize,
    pub o: Rc<Vec<f64>>,
    pub h: Rc<Vec<f64>>,
    pub l: Rc<Vec<f64>>,
    pub c: Rc<Vec<f64>>,
    pub v: Rc<Vec<f64>>,
    pub ts: Vec<i64>,
    pub params: &'a BTreeMap<String, f64>,
    pub functions: HashMap<String, FunctionDef>,
    pub scopes: Vec<HashMap<String, Value>>,
    pub loop_depth: usize,
    pub call_depth: usize,
    pub directives: Directives,
    pub base_symbol: String,
    pub foreign: HashMap<String, ab_core::BarSeries>,
    pub current_foreign: Option<ForeignSel>,
    pub run: RunState,
    pub columns: Vec<crate::ExploreColumn>,
    pub text_columns: Vec<crate::ExploreTextColumn>,
    pub sort_columns: Vec<(String, bool)>,
    pub plot_shapes: Vec<crate::PlotShape>,
    pub host: Option<&'a mut dyn crate::backtester::BacktesterHost>,
    pub trade_cursor: usize,
    pub open_cursor: usize,
    pub signal_cursor: usize,
}

impl<'a> Vm<'a> {
    pub fn new(
        bars: &[Bar],
        params: &'a BTreeMap<String, f64>,
        functions: HashMap<String, FunctionDef>,
    ) -> Self {
        let n = bars.len();
        Vm {
            n,
            o: Rc::new(bars.iter().map(|b| b.open).collect()),
            h: Rc::new(bars.iter().map(|b| b.high).collect()),
            l: Rc::new(bars.iter().map(|b| b.low).collect()),
            c: Rc::new(bars.iter().map(|b| b.close).collect()),
            v: Rc::new(bars.iter().map(|b| b.volume).collect()),
            ts: bars.iter().map(|b| b.ts).collect(),
            params,
            functions,
            scopes: vec![HashMap::new()],
            loop_depth: 0,
            call_depth: 0,
            directives: Directives::default(),
            base_symbol: String::new(),
            foreign: HashMap::new(),
            current_foreign: None,
            run: RunState::default(),
            columns: Vec::new(),
            text_columns: Vec::new(),
            sort_columns: Vec::new(),
            plot_shapes: Vec::new(),
            host: None,
            trade_cursor: 0,
            open_cursor: 0,
            signal_cursor: 0,
        }
    }

    pub fn new_ctx(
        bars: &[Bar],
        params: &'a BTreeMap<String, f64>,
        functions: HashMap<String, FunctionDef>,
        base_symbol: &str,
        foreign: HashMap<String, ab_core::BarSeries>,
        run: RunState,
    ) -> Self {
        let mut vm = Self::new(bars, params, functions);
        vm.base_symbol = base_symbol.trim().to_ascii_uppercase();
        vm.foreign = foreign;
        vm.run = run;
        vm
    }

    pub fn set_host(&mut self, host: &'a mut dyn crate::backtester::BacktesterHost) {
        self.host = Some(host);
    }

    pub fn lookup(&self, key: &str) -> Option<Value> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.get(key) {
                return Some(v.clone());
            }
        }
        None
    }

    pub fn assign(&mut self, name: &str, value: Value, line: usize, col: usize) -> Result<(), StrategyError> {
        let key = name.to_ascii_uppercase();
        if builtin_var(&key) {
            return Err(err(
                line,
                col,
                format!("tidak bisa menimpa variabel bawaan '{name}'"),
            ));
        }
        self.scopes
            .last_mut()
            .expect("scope")
            .insert(key, value);
        Ok(())
    }

    fn assign_index(
        &mut self,
        name: &str,
        idx: f64,
        value: f64,
        line: usize,
        col: usize,
    ) -> Result<(), StrategyError> {
        let key = name.to_ascii_uppercase();
        if builtin_var(&key) {
            return Err(err(
                line,
                col,
                format!("tidak bisa menimpa variabel bawaan '{name}'"),
            ));
        }
        if !idx.is_finite() || idx.fract() != 0.0 {
            return Err(err(
                line,
                col,
                format!("indeks array '{name}' harus bilangan bulat (ditemukan {idx})"),
            ));
        }
        if idx < 0.0 {
            return Err(err(line, col, format!("indeks array '{name}' tidak boleh negatif")));
        }
        let i = idx as usize;
        if i >= self.n {
            return Err(err(
                line,
                col,
                format!(
                    "indeks {i} di luar jangkauan untuk '{name}' (BarCount = {})",
                    self.n
                ),
            ));
        }
        let has_local = self
            .scopes
            .last()
            .map(|s| s.contains_key(&key))
            .unwrap_or(false);
        if !has_local {
            // Ambil dari scope luar (global) bila ada, jika tidak mulai dari nol.
            let inherited = self
                .scopes
                .iter()
                .rev()
                .skip(1)
                .find_map(|s| s.get(&key).cloned());
            let series = match inherited {
                Some(Value::Series(a)) => (*a).clone(),
                Some(Value::Scalar(x)) => vec![x; self.n],
                Some(Value::Str(_)) | Some(Value::Object(_)) | None => vec![0.0; self.n],
            };
            self.scopes
                .last_mut()
                .expect("scope")
                .insert(key.clone(), Value::Series(Rc::new(series)));
        }
        let scope = self.scopes.last_mut().expect("scope");
        match scope.get_mut(&key) {
            Some(Value::Series(a)) => {
                Rc::make_mut(a)[i] = value;
                Ok(())
            }
            Some(Value::Scalar(x)) => {
                let mut series = vec![*x; self.n];
                series[i] = value;
                scope.insert(key, Value::Series(Rc::new(series)));
                Ok(())
            }
            Some(Value::Str(s)) => {
                let mut series = vec![0.0; self.n];
                series[i] = value;
                let _ = s;
                scope.insert(key, Value::Series(Rc::new(series)));
                Ok(())
            }
            Some(Value::Object(_)) => {
                let mut series = vec![0.0; self.n];
                series[i] = value;
                scope.insert(key, Value::Series(Rc::new(series)));
                Ok(())
            }
            None => unreachable!(),
        }
    }

    pub fn eval(&mut self, e: &Expr) -> Result<Value, StrategyError> {
        match &e.kind {
            ExprKind::Num(v) => Ok(Value::Scalar(*v)),
            ExprKind::Str(s) => Ok(Value::Str(s.clone())),
            ExprKind::Var(name) => {
                let key = name.to_ascii_uppercase();
                // Objek/variabel lokal yang dibuat lewat `o.prop = ...` boleh
                // membayangi nama builtin (mis. objek `o` pada contoh `o.x = 1`).
                if let Some(v) = self.lookup(&key) {
                    return Ok(v);
                }
                match key.as_str() {
                    "C" | "CLOSE" => return Ok(Value::Series(self.var_series("C", e.line, e.col)?)),
                    "O" | "OPEN" => return Ok(Value::Series(self.var_series("O", e.line, e.col)?)),
                    "H" | "HIGH" => return Ok(Value::Series(self.var_series("H", e.line, e.col)?)),
                    "L" | "LOW" => return Ok(Value::Series(self.var_series("L", e.line, e.col)?)),
                    "V" | "VOLUME" => return Ok(Value::Series(self.var_series("V", e.line, e.col)?)),
                    "BARCOUNT" => return Ok(Value::Scalar(self.n as f64)),
                    "TRUE" => return Ok(Value::Scalar(1.0)),
                    "FALSE" => return Ok(Value::Scalar(0.0)),
                    "ACTIONINDICATOR" => return Ok(Value::Scalar(1.0)),
                    "ACTIONCOMMENTARY" => return Ok(Value::Scalar(2.0)),
                    "ACTIONSCAN" => return Ok(Value::Scalar(3.0)),
                    "ACTIONEXPLORE" => return Ok(Value::Scalar(4.0)),
                    "ACTIONBACKTEST" => return Ok(Value::Scalar(5.0)),
                    "ACTIONPORTFOLIO" => return Ok(Value::Scalar(6.0)),
                    "ATCFLAGENABLEINBACKTEST" => return Ok(Value::Scalar(1.0)),
                    "ATCFLAGENABLEINEXPLORE" => return Ok(Value::Scalar(2.0)),
                    "ATCFLAGENABLEINSCAN" => return Ok(Value::Scalar(4.0)),
                    "ATCFLAGDEFAULT" => return Ok(Value::Scalar(0.0)),
                    "COLORRED" => return Ok(Value::Scalar(1.0)),
                    "COLORGREEN" => return Ok(Value::Scalar(2.0)),
                    "COLORBLUE" => return Ok(Value::Scalar(3.0)),
                    "COLORYELLOW" => return Ok(Value::Scalar(4.0)),
                    "COLORWHITE" => return Ok(Value::Scalar(5.0)),
                    "COLORBLACK" => return Ok(Value::Scalar(6.0)),
                    "STYLELINE" => return Ok(Value::Scalar(1.0)),
                    "STYLEHISTOGRAM" => return Ok(Value::Scalar(2.0)),
                    "STYLEDOTS" => return Ok(Value::Scalar(4.0)),
                    "STYLETHICK" => return Ok(Value::Scalar(8.0)),
                    "COMBINESUM" => return Ok(Value::Scalar(0.0)),
                    "COMBINEMAX" => return Ok(Value::Scalar(1.0)),
                    "COMBINEMIN" => return Ok(Value::Scalar(2.0)),
                    "COMBINEAVG" => return Ok(Value::Scalar(3.0)),
                    "COMBINELAST" => return Ok(Value::Scalar(4.0)),
                    "SHAPEUPARROW" => return Ok(Value::Scalar(1.0)),
                    "SHAPEDOWNARROW" => return Ok(Value::Scalar(2.0)),
                    "SHAPESQUARE" => return Ok(Value::Scalar(3.0)),
                    "SHAPECIRCLE" => return Ok(Value::Scalar(4.0)),
                    "STOPTYPELOSS" => return Ok(Value::Scalar(0.0)),
                    "STOPTYPEPROFIT" => return Ok(Value::Scalar(1.0)),
                    "STOPTYPETRAILING" => return Ok(Value::Scalar(2.0)),
                    "STOPTYPENBAR" => return Ok(Value::Scalar(3.0)),
                    "STOPMODEDISABLE" => return Ok(Value::Scalar(0.0)),
                    "STOPMODEPERCENT" => return Ok(Value::Scalar(1.0)),
                    "STOPMODEPOINT" => return Ok(Value::Scalar(2.0)),
                    "STOPMODEBARS" => return Ok(Value::Scalar(3.0)),
                    _ => {}
                }
                self.lookup(&key).ok_or_else(|| {
                    err(
                        e.line,
                        e.col,
                        format!("variabel tidak dikenal: {name}"),
                    )
                })
            }
            ExprKind::Unary(op, inner) => {
                let a = self.eval(inner)?;
                Ok(apply_unary(op, a, self.n))
            }
            ExprKind::Binary(op, l, r) => {
                let a = self.eval(l)?;
                let b = self.eval(r)?;
                let a_str = matches!(a, Value::Str(_));
                let b_str = matches!(b, Value::Str(_));
                if a_str != b_str {
                    return Err(err(
                        e.line,
                        e.col,
                        format!("operator '{op}' tidak bisa mencampur string dengan angka/series"),
                    ));
                }
                Ok(apply_binary(op, a, b, self.n))
            }
            ExprKind::Ternary(c, t, f) => {
                let cv = self.eval(c)?;
                match cv {
                    Value::Scalar(x) => {
                        if x.is_finite() && x != 0.0 {
                            self.eval(t)
                        } else {
                            self.eval(f)
                        }
                    }
                    Value::Series(cs) => {
                        let tv = as_series(&self.eval(t)?, self.n);
                        let fv = as_series(&self.eval(f)?, self.n);
                        Ok(Value::Series(Rc::new(
                            (0..self.n)
                                .map(|i| {
                                    if cs[i].is_finite() && cs[i] != 0.0 {
                                        tv[i]
                                    } else {
                                        fv[i]
                                    }
                                })
                                .collect(),
                        )))
                    }
                    Value::Str(_) => Err(err(e.line, e.col, "kondisi ?: tidak boleh string")),
                    Value::Object(_) => self.eval(t),
                }
            }
            ExprKind::Index(base, idx) => {
                let iv = self.eval(idx)?;
                let i = const_val(&iv, "indeks array").map_err(|e0| {
                    err(
                        idx.line,
                        idx.col,
                        format!("indeks array harus skalar: {}", strip_prefix_err(&e0)),
                    )
                })?;
                if !i.is_finite() || i.fract() != 0.0 {
                    return Err(err(
                        idx.line,
                        idx.col,
                        format!("indeks array harus bilangan bulat (ditemukan {i})"),
                    ));
                }
                if i < 0.0 {
                    return Err(err(idx.line, idx.col, "indeks array tidak boleh negatif"));
                }
                let ii = i as usize;
                match self.eval(base)? {
                    Value::Series(a) => {
                        if ii < a.len() {
                            Ok(Value::Scalar(a[ii]))
                        } else {
                            Ok(Value::Scalar(f64::NAN))
                        }
                    }
                    Value::Scalar(_) => Err(err(
                        e.line,
                        e.col,
                        "tidak bisa mengindeks nilai skalar; hanya array yang bisa di-index",
                    )),
                    Value::Str(_) => Err(err(
                        e.line,
                        e.col,
                        "tidak bisa mengindeks nilai string",
                    )),
                    Value::Object(_) => Err(err(
                        e.line,
                        e.col,
                        "tidak bisa mengindeks nilai objek",
                    )),
                }
            }
            ExprKind::Member(base, field) => {
                let b = self.eval(base)?;
                self.get_property(b, field, e.line, e.col)
            }
            ExprKind::MethodCall(base, method, args) => {
                let b = self.eval(base)?;
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.eval(a)?);
                }
                self.call_method(b, method, vals, e.line, e.col)
            }
            ExprKind::Call(name, args) => {
                let up = name.to_ascii_uppercase();
                if up == "GETBACKTESTEROBJECT" {
                    if !args.is_empty() {
                        return Err(err(e.line, e.col, "GetBacktesterObject tidak menerima argumen"));
                    }
                    if self.host.is_none() {
                        return Err(err(e.line, e.col, "GetBacktesterObject hanya tersedia di custom backtester (actionPortfolio/actionBacktest)"));
                    }
                    return Ok(Value::Object(Rc::new(std::cell::RefCell::new(ObjectVal {
                        props: BTreeMap::new(),
                        kind: ObjectKind::Backtester,
                        read_only: true,
                    }))));
                }
                if up == "ISOBJECT" {
                    if args.len() != 1 {
                        return Err(err(e.line, e.col, "IsObject butuh 1 argumen"));
                    }
                    let v = self.eval(&args[0])?;
                    return Ok(Value::Scalar(if matches!(v, Value::Object(_)) { 1.0 } else { 0.0 }));
                }
                if up == "OPTIMIZE" || up == "PARAM" {
                    let p: FormulaParam = parse_optimize_args(&up, args, e.line, e.col)?;
                    let v = self.params.get(&p.name).copied().unwrap_or(p.default);
                    return Ok(Value::Scalar(v));
                }
                // Fungsi dengan argumen string literal.
                if let Some(v) = self.eval_directive_call(&up, name, args, e.line, e.col)? {
                    return Ok(v);
                }
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.eval(a)?);
                }
                if let Some(v) = super::multi::call_multi(self, &up, name, &vals, e.line, e.col)? {
                    return Ok(v);
                }
                if let Some(f) = self.functions.get(&up).cloned() {
                    return self.call_user_function(&f, vals, e.line, e.col);
                }
                match builtins::call_builtin(self, &up, name, &vals, e.line, e.col)? {
                    Some(v) => Ok(v),
                    None => Err(err(
                        e.line,
                        e.col,
                        format!("fungsi tidak dikenal: {name}"),
                    )),
                }
            }
        }
    }

    fn call_user_function(
        &mut self,
        f: &FunctionDef,
        args: Vec<Value>,
        line: usize,
        col: usize,
    ) -> Result<Value, StrategyError> {
        if args.len() != f.params.len() {
            return Err(err(
                line,
                col,
                format!(
                    "fungsi {} butuh {} argumen, diberikan {}",
                    f.name,
                    f.params.len(),
                    args.len()
                ),
            ));
        }
        if self.call_depth >= 64 {
            return Err(err(
                line,
                col,
                format!("rekursi fungsi {} melebihi batas 64", f.name),
            ));
        }
        let mut local = HashMap::new();
        for (p, a) in f.params.iter().zip(args.into_iter()) {
            local.insert(p.to_ascii_uppercase(), a);
        }
        self.scopes.push(local);
        self.call_depth += 1;
        let saved_loop = self.loop_depth;
        self.loop_depth = 0;
        let mut result: Result<Option<Value>, StrategyError> = Ok(None);
        for s in &f.body {
            match self.exec_stmt(s) {
                Ok(Flow::Normal) => {}
                Ok(Flow::Return(v)) => {
                    result = Ok(Some(v));
                    break;
                }
                Ok(Flow::Break) => {
                    result = Err(err(
                        line,
                        col,
                        format!("break di luar loop dalam fungsi {}", f.name),
                    ));
                    break;
                }
                Ok(Flow::Continue) => {
                    result = Err(err(
                        line,
                        col,
                        format!("continue di luar loop dalam fungsi {}", f.name),
                    ));
                    break;
                }
                Err(e0) => {
                    result = Err(e0);
                    break;
                }
            }
        }
        self.loop_depth = saved_loop;
        self.call_depth -= 1;
        self.scopes.pop();
        match result? {
            Some(v) => Ok(v),
            None => Err(err(
                line,
                col,
                format!("fungsi {} selesai tanpa statement return", f.name),
            )),
        }
    }

    pub fn exec_stmt(&mut self, s: &Stmt) -> Result<Flow, StrategyError> {
        match s {
            Stmt::Assign {
                name,
                expr,
                line,
                col,
            } => {
                let v = self.eval(expr)?;
                self.assign(name, v, *line, *col)?;
                Ok(Flow::Normal)
            }
            Stmt::IndexAssign {
                name,
                index,
                expr,
                line,
                col,
            } => {
                let iv = self.eval(index)?;
                let idx = const_val(&iv, "indeks array")?;
                let v = self.eval(expr)?;
                let val = const_val(&v, "nilai assignment elemen array")?;
                self.assign_index(name, idx, val, *line, *col)?;
                Ok(Flow::Normal)
            }
            Stmt::CompoundAssign {
                name,
                op,
                expr,
                line,
                col,
            } => {
                let key = name.to_ascii_uppercase();
                let cur = match key.as_str() {
                    "C" | "CLOSE" => Value::Series(self.var_series("C", *line, *col)?),
                    "O" | "OPEN" => Value::Series(self.var_series("O", *line, *col)?),
                    "H" | "HIGH" => Value::Series(self.var_series("H", *line, *col)?),
                    "L" | "LOW" => Value::Series(self.var_series("L", *line, *col)?),
                    "V" | "VOLUME" => Value::Series(self.var_series("V", *line, *col)?),
                    "BARCOUNT" => Value::Scalar(self.n as f64),
                    _ => self.lookup(&key).ok_or_else(|| {
                        err(
                            *line,
                            *col,
                            format!("variabel tidak dikenal: {name} (pada '{}=')", op),
                        )
                    })?,
                };
                let rhs = self.eval(expr)?;
                let nv = apply_binary(op, cur, rhs, self.n);
                self.assign(name, nv, *line, *col)?;
                Ok(Flow::Normal)
            }
            Stmt::IncDec {
                name,
                delta,
                line,
                col,
            } => {
                let key = name.to_ascii_uppercase();
                let cur = self.lookup(&key).ok_or_else(|| {
                    err(
                        *line,
                        *col,
                        format!("variabel tidak dikenal: {name} (pada '{}')", if *delta > 0.0 { "++" } else { "--" }),
                    )
                })?;
                let x = const_val(&cur, name)?;
                self.assign(name, Value::Scalar(x + delta), *line, *col)?;
                Ok(Flow::Normal)
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                line,
                col,
            } => {
                let cv = self.eval(cond)?;
                let b = match cv {
                    Value::Scalar(x) => x.is_finite() && x != 0.0,
                    Value::Object(_) => true,
                    Value::Series(_) => {
                        return Err(err(
                            *line,
                            *col,
                            "kondisi if harus skalar; gunakan IIf() atau operator ?: untuk kondisi array",
                        ))
                    }
                    Value::Str(_) => {
                        return Err(err(*line, *col, "kondisi if tidak boleh string"))
                    }
                };
                if b {
                    self.exec_block(then_block)
                } else if let Some(eb) = else_block {
                    self.exec_block(eb)
                } else {
                    Ok(Flow::Normal)
                }
            }
            Stmt::For {
                init,
                cond,
                update,
                body,
                line,
                col,
            } => {
                if let Some(i) = init {
                    self.exec_stmt(i)?;
                }
                const MAX_ITER: usize = 5_000_000;
                for _ in 0..MAX_ITER {
                    if let Some(c) = cond {
                        let cv = self.eval(c)?;
                        let b = match cv {
                            Value::Scalar(x) => x.is_finite() && x != 0.0,
                            Value::Object(_) => true,
                            Value::Series(_) => {
                                return Err(err(
                                    c.line,
                                    c.col,
                                    "kondisi for harus skalar; gunakan perulangan per indeks dengan C[i]",
                                ))
                            }
                            Value::Str(_) => {
                                return Err(err(c.line, c.col, "kondisi for tidak boleh string"))
                            }
                        };
                        if !b {
                            return Ok(Flow::Normal);
                        }
                    }
                    self.loop_depth += 1;
                    let flow = self.exec_block(body);
                    self.loop_depth -= 1;
                    match flow? {
                        Flow::Normal => {}
                        Flow::Continue => {}
                        Flow::Break => return Ok(Flow::Normal),
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                    if let Some(u) = update {
                        self.exec_stmt(u)?;
                    }
                }
                Err(err(
                    *line,
                    *col,
                    "perulangan for melebihi batas 5.000.000 iterasi",
                ))
            }
            Stmt::While {
                cond,
                body,
                line,
                col,
            } => {
                const MAX_ITER: usize = 5_000_000;
                for _ in 0..MAX_ITER {
                    let cv = self.eval(cond)?;
                    let b = match cv {
                        Value::Scalar(x) => x.is_finite() && x != 0.0,
                        Value::Object(_) => true,
                        Value::Series(_) => {
                            return Err(err(
                                cond.line,
                                cond.col,
                                "kondisi while harus skalar",
                            ))
                        }
                        Value::Str(_) => {
                            return Err(err(cond.line, cond.col, "kondisi while tidak boleh string"))
                        }
                    };
                    if !b {
                        return Ok(Flow::Normal);
                    }
                    self.loop_depth += 1;
                    let flow = self.exec_block(body);
                    self.loop_depth -= 1;
                    match flow? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => return Ok(Flow::Normal),
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                }
                Err(err(
                    *line,
                    *col,
                    "perulangan while melebihi batas 5.000.000 iterasi",
                ))
            }
            Stmt::Break { line, col } => {
                if self.loop_depth == 0 {
                    Err(err(*line, *col, "break hanya boleh dipakai di dalam loop"))
                } else {
                    Ok(Flow::Break)
                }
            }
            Stmt::Continue { line, col } => {
                if self.loop_depth == 0 {
                    Err(err(*line, *col, "continue hanya boleh dipakai di dalam loop"))
                } else {
                    Ok(Flow::Continue)
                }
            }
            Stmt::Return { value, line, col } => {
                if self.call_depth == 0 {
                    return Err(err(*line, *col, "return hanya boleh dipakai di dalam function"));
                }
                match value {
                    Some(v) => Ok(Flow::Return(self.eval(v)?)),
                    None => Err(err(*line, *col, "return harus diikuti nilai/ekspresi")),
                }
            }
            Stmt::PropAssign { target, expr, line, col } => {
                let rhs = self.eval(expr)?;
                let (base_expr, field) = match &target.kind {
                    ExprKind::Member(base, f) => (base.as_ref(), f.clone()),
                    _ => return Err(err(*line, *col, "target assignment properti tidak valid")),
                };
                // `o.x = 1` pada variabel yang belum ada membuat objek generik lokal.
                let base_val = if let ExprKind::Var(vname) = &base_expr.kind {
                    let key = vname.to_ascii_uppercase();
                    match self.lookup(&key) {
                        Some(v) => v,
                        None => {
                            let obj = Value::Object(Rc::new(std::cell::RefCell::new(ObjectVal {
                                props: BTreeMap::new(),
                                kind: ObjectKind::Generic,
                                read_only: false,
                            })));
                            self.scopes
                                .last_mut()
                                .expect("scope")
                                .insert(key, obj.clone());
                            obj
                        }
                    }
                } else {
                    self.eval(base_expr)?
                };
                let Value::Object(obj) = base_val else {
                    return Err(err(*line, *col, "assignment properti hanya berlaku untuk objek"));
                };
                let mut b = obj.borrow_mut();
                if b.read_only || !matches!(b.kind, ObjectKind::Generic) {
                    return Err(err(*line, *col, format!("properti '{field}' read-only")));
                }
                b.props.insert(field.to_ascii_uppercase(), rhs);
                Ok(Flow::Normal)
            }
            Stmt::Block(b) => self.exec_block(b),
            Stmt::ExprStmt(e) => {
                self.eval(e)?;
                Ok(Flow::Normal)
            }
        }
    }

    pub fn exec_block(&mut self, b: &[Stmt]) -> Result<Flow, StrategyError> {
        for s in b {
            match self.exec_stmt(s)? {
                Flow::Normal => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal)
    }

    pub fn to_signal_set(&self) -> SignalSet {
        let n = self.n;
        let globals = self.scopes.first().cloned().unwrap_or_default();
        let find = |name: &str| -> Option<Value> { globals.get(&name.to_ascii_uppercase()).cloned() };
        let to_bool = |v: Option<Value>| -> Vec<bool> {
            match v {
                Some(Value::Scalar(x)) => vec![x.is_finite() && x != 0.0; n],
                Some(Value::Series(a)) => (0..n)
                    .map(|i| a.get(i).copied().map(|x| x.is_finite() && x != 0.0).unwrap_or(false))
                    .collect(),
                Some(Value::Str(_)) | Some(Value::Object(_)) | None => vec![false; n],
            }
        };
        let mut sig = SignalSet {
            entry_long: to_bool(find("BUY")),
            exit_long: to_bool(find("SELL")),
            entry_short: to_bool(find("SHORT")),
            exit_short: to_bool(find("COVER")),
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
            directives: crate::TradeDirectives::default(),
            series: BTreeMap::new(),
            filter: None,
            columns: Vec::new(),
            text_columns: Vec::new(),
            sort_columns: Vec::new(),
            plot_shapes: Vec::new(),
        };
        let to_opt_vec = |v: Option<Value>| -> Option<Vec<f64>> {
            v.map(|val| match val {
                Value::Scalar(x) => vec![x; n],
                Value::Series(a) => (0..n).map(|i| a.get(i).copied().unwrap_or(f64::NAN)).collect(),
                Value::Str(_) | Value::Object(_) => vec![f64::NAN; n],
            })
        };
        sig.buy_price = to_opt_vec(find("BUYPRICE"));
        sig.sell_price = to_opt_vec(find("SELLPRICE"));
        sig.short_price = to_opt_vec(find("SHORTPRICE"));
        sig.cover_price = to_opt_vec(find("COVERPRICE"));
        sig.buy_order_type = to_opt_vec(find("BUYORDERTYPE"));
        sig.sell_order_type = to_opt_vec(find("SELLORDERTYPE"));
        sig.short_order_type = to_opt_vec(find("SHORTORDERTYPE"));
        sig.cover_order_type = to_opt_vec(find("COVERORDERTYPE"));
        sig.buy_limit_price = to_opt_vec(find("BUYLIMITPRICE"));
        sig.buy_stop_price = to_opt_vec(find("BUYSTOPPRICE"));
        sig.sell_limit_price = to_opt_vec(find("SELLLIMITPRICE"));
        sig.sell_stop_price = to_opt_vec(find("SELLSTOPPRICE"));
        sig.short_limit_price = to_opt_vec(find("SHORTLIMITPRICE"));
        sig.short_stop_price = to_opt_vec(find("SHORTSTOPPRICE"));
        sig.cover_limit_price = to_opt_vec(find("COVERLIMITPRICE"));
        sig.cover_stop_price = to_opt_vec(find("COVERSTOPPRICE"));
        if find("SCALEIN").is_some() {
            sig.scale_in = Some(to_bool(find("SCALEIN")));
        }
        if find("SCALEOUT").is_some() {
            sig.scale_out = Some(to_bool(find("SCALEOUT")));
        }
        {
            let mut dirs = crate::TradeDirectives::default();
            dirs.trade_delays = self.directives.trade_delays.map(|d| {
                [
                    d[0].max(0) as usize,
                    d[1].max(0) as usize,
                    d[2].max(0) as usize,
                    d[3].max(0) as usize,
                ]
            });
            if let Some(OptionValue::Num(x)) = self.directives.options.get("INITIALEQUITY") {
                dirs.initial_equity = Some(*x);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("ROUNDLOTSIZE") {
                dirs.round_lot_size = Some(x.round().max(1.0) as u32);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("ALLOWPOSITIONSHRINKING") {
                dirs.allow_position_shrinking = Some(*x != 0.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("PRICEBOUNDCHECKING") {
                dirs.price_bound_checking = *x != 0.0;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("ALLOWSAMEBAREXIT") {
                dirs.allow_same_bar_exit = *x != 0.0;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("REVERSESIGNALFORCESEXIT") {
                dirs.reverse_signal_forces_exit = *x != 0.0;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("HOLDMINBARS") {
                dirs.hold_min_bars = x.round().max(0.0) as usize;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("HOLDMINDAYS") {
                dirs.hold_min_days = x.round().max(0.0) as usize;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("MAXTRADED") {
                dirs.max_traded_pct = if *x > 0.0 { Some(*x) } else { None };
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("SETTLEMENTDELAY") {
                dirs.settlement_delay_days = x.round().max(0.0) as usize;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("EARLYEXITBARS") {
                dirs.early_exit_bars = x.round().max(0.0) as usize;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("EARLYEXITDAYS") {
                dirs.early_exit_days = x.round().max(0.0) as usize;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("EARLYEXITFEE") {
                dirs.early_exit_fee_pct = (*x).max(0.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("DISABLERUINSTOP") {
                dirs.disable_ruin_stop = *x != 0.0;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("FUTURESMODE") {
                dirs.futures_mode = *x != 0.0;
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("ACCOUNTMARGIN") {
                dirs.account_margin = x.clamp(0.0, 100.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("MARGINDEPOSIT") {
                dirs.margin_deposit = x.max(0.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("POINTVALUE") {
                dirs.point_value = if *x > 0.0 { *x } else { 1.0 };
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("TICKSIZE") {
                dirs.tick_size = x.max(0.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("MINSHARES") {
                dirs.min_shares = x.max(0.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("MINPOSVALUE") {
                dirs.min_pos_value = x.max(0.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("INTERESTRATE") {
                dirs.interest_rate_pct = x.max(0.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("COMMISSIONMODE") {
                dirs.commission_mode = Some(x.round().clamp(0.0, 3.0) as u8);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("ORDERTYPE") {
                dirs.order_type = Some(x.round().clamp(0.0, 3.0) as u8);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("TIMEINFORCE") {
                dirs.time_in_force = Some(if *x != 0.0 { 1 } else { 0 });
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("MAXVOLUMEPERCENT") {
                dirs.max_volume_pct = Some(x.clamp(0.0, 100.0));
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("MINFILLQTY") {
                dirs.min_fill_qty = Some(x.max(0.0));
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("ALLOWPARTIALFILLS") {
                dirs.allow_partial_fills = Some(*x != 0.0);
            }
            if let Some(OptionValue::Num(x)) = self.directives.options.get("MAXPENDINGBARS") {
                dirs.max_pending_bars = Some(x.round().max(0.0) as u32);
            }
            for sd in &self.directives.stops {
                let kind = match sd.stop_type.round() as i32 {
                    0 => crate::StopKind::Loss,
                    1 => crate::StopKind::Profit,
                    2 => crate::StopKind::Trailing,
                    3 => crate::StopKind::NBar,
                    _ => continue,
                };
                let mode = match sd.mode.round() as i32 {
                    1 => crate::StopMode::Percent,
                    2 => crate::StopMode::Point,
                    3 => crate::StopMode::Bars,
                    _ => continue,
                };
                dirs.stops.push(crate::StopSpec {
                    kind,
                    mode,
                    amount: sd.amount.clone(),
                    activation_floor: sd.activation_floor,
                    exit_at_stop: sd.exit_at_stop,
                    volatile: sd.volatile,
                    reentry_delay: sd.reentry_delay,
                    valid_from: sd.valid_from,
                    valid_to: sd.valid_to,
                });
            }
            dirs.stop_precedence = self.directives.stop_precedence;
            dirs.optimizer_engine = self.directives.optimizer_engine.clone();
            dirs.optimizer_options = self.directives.optimizer_options.clone();
            dirs.optimizer_option_strings = self.directives.optimizer_option_strings.clone();
            sig.directives = dirs;
        }
        if let Some(ps) = find("POSITIONSIZE") {
            let arr: Vec<f64> = match ps {
                Value::Scalar(x) => vec![x; n],
                Value::Series(a) => (0..n).map(|i| a.get(i).copied().unwrap_or(f64::NAN)).collect(),
                Value::Str(_) | Value::Object(_) => vec![f64::NAN; n],
            };
            let mut pct = vec![f64::NAN; n];
            let mut amt = vec![f64::NAN; n];
            let mut any = false;
            for i in 0..n {
                let x = arr[i];
                if x.is_finite() {
                    if x < 0.0 {
                        pct[i] = (-x).clamp(0.0, 100.0);
                        any = true;
                    } else if x > 0.0 {
                        amt[i] = x;
                        any = true;
                    }
                }
            }
            if any {
                sig.position_pct = Some(pct);
                sig.position_amount = Some(amt);
            }
        }
        let reserved = [
            "BUY",
            "SELL",
            "SHORT",
            "COVER",
            "POSITIONSIZE",
            "BUYPRICE",
            "SELLPRICE",
            "SHORTPRICE",
            "COVERPRICE",
            "SCALEIN",
            "SCALEOUT",
            "BUYORDERTYPE",
            "SELLORDERTYPE",
            "SHORTORDERTYPE",
            "COVERORDERTYPE",
            "BUYLIMITPRICE",
            "BUYSTOPPRICE",
            "SELLLIMITPRICE",
            "SELLSTOPPRICE",
            "SHORTLIMITPRICE",
            "SHORTSTOPPRICE",
            "COVERLIMITPRICE",
            "COVERSTOPPRICE",
            "FILTER",
        ];
        let mut names: Vec<&String> = globals.keys().collect();
        names.sort();
        for k in names {
            if reserved.contains(&k.as_str()) {
                continue;
            }
            let vals: Vec<f64> = match &globals[k] {
                Value::Scalar(x) => vec![*x; n],
                Value::Series(a) => (0..n).map(|i| a.get(i).copied().unwrap_or(f64::NAN)).collect(),
                Value::Str(_) | Value::Object(_) => continue,
            };
            sig.series.insert(k.clone(), vals);
        }
        // Filter untuk Scan/Explore.
        if let Some(f) = find("FILTER") {
            let fv = match f {
                Value::Scalar(x) => vec![x.is_finite() && x != 0.0; n],
                Value::Series(a) => (0..n)
                    .map(|i| a.get(i).copied().map(|x| x.is_finite() && x != 0.0).unwrap_or(false))
                    .collect(),
                Value::Str(_) | Value::Object(_) => vec![false; n],
            };
            sig.filter = Some(fv);
        }
        sig.columns = self.columns.clone();
        sig.text_columns = self.text_columns.clone();
        sig.sort_columns = self.sort_columns.clone();
        sig.plot_shapes = self.plot_shapes.clone();
        sig
    }

    fn get_property(
        &mut self,
        base: Value,
        field: &str,
        line: usize,
        col: usize,
    ) -> Result<Value, StrategyError> {
        let Value::Object(obj) = base else {
            return Err(err(line, col, format!("akses properti '{field}' hanya berlaku untuk objek")));
        };
        let kind = obj.borrow().kind.clone();
        match kind {
            ObjectKind::Generic => {
                let key = field.to_ascii_uppercase();
                if let Some(v) = obj.borrow().props.get(&key) {
                    return Ok(v.clone());
                }
                Err(err(line, col, format!("properti objek tidak dikenal: {field}")))
            }
            ObjectKind::Backtester => {
                let key = field.to_ascii_lowercase();
                let Some(host) = self.host.as_deref_mut() else {
                    return Err(err(line, col, "objek Backtester tanpa host engine"));
                };
                match key.as_str() {
                    "cash" => Ok(Value::Scalar(host.cash())),
                    "equity" => Ok(Value::Scalar(host.equity())),
                    "initialequity" => Ok(Value::Scalar(host.initial_equity())),
                    "positioncount" => Ok(Value::Scalar(host.position_count() as f64)),
                    "longcount" => Ok(Value::Scalar(host.long_count() as f64)),
                    "shortcount" => Ok(Value::Scalar(host.short_count() as f64)),
                    "bars" => Ok(Value::Scalar(host.bars() as f64)),
                    "symbol" => Ok(Value::Str(host.symbol())),
                    "symbols" => {
                        let mut v = BTreeMap::new();
                        for (i, s) in host.symbols().into_iter().enumerate() {
                            v.insert(i.to_string(), Value::Str(s));
                        }
                        Ok(Value::Object(Rc::new(std::cell::RefCell::new(ObjectVal {
                            props: v,
                            kind: ObjectKind::Generic,
                            read_only: true,
                        }))))
                    }
                    "stats" => Ok(Value::Object(Rc::new(std::cell::RefCell::new(ObjectVal {
                        props: BTreeMap::new(),
                        kind: ObjectKind::Stats(host.stats()),
                        read_only: true,
                    })))),
                    "settings" | "price" => Ok(Value::Object(Rc::new(std::cell::RefCell::new(ObjectVal {
                        props: BTreeMap::new(),
                        kind: ObjectKind::Generic,
                        read_only: true,
                    })))),
                    _ => Err(err(line, col, format!("properti Backtester tidak dikenal: {field}"))),
                }
            }
            ObjectKind::Trade(t) => {
                let key = field.to_ascii_lowercase();
                let num = |x: f64| Value::Scalar(x);
                let b = |x: bool| Value::Scalar(if x { 1.0 } else { 0.0 });
                match key.as_str() {
                    "symbol" => Ok(Value::Str(t.symbol)),
                    "entryprice" => Ok(num(t.entry_price)),
                    "exitprice" => Ok(num(t.exit_price)),
                    "entrytime" => Ok(num(t.entry_time as f64)),
                    "exittime" => Ok(num(t.exit_time as f64)),
                    "shares" => Ok(num(t.shares)),
                    "pnl" => Ok(num(t.pnl)),
                    "commission" => Ok(num(t.commission)),
                    "barsintrade" => Ok(num(t.bars_in_trade as f64)),
                    "islong" => Ok(b(t.is_long)),
                    "isopen" => Ok(b(t.is_open)),
                    "reason" => Ok(Value::Str(t.reason)),
                    "legindex" => Ok(num(t.leg_index as f64)),
                    _ => Err(err(line, col, format!("properti Trade tidak dikenal: {field}"))),
                }
            }
            ObjectKind::OpenPos(p) => {
                let key = field.to_ascii_lowercase();
                let num = |x: f64| Value::Scalar(x);
                let b = |x: bool| Value::Scalar(if x { 1.0 } else { 0.0 });
                match key.as_str() {
                    "symbol" => Ok(Value::Str(p.symbol)),
                    "shares" => Ok(num(p.shares)),
                    "price" => Ok(num(p.price)),
                    "entryprice" => Ok(num(p.entry_price)),
                    "pnl" => Ok(num(p.pnl)),
                    "islong" => Ok(b(p.is_long)),
                    _ => Err(err(line, col, format!("properti OpenPos tidak dikenal: {field}"))),
                }
            }
            ObjectKind::Signal(sg) => {
                let key = field.to_ascii_lowercase();
                let num = |x: f64| Value::Scalar(x);
                let b = |x: bool| Value::Scalar(if x { 1.0 } else { 0.0 });
                match key.as_str() {
                    "symbol" => Ok(Value::Str(sg.symbol)),
                    "bar" => Ok(num(sg.bar as f64)),
                    "isbuy" => Ok(b(sg.is_buy)),
                    "issell" => Ok(b(sg.is_sell)),
                    "isshort" => Ok(b(sg.is_short)),
                    "iscover" => Ok(b(sg.is_cover)),
                    "price" => Ok(num(sg.price)),
                    "score" => Ok(num(sg.score)),
                    "positionsize" => Ok(num(sg.position_size)),
                    _ => Err(err(line, col, format!("properti Signal tidak dikenal: {field}"))),
                }
            }
            ObjectKind::Stats(st) => {
                let key = field.to_ascii_lowercase();
                let n = |x: f64| Value::Scalar(x);
                match key.as_str() {
                    "netprofit" => Ok(n(st.net_profit)),
                    "car" => Ok(n(st.car)),
                    "maxdrawdown" => Ok(n(st.max_drawdown)),
                    "sharpe" => Ok(n(st.sharpe)),
                    "numtrades" => Ok(n(st.num_trades as f64)),
                    "winrate" => Ok(n(st.win_rate)),
                    "profitfactor" => Ok(n(st.profit_factor)),
                    "totalreturn" => Ok(n(st.total_return)),
                    "cagr" => Ok(n(st.cagr)),
                    "finalequity" => Ok(n(st.final_equity)),
                    "initialequity" => Ok(n(st.initial_equity)),
                    "commission" => Ok(n(st.commission)),
                    "slippage" => Ok(n(st.slippage)),
                    "exposure" => Ok(n(st.exposure)),
                    "ulcerindex" => Ok(n(st.ulnar_index)),
                    "recoveryfactor" => Ok(n(st.recovery_factor)),
                    "payoffratio" => Ok(n(st.payoff_ratio)),
                    _ => Err(err(line, col, format!("properti Stats tidak dikenal: {field}"))),
                }
            }
        }
    }

    fn call_method(
        &mut self,
        base: Value,
        method: &str,
        args: Vec<Value>,
        line: usize,
        col: usize,
    ) -> Result<Value, StrategyError> {
        let Value::Object(obj) = base else {
            return Err(err(line, col, format!("pemanggilan method '{method}' hanya untuk objek")));
        };
        let kind = obj.borrow().kind.clone();
        let bar_idx = self.run.bar_index.max(0.0) as usize;
        let numeric_at = |v: &Value, what: &str| -> Result<f64, StrategyError> {
            match v {
                Value::Series(a) => {
                    let x = a.get(bar_idx).copied().or_else(|| a.last().copied()).unwrap_or(f64::NAN);
                    if x.is_finite() { Ok(x) } else { Err(err(line, col, format!("{what} tidak hingga"))) }
                }
                Value::Scalar(x) if x.is_finite() => Ok(*x),
                _ => Err(err(line, col, format!("{what} harus berupa angka"))),
            }
        };
        let numeric = numeric_at;
        let stringy = |v: &Value, what: &str| -> Result<String, StrategyError> {
            value_as_str(v).ok_or_else(|| err(line, col, format!("{what} harus berupa string")))
        };
        match kind {
            ObjectKind::Generic => {
                let up = method.to_ascii_uppercase();
                if let Some(f) = self.functions.get(&up).cloned() {
                    return self.call_user_function(&f, args, line, col);
                }
                if let Some(Value::Object(inner)) = obj.borrow().props.get(&up).cloned() {
                    let _ = inner;
                }
                Err(err(line, col, format!("method tidak dikenal pada objek: {method}")))
            }
            ObjectKind::Backtester => {
                let key = method.to_ascii_lowercase();
                match key.as_str() {
                    "preprocess" => {
                        let Some(host) = self.host.as_deref_mut() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        host.pre_process().map_err(|m| err(line, col, m))?;
                        Ok(Value::Scalar(1.0))
                    }
                    "postprocess" => {
                        let Some(host) = self.host.as_deref_mut() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        host.post_process().map_err(|m| err(line, col, m))?;
                        Ok(Value::Scalar(1.0))
                    }
                    "processtradesignals" => {
                        if args.len() != 1 {
                            return Err(err(line, col, "ProcessTradeSignals butuh 1 argumen (bar)"));
                        }
                        let bar = numeric(&args[0], "bar")?;
                        if !bar.is_finite() || bar.fract() != 0.0 || bar < 0.0 {
                            return Err(err(line, col, "ProcessTradeSignals: bar harus bilangan bulat >= 0"));
                        }
                        let Some(host) = self.host.as_deref_mut() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        host.process_trade_signals(bar as usize).map_err(|m| err(line, col, m))?;
                        self.run.bar_index = bar;
                        self.run.last_bar_in_range = bar;
                        Ok(Value::Scalar(1.0))
                    }
                    "handlestops" => {
                        let bar = if args.len() == 1 {
                            let v = numeric(&args[0], "bar")?;
                            if !v.is_finite() || v.fract() != 0.0 || v < 0.0 {
                                return Err(err(line, col, "HandleStops: bar harus bilangan bulat >= 0"));
                            }
                            Some(v as usize)
                        } else {
                            None
                        };
                        let Some(host) = self.host.as_deref_mut() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        if let Some(b) = bar {
                            host.process_trade_signals(b).map_err(|m| err(line, col, m))?;
                        } else {
                            host.handle_stops().map_err(|m| err(line, col, m))?;
                        }
                        Ok(Value::Scalar(1.0))
                    }
                    "getfirsttrade" | "getnexttrade" => {
                        let Some(host) = self.host.as_deref() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        let list = host.trades();
                        if key == "getfirsttrade" {
                            self.trade_cursor = 0;
                        }
                        if self.trade_cursor < list.len() {
                            let t = list[self.trade_cursor].clone();
                            self.trade_cursor += 1;
                            Ok(Value::Object(Rc::new(std::cell::RefCell::new(ObjectVal {
                                props: BTreeMap::new(),
                                kind: ObjectKind::Trade(t),
                                read_only: true,
                            }))))
                        } else {
                            Ok(Value::Scalar(0.0))
                        }
                    }
                    "getfirstopenpos" | "getnextopenpos" => {
                        let Some(host) = self.host.as_deref() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        let list = host.open_positions();
                        if key == "getfirstopenpos" {
                            self.open_cursor = 0;
                        }
                        if self.open_cursor < list.len() {
                            let p = list[self.open_cursor].clone();
                            self.open_cursor += 1;
                            Ok(Value::Object(Rc::new(std::cell::RefCell::new(ObjectVal {
                                props: BTreeMap::new(),
                                kind: ObjectKind::OpenPos(p),
                                read_only: true,
                            }))))
                        } else {
                            Ok(Value::Scalar(0.0))
                        }
                    }
                    "getfirstsignal" | "getnextsignal" => {
                        let Some(host) = self.host.as_deref() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        let list = host.signals();
                        if key == "getfirstsignal" {
                            self.signal_cursor = 0;
                        }
                        if self.signal_cursor < list.len() {
                            let s = list[self.signal_cursor].clone();
                            self.signal_cursor += 1;
                            Ok(Value::Object(Rc::new(std::cell::RefCell::new(ObjectVal {
                                props: BTreeMap::new(),
                                kind: ObjectKind::Signal(s),
                                read_only: true,
                            }))))
                        } else {
                            Ok(Value::Scalar(0.0))
                        }
                    }
                    "entertrade" | "exittrade" | "scaletrade" => {
                        let (min_args, max_args) = if key == "entertrade" { (3, 4) } else { (3, 3) };
                        if args.len() < min_args || args.len() > max_args {
                            return Err(err(line, col, format!("{method} butuh {min_args}..{max_args} argumen")));
                        }
                        let symbol = stringy(&args[0], "symbol")?;
                        let price = numeric(&args[1], "price")?;
                        let shares = numeric(&args[2], "shares")?;
                        if !price.is_finite() || price <= 0.0 {
                            return Err(err(line, col, format!("{method}: price harus > 0")));
                        }
                        if !shares.is_finite() || shares <= 0.0 {
                            return Err(err(line, col, format!("{method}: shares harus > 0")));
                        }
                        let round_lot = if args.len() == 4 {
                            truthy(&args[3])
                        } else {
                            false
                        };
                        let Some(host) = self.host.as_deref_mut() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        let filled = match key.as_str() {
                            "entertrade" => host.enter_trade(&symbol, price, shares, round_lot),
                            "exittrade" => host.exit_trade(&symbol, price, shares),
                            _ => host.scale_trade(&symbol, price, shares),
                        }
                        .map_err(|m| err(line, col, m))?;
                        Ok(Value::Scalar(filled))
                    }
                    "cancelpendingorders" => {
                        if args.len() != 1 {
                            return Err(err(line, col, "CancelPendingOrders butuh 1 argumen (symbol)"));
                        }
                        let symbol = stringy(&args[0], "symbol")?;
                        let Some(host) = self.host.as_deref_mut() else {
                            return Err(err(line, col, "objek Backtester tanpa host engine"));
                        };
                        let n = host.cancel_pending_orders(&symbol).map_err(|m| err(line, col, m))?;
                        Ok(Value::Scalar(n as f64))
                    }
                    _ => Err(err(line, col, format!("method Backtester tidak dikenal: {method}"))),
                }
            }
            _ => Err(err(line, col, format!("objek ini tidak memiliki method: {method}"))),
        }
    }

    /// Fungsi direktif (SetOption/SetTradeDelays/ApplyStop) yang butuh string literal
    /// atau mengumpulkan state alih-alih nilai return biasa. Diisi di Fase 3.
    fn eval_directive_call(
        &mut self,
        up: &str,
        _name: &str,
        args: &[Expr],
        line: usize,
        col: usize,
    ) -> Result<Option<Value>, StrategyError> {
        super::directives::handle_directive(self, up, args, line, col)
    }
}

fn strip_prefix_err(e: &StrategyError) -> String {
    let s = e.to_string();
    s
}
