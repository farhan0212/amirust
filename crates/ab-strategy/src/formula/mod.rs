//! DSL formula AFL-like (subset yang diperluas).
//!
//! Fitur bahasa:
//! - Seri harga: `C`/`Close`, `O`/`Open`, `H`/`High`, `L`/`Low`, `V`/`Volume`,
//!   `BarCount` (skalar), `BarIndex()`.
//! - Assignment variabel (skalar/seri), indexing `arr[i]`, assignment elemen
//!   `arr[i] = nilai`, compound assignment `+= -= *= /=`, `++`/`--`.
//! - Control flow: `if/else`, `for`, `while`, `break`, `continue` (kondisi skalar).
//! - Operator: `+ - * / % ^`, perbandingan `== != < <= > >=`, logika
//!   `&& || !` (atau `AND OR NOT`), ternary `?:`.
//! - Fungsi pengguna: `function Nama(a, b) { ... return expr; }`.
//! - Indikator & fungsi bawaan (lihat `builtins.rs`), termasuk `Optimize()`/`Param()`.
//! - Output: `Buy`, `Sell`, `Short`, `Cover`, `PositionSize`; variabel lain
//!   (termasuk `PositionScore` untuk skor kandidat) digambar sebagai overlay.
//!
//! Semua error menyertakan posisi `baris X, kolom Y`.

mod ast;
mod builtins;
mod directives;
mod eval;
mod lexer;
mod parser;

use crate::{SignalSet, StrategyError};
use ab_core::Bar;
use ast::{Expr, ExprKind, Program};
use eval::Flow;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Deklarasi parameter `Optimize()`/`Param()` di dalam formula.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FormulaParam {
    pub name: String,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

pub(crate) fn err(line: usize, col: usize, msg: impl Into<String>) -> StrategyError {
    let msg = msg.into();
    if line == 0 {
        StrategyError::Formula(msg)
    } else {
        StrategyError::Formula(format!("baris {line}, kolom {col}: {msg}"))
    }
}

/// Evaluasi konstanta numerik (angka, unary +/-, aritmetika dasar).
pub(crate) fn const_f64(e: &Expr, what: &str) -> Result<f64, StrategyError> {
    let v = match &e.kind {
        ExprKind::Num(v) => *v,
        ExprKind::Unary(op, inner) if op == "-" || op == "+" => {
            let x = const_f64(inner, what)?;
            if op == "-" {
                -x
            } else {
                x
            }
        }
        ExprKind::Binary(op, l, r) => {
            let a = const_f64(l, what)?;
            let b = const_f64(r, what)?;
            match op.as_str() {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "/" if b != 0.0 => a / b,
                "%" if b != 0.0 => a % b,
                "^" => a.powf(b),
                _ => {
                    return Err(err(
                        e.line,
                        e.col,
                        format!("{what} harus berupa konstanta numerik"),
                    ))
                }
            }
        }
        _ => {
            return Err(err(
                e.line,
                e.col,
                format!("{what} harus berupa konstanta numerik"),
            ))
        }
    };
    if !v.is_finite() {
        return Err(err(
            e.line,
            e.col,
            format!("{what} harus bernilai hingga"),
        ));
    }
    Ok(v)
}

fn parse_statements(code: &str) -> Result<Program, StrategyError> {
    let toks = lexer::lex(code)?;
    parser::parse_program(toks)
}

/// Daftar parameter `Optimize()`/`Param()` yang dideklarasikan formula
/// (termasuk yang berada di dalam `function`), tanpa mengevaluasi sinyal.
pub fn formula_params(code: &str) -> Result<Vec<FormulaParam>, StrategyError> {
    let prog = parse_statements(code)?;
    parser::collect_params(&prog)
}

fn eval_formula_impl(
    code: &str,
    bars: &[Bar],
    params: &BTreeMap<String, f64>,
) -> Result<SignalSet, StrategyError> {
    let prog = parse_statements(code)?;
    let declared = parser::collect_params(&prog)?;
    for (k, v) in params {
        if !v.is_finite() {
            return Err(err(0, 0, format!("parameter formula '{k}' tidak hingga")));
        }
        if !declared.iter().any(|d| &d.name == k) {
            let names: Vec<&str> = declared.iter().map(|d| d.name.as_str()).collect();
            return Err(err(
                0,
                0,
                format!(
                    "parameter formula tidak dikenal: '{k}' (Optimize: [{}])",
                    names.join(", ")
                ),
            ));
        }
    }
    let mut functions = HashMap::new();
    for f in &prog.functions {
        functions.insert(f.name.to_ascii_uppercase(), f.clone());
    }
    let mut vm = eval::Vm::new(bars, params, functions);
    for s in &prog.stmts {
        match vm.exec_stmt(s)? {
            Flow::Normal => {}
            Flow::Return(_) => {
                return Err(err(0, 0, "return hanya boleh dipakai di dalam function"))
            }
            Flow::Break => return Err(err(0, 0, "break di luar loop")),
            Flow::Continue => return Err(err(0, 0, "continue di luar loop")),
        }
    }
    let sig = vm.to_signal_set();
    Ok(sig)
}

/// Evaluasi formula dengan nilai parameter `Optimize()`/`Param()` tertentu.
/// Setiap kunci `params` harus dideklarasikan di formula.
pub fn eval_formula_with_params(
    code: &str,
    bars: &[Bar],
    params: &BTreeMap<String, f64>,
) -> Result<SignalSet, StrategyError> {
    eval_formula_impl(code, bars, params)
}

/// Evaluasi formula dengan nilai default `Optimize()`/`Param()`.
pub fn eval_formula(code: &str, bars: &[Bar]) -> Result<SignalSet, StrategyError> {
    eval_formula_impl(code, bars, &BTreeMap::new())
}

#[cfg(test)]
mod tests;
