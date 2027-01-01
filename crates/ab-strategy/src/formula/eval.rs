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
pub enum Value {
    Scalar(f64),
    Series(Rc<Vec<f64>>),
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
}

impl Default for Directives {
    fn default() -> Self {
        Self {
            options: BTreeMap::new(),
            trade_delays: None,
            stops: Vec::new(),
            stop_precedence: crate::DEFAULT_STOP_PRECEDENCE,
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
        }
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
                None => vec![0.0; self.n],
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
            None => unreachable!(),
        }
    }

    pub fn eval(&mut self, e: &Expr) -> Result<Value, StrategyError> {
        match &e.kind {
            ExprKind::Num(v) => Ok(Value::Scalar(*v)),
            ExprKind::Str(_) => Err(err(
                e.line,
                e.col,
                "string hanya boleh dipakai sebagai argumen nama Optimize()/Param()/SetOption()",
            )),
            ExprKind::Var(name) => {
                let key = name.to_ascii_uppercase();
                match key.as_str() {
                    "C" | "CLOSE" => return Ok(Value::Series(self.c.clone())),
                    "O" | "OPEN" => return Ok(Value::Series(self.o.clone())),
                    "H" | "HIGH" => return Ok(Value::Series(self.h.clone())),
                    "L" | "LOW" => return Ok(Value::Series(self.l.clone())),
                    "V" | "VOLUME" => return Ok(Value::Series(self.v.clone())),
                    "BARCOUNT" => return Ok(Value::Scalar(self.n as f64)),
                    "TRUE" => return Ok(Value::Scalar(1.0)),
                    "FALSE" => return Ok(Value::Scalar(0.0)),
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
                }
            }
            ExprKind::Call(name, args) => {
                let up = name.to_ascii_uppercase();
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
                    "C" | "CLOSE" => Value::Series(self.c.clone()),
                    "O" | "OPEN" => Value::Series(self.o.clone()),
                    "H" | "HIGH" => Value::Series(self.h.clone()),
                    "L" | "LOW" => Value::Series(self.l.clone()),
                    "V" | "VOLUME" => Value::Series(self.v.clone()),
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
                    Value::Series(_) => {
                        return Err(err(
                            *line,
                            *col,
                            "kondisi if harus skalar; gunakan IIf() atau operator ?: untuk kondisi array",
                        ))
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
                            Value::Series(_) => {
                                return Err(err(
                                    c.line,
                                    c.col,
                                    "kondisi for harus skalar; gunakan perulangan per indeks dengan C[i]",
                                ))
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
                        Value::Series(_) => {
                            return Err(err(
                                cond.line,
                                cond.col,
                                "kondisi while harus skalar",
                            ))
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
                None => vec![false; n],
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
            directives: crate::TradeDirectives::default(),
            series: BTreeMap::new(),
        };
        let to_opt_vec = |v: Option<Value>| -> Option<Vec<f64>> {
            v.map(|val| match val {
                Value::Scalar(x) => vec![x; n],
                Value::Series(a) => (0..n).map(|i| a.get(i).copied().unwrap_or(f64::NAN)).collect(),
            })
        };
        sig.buy_price = to_opt_vec(find("BUYPRICE"));
        sig.sell_price = to_opt_vec(find("SELLPRICE"));
        sig.short_price = to_opt_vec(find("SHORTPRICE"));
        sig.cover_price = to_opt_vec(find("COVERPRICE"));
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
            sig.directives = dirs;
        }
        if let Some(ps) = find("POSITIONSIZE") {
            let arr: Vec<f64> = match ps {
                Value::Scalar(x) => vec![x; n],
                Value::Series(a) => (0..n).map(|i| a.get(i).copied().unwrap_or(f64::NAN)).collect(),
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
            };
            sig.series.insert(k.clone(), vals);
        }
        sig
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
