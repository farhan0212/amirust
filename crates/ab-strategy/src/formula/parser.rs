//! Parser recursive-descent + pengumpul deklarasi `Optimize()`/`Param()`.

use super::ast::*;
use super::{const_f64, err, FormulaParam};
use crate::StrategyError;

pub struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

fn is_compound(op: &str) -> bool {
    matches!(op, "+=" | "-=" | "*=" | "/=")
}

pub fn parse_program(toks: Vec<Tok>) -> Result<Program, StrategyError> {
    let mut p = Parser { toks, pos: 0 };
    p.program()
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos]
    }
    fn peek_n(&self, k: usize) -> &Tok {
        let idx = (self.pos + k).min(self.toks.len() - 1);
        &self.toks[idx]
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.pos].clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }
    fn cur(&self) -> (usize, usize) {
        let t = self.peek();
        (t.line, t.col)
    }
    fn is_ident_kw(&self, kw: &str) -> bool {
        matches!(&self.peek().kind, TokKind::Ident(s) if s.eq_ignore_ascii_case(kw))
    }
    fn eat_ident_kw(&mut self, kw: &str) -> bool {
        if self.is_ident_kw(kw) {
            self.next();
            true
        } else {
            false
        }
    }
    fn is_op(&self, s: &str) -> bool {
        matches!(&self.peek().kind, TokKind::Op(o) if o == s)
    }
    fn eat_op(&mut self, s: &str) -> bool {
        if self.is_op(s) {
            self.next();
            true
        } else {
            false
        }
    }
    fn tok_desc(&self) -> String {
        match &self.peek().kind {
            TokKind::Num(v) => format!("angka {v}"),
            TokKind::Str(s) => format!("string \"{s}\""),
            TokKind::Ident(s) => format!("'{s}'"),
            TokKind::Op(o) => format!("'{o}'"),
            TokKind::LParen => "'('".into(),
            TokKind::RParen => "')'".into(),
            TokKind::LBrace => "'{'".into(),
            TokKind::RBrace => "'}'".into(),
            TokKind::LBracket => "'['".into(),
            TokKind::RBracket => "']'".into(),
            TokKind::Comma => "','".into(),
            TokKind::Semi => "';'".into(),
            TokKind::Assign => "'='".into(),
            TokKind::Eof => "akhir formula".into(),
        }
    }
    fn err_here(&self, msg: impl Into<String>) -> StrategyError {
        let (line, col) = self.cur();
        err(line, col, msg)
    }
    fn expect_sym(&mut self, kind: TokKind, what: &str) -> Result<(), StrategyError> {
        if self.peek().kind == kind {
            self.next();
            Ok(())
        } else {
            Err(self.err_here(format!("diharapkan {what}, ditemukan {}", self.tok_desc())))
        }
    }
    fn expect_kind(&mut self, pred: impl Fn(&TokKind) -> bool, what: &str) -> Result<Tok, StrategyError> {
        if pred(&self.peek().kind) {
            Ok(self.next())
        } else {
            Err(self.err_here(format!("diharapkan {what}, ditemukan {}", self.tok_desc())))
        }
    }

    fn program(&mut self) -> Result<Program, StrategyError> {
        let mut prog = Program::default();
        loop {
            while matches!(self.peek().kind, TokKind::Semi) {
                self.next();
            }
            if matches!(self.peek().kind, TokKind::Eof) {
                break;
            }
            if self.is_ident_kw("function") {
                let f = self.parse_function()?;
                if prog.functions.iter().any(|g| g.name.eq_ignore_ascii_case(&f.name)) {
                    return Err(err(
                        f.line,
                        f.col,
                        format!("fungsi duplikat: {}", f.name),
                    ));
                }
                if is_reserved_function(&f.name) {
                    return Err(err(
                        f.line,
                        f.col,
                        format!("nama fungsi '{}' bentrok dengan fungsi bawaan", f.name),
                    ));
                }
                prog.functions.push(f);
            } else {
                prog.stmts.push(self.parse_stmt()?);
            }
        }
        if prog.stmts.is_empty() && prog.functions.is_empty() {
            let (l, c) = self.cur();
            return Err(err(l, c, "formula kosong"));
        }
        Ok(prog)
    }

    fn parse_function(&mut self) -> Result<FunctionDef, StrategyError> {
        let (line, col) = self.cur();
        self.next(); // function
        let name = match self.next() {
            Tok {
                kind: TokKind::Ident(s),
                ..
            } => s,
            other => {
                return Err(err(
                    other.line,
                    other.col,
                    "diharapkan nama fungsi setelah 'function'",
                ))
            }
        };
        self.expect_sym(TokKind::LParen, "'(' setelah nama fungsi")?;
        let mut params: Vec<String> = Vec::new();
        if matches!(self.peek().kind, TokKind::RParen) {
            self.next();
        } else {
            loop {
                let p = self.expect_kind(
                    |k| matches!(k, TokKind::Ident(_)),
                    "nama parameter",
                )?;
                if let TokKind::Ident(pn) = p.kind {
                    if params.iter().any(|q| q.eq_ignore_ascii_case(&pn)) {
                        return Err(err(p.line, p.col, format!("parameter duplikat: {pn}")));
                    }
                    params.push(pn);
                }
                match self.peek().kind {
                    TokKind::Comma => {
                        self.next();
                    }
                    TokKind::RParen => {
                        self.next();
                        break;
                    }
                    _ => {
                        return Err(self.err_here(format!(
                            "diharapkan ',' atau ')' pada parameter fungsi, ditemukan {}",
                            self.tok_desc()
                        )))
                    }
                }
            }
        }
        let body = self.parse_block()?;
        Ok(FunctionDef {
            name,
            params,
            body,
            line,
            col,
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, StrategyError> {
        let (line, col) = self.cur();
        if !matches!(self.peek().kind, TokKind::LBrace) {
            return Err(self.err_here(format!(
                "diharapkan '{{', ditemukan {}",
                self.tok_desc()
            )));
        }
        self.next();
        let mut stmts = Vec::new();
        loop {
            while matches!(self.peek().kind, TokKind::Semi) {
                self.next();
            }
            if matches!(self.peek().kind, TokKind::RBrace) {
                self.next();
                break;
            }
            if matches!(self.peek().kind, TokKind::Eof) {
                return Err(err(line, col, "blok '{' tidak ditutup"));
            }
            if self.is_ident_kw("function") {
                return Err(self.err_here("function hanya boleh dideklarasikan di level teratas"));
            }
            stmts.push(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    /// Statement tunggal atau blok `{ ... }` sebagai body if/for/while.
    fn parse_body(&mut self) -> Result<Vec<Stmt>, StrategyError> {
        if matches!(self.peek().kind, TokKind::LBrace) {
            self.parse_block()
        } else {
            Ok(vec![self.parse_stmt()?])
        }
    }

    fn finish_stmt(&mut self) -> Result<(), StrategyError> {
        if matches!(self.peek().kind, TokKind::Semi) {
            self.next();
            Ok(())
        } else if matches!(self.peek().kind, TokKind::RBrace | TokKind::Eof) {
            Ok(())
        } else {
            Err(self.err_here(format!(
                "diharapkan ';' setelah statement, ditemukan {}",
                self.tok_desc()
            )))
        }
    }

    fn parse_stmt(&mut self) -> Result<Stmt, StrategyError> {
        if matches!(self.peek().kind, TokKind::LBrace) {
            let b = self.parse_block()?;
            if matches!(self.peek().kind, TokKind::Semi) {
                self.next();
            }
            return Ok(Stmt::Block(b));
        }
        if self.is_ident_kw("if") {
            return self.parse_if();
        }
        if self.is_ident_kw("for") {
            return self.parse_for();
        }
        if self.is_ident_kw("while") {
            return self.parse_while();
        }
        if self.is_ident_kw("break") {
            let (line, col) = self.cur();
            self.next();
            self.finish_stmt()?;
            return Ok(Stmt::Break { line, col });
        }
        if self.is_ident_kw("continue") {
            let (line, col) = self.cur();
            self.next();
            self.finish_stmt()?;
            return Ok(Stmt::Continue { line, col });
        }
        if self.is_ident_kw("return") {
            let (line, col) = self.cur();
            self.next();
            let value = if matches!(self.peek().kind, TokKind::Semi | TokKind::RBrace | TokKind::Eof) {
                None
            } else {
                Some(self.parse_expr()?)
            };
            self.finish_stmt()?;
            return Ok(Stmt::Return { value, line, col });
        }
        if self.is_ident_kw("function") {
            return Err(self.err_here("function hanya boleh dideklarasikan di level teratas"));
        }
        let s = self.parse_simple_stmt_core()?;
        self.finish_stmt()?;
        Ok(s)
    }

    fn parse_if(&mut self) -> Result<Stmt, StrategyError> {
        let (line, col) = self.cur();
        self.next(); // if
        self.expect_sym(TokKind::LParen, "'(' setelah if")?;
        let cond = self.parse_expr()?;
        self.expect_sym(TokKind::RParen, "')' setelah kondisi if")?;
        let then_block = self.parse_body()?;
        let else_block = if self.eat_ident_kw("else") {
            Some(self.parse_body()?)
        } else {
            None
        };
        Ok(Stmt::If {
            cond,
            then_block,
            else_block,
            line,
            col,
        })
    }

    fn parse_for(&mut self) -> Result<Stmt, StrategyError> {
        let (line, col) = self.cur();
        self.next(); // for
        self.expect_sym(TokKind::LParen, "'(' setelah for")?;
        let init = if matches!(self.peek().kind, TokKind::Semi) {
            None
        } else {
            Some(Box::new(self.parse_simple_stmt_core()?))
        };
        self.expect_sym(TokKind::Semi, "';' setelah inisialisasi for")?;
        let cond = if matches!(self.peek().kind, TokKind::Semi) {
            None
        } else {
            Some(self.parse_expr()?)
        };
        self.expect_sym(TokKind::Semi, "';' setelah kondisi for")?;
        let update = if matches!(self.peek().kind, TokKind::RParen) {
            None
        } else {
            Some(Box::new(self.parse_simple_stmt_core()?))
        };
        self.expect_sym(TokKind::RParen, "')' setelah for")?;
        let body = self.parse_body()?;
        Ok(Stmt::For {
            init,
            cond,
            update,
            body,
            line,
            col,
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, StrategyError> {
        let (line, col) = self.cur();
        self.next(); // while
        self.expect_sym(TokKind::LParen, "'(' setelah while")?;
        let cond = self.parse_expr()?;
        self.expect_sym(TokKind::RParen, "')' setelah kondisi while")?;
        let body = self.parse_body()?;
        Ok(Stmt::While {
            cond,
            body,
            line,
            col,
        })
    }

    /// Assignment, compound assignment, ++/--, index assignment, atau expression statement.
    /// Tidak mengonsumsi ';'.
    fn parse_simple_stmt_core(&mut self) -> Result<Stmt, StrategyError> {
        if let TokKind::Op(op) = &self.peek().kind {
            if (op == "++" || op == "--") && matches!(self.peek_n(1).kind, TokKind::Ident(_)) {
                let (line, col) = self.cur();
                let opch = op.clone();
                self.next();
                let name = match self.next() {
                    Tok { kind: TokKind::Ident(s), .. } => s,
                    _ => unreachable!(),
                };
                return Ok(Stmt::IncDec {
                    name,
                    delta: if opch == "++" { 1.0 } else { -1.0 },
                    line,
                    col,
                });
            }
        }
        if let TokKind::Ident(name) = self.peek().kind.clone() {
            let (line, col) = self.cur();
            match self.peek_n(1).kind.clone() {
                TokKind::Assign => {
                    self.next();
                    self.next();
                    let expr = self.parse_expr()?;
                    return Ok(Stmt::Assign {
                        name,
                        expr,
                        line,
                        col,
                    });
                }
                TokKind::Op(op) if op == "++" || op == "--" => {
                    self.next();
                    self.next();
                    return Ok(Stmt::IncDec {
                        name,
                        delta: if op == "++" { 1.0 } else { -1.0 },
                        line,
                        col,
                    });
                }
                TokKind::Op(op) if is_compound(&op) => {
                    self.next();
                    self.next();
                    let expr = self.parse_expr()?;
                    return Ok(Stmt::CompoundAssign {
                        name,
                        op: op.trim_end_matches('=').to_string(),
                        expr,
                        line,
                        col,
                    });
                }
                TokKind::LBracket => {
                    let save = self.pos;
                    self.next(); // name
                    self.next(); // [
                    let attempt = (|| -> Result<Option<Stmt>, StrategyError> {
                        let index = self.parse_expr()?;
                        if !matches!(self.peek().kind, TokKind::RBracket) {
                            return Ok(None);
                        }
                        self.next();
                        let make_lhs = || Expr {
                            kind: ExprKind::Index(
                                Box::new(Expr {
                                    kind: ExprKind::Var(name.clone()),
                                    line,
                                    col,
                                }),
                                Box::new(index.clone()),
                            ),
                            line,
                            col,
                        };
                        if matches!(self.peek().kind, TokKind::Assign) {
                            self.next();
                            let expr = self.parse_expr()?;
                            return Ok(Some(Stmt::IndexAssign {
                                name: name.clone(),
                                index,
                                expr,
                                line,
                                col,
                            }));
                        }
                        if let TokKind::Op(op) = self.peek().kind.clone() {
                            if is_compound(&op) {
                                self.next();
                                let rhs = self.parse_expr()?;
                                let expr = Expr {
                                    kind: ExprKind::Binary(
                                        op.trim_end_matches('=').to_string(),
                                        Box::new(make_lhs()),
                                        Box::new(rhs),
                                    ),
                                    line,
                                    col,
                                };
                                return Ok(Some(Stmt::IndexAssign {
                                    name: name.clone(),
                                    index,
                                    expr,
                                    line,
                                    col,
                                }));
                            }
                            if op == "++" || op == "--" {
                                self.next();
                                let expr = Expr {
                                    kind: ExprKind::Binary(
                                        if op == "++" { "+".into() } else { "-".into() },
                                        Box::new(make_lhs()),
                                        Box::new(Expr {
                                            kind: ExprKind::Num(1.0),
                                            line,
                                            col,
                                        }),
                                    ),
                                    line,
                                    col,
                                };
                                return Ok(Some(Stmt::IndexAssign {
                                    name: name.clone(),
                                    index,
                                    expr,
                                    line,
                                    col,
                                }));
                            }
                        }
                        Ok(None)
                    })();
                    match attempt {
                        Ok(Some(st)) => return Ok(st),
                        _ => {
                            self.pos = save;
                        }
                    }
                }
                _ => {}
            }
        }
        let e = self.parse_expr()?;
        if matches!(self.peek().kind, TokKind::Assign) && matches!(e.kind, ExprKind::Member(_, _)) {
            self.next();
            let (line, col) = (e.line, e.col);
            let rhs = self.parse_expr()?;
            return Ok(Stmt::PropAssign {
                target: e,
                expr: rhs,
                line,
                col,
            });
        }
        Ok(Stmt::ExprStmt(e))
    }

    fn parse_expr(&mut self) -> Result<Expr, StrategyError> {
        self.parse_ternary()
    }

    fn parse_ternary(&mut self) -> Result<Expr, StrategyError> {
        let cond = self.parse_or()?;
        if self.eat_op("?") {
            let (line, col) = (cond.line, cond.col);
            let then_e = self.parse_expr()?;
            if !self.eat_op(":") {
                return Err(self.err_here(format!(
                    "diharapkan ':' pada operator ?:, ditemukan {}",
                    self.tok_desc()
                )));
            }
            let else_e = self.parse_ternary()?;
            return Ok(Expr {
                kind: ExprKind::Ternary(Box::new(cond), Box::new(then_e), Box::new(else_e)),
                line,
                col,
            });
        }
        Ok(cond)
    }

    fn parse_or(&mut self) -> Result<Expr, StrategyError> {
        let mut lhs = self.parse_and()?;
        loop {
            let hit = self.is_op("||") || self.is_ident_kw("or");
            if !hit {
                break;
            }
            let (line, col) = self.cur();
            self.next();
            let rhs = self.parse_and()?;
            lhs = Expr {
                kind: ExprKind::Binary("||".into(), Box::new(lhs), Box::new(rhs)),
                line,
                col,
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, StrategyError> {
        let mut lhs = self.parse_comparison()?;
        loop {
            let hit = self.is_op("&&") || self.is_ident_kw("and");
            if !hit {
                break;
            }
            let (line, col) = self.cur();
            self.next();
            let rhs = self.parse_comparison()?;
            lhs = Expr {
                kind: ExprKind::Binary("&&".into(), Box::new(lhs), Box::new(rhs)),
                line,
                col,
            };
        }
        Ok(lhs)
    }

    fn parse_comparison(&mut self) -> Result<Expr, StrategyError> {
        let mut lhs = self.parse_add()?;
        loop {
            let op = match &self.peek().kind {
                TokKind::Op(o) if matches!(o.as_str(), "<" | ">" | "<=" | ">=" | "==" | "!=") => {
                    o.clone()
                }
                _ => break,
            };
            let (line, col) = self.cur();
            self.next();
            let rhs = self.parse_add()?;
            lhs = Expr {
                kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                line,
                col,
            };
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<Expr, StrategyError> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match &self.peek().kind {
                TokKind::Op(o) if o == "+" || o == "-" => o.clone(),
                _ => break,
            };
            let (line, col) = self.cur();
            self.next();
            let rhs = self.parse_mul()?;
            lhs = Expr {
                kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                line,
                col,
            };
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr, StrategyError> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match &self.peek().kind {
                TokKind::Op(o) if o == "*" || o == "/" || o == "%" => o.clone(),
                _ => break,
            };
            let (line, col) = self.cur();
            self.next();
            let rhs = self.parse_unary()?;
            lhs = Expr {
                kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                line,
                col,
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, StrategyError> {
        if let TokKind::Op(o) = &self.peek().kind {
            if matches!(o.as_str(), "-" | "+" | "!") {
                let (line, col) = self.cur();
                let op = o.clone();
                self.next();
                let inner = self.parse_unary()?;
                return Ok(Expr {
                    kind: ExprKind::Unary(op, Box::new(inner)),
                    line,
                    col,
                });
            }
        }
        if self.is_ident_kw("not") {
            let (line, col) = self.cur();
            self.next();
            let inner = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Unary("!".into(), Box::new(inner)),
                line,
                col,
            });
        }
        self.parse_power()
    }

    fn parse_power(&mut self) -> Result<Expr, StrategyError> {
        let lhs = self.parse_postfix()?;
        if self.is_op("^") {
            let (line, col) = self.cur();
            self.next();
            let rhs = self.parse_unary()?;
            return Ok(Expr {
                kind: ExprKind::Binary("^".into(), Box::new(lhs), Box::new(rhs)),
                line,
                col,
            });
        }
        Ok(lhs)
    }

    fn parse_postfix(&mut self) -> Result<Expr, StrategyError> {
        let mut e = self.parse_primary()?;
        loop {
            if matches!(self.peek().kind, TokKind::LBracket) {
                let (line, col) = self.cur();
                self.next(); // [
                let idx = self.parse_expr()?;
                if !matches!(self.peek().kind, TokKind::RBracket) {
                    return Err(self.err_here(format!(
                        "diharapkan ']' setelah indeks, ditemukan {}",
                        self.tok_desc()
                    )));
                }
                self.next();
                e = Expr {
                    kind: ExprKind::Index(Box::new(e), Box::new(idx)),
                    line,
                    col,
                };
                continue;
            }
            if self.is_op(".") {
                let (line, col) = self.cur();
                self.next(); // .
                let member = match self.next() {
                    Tok { kind: TokKind::Ident(s), .. } => s,
                    Tok { kind: TokKind::Num(v), .. } => format!("{}", v as i64),
                    other => {
                        return Err(err(other.line, other.col, "diharapkan nama properti/method setelah '.'"))
                    }
                };
                if matches!(self.peek().kind, TokKind::LParen) {
                    self.next(); // (
                    let mut args = Vec::new();
                    if matches!(self.peek().kind, TokKind::RParen) {
                        self.next();
                    } else {
                        loop {
                            args.push(self.parse_expr()?);
                            match self.peek().kind {
                                TokKind::Comma => { self.next(); }
                                TokKind::RParen => { self.next(); break; }
                                _ => {
                                    return Err(self.err_here(format!(
                                        "diharapkan ',' atau ')' dalam argumen method, ditemukan {}",
                                        self.tok_desc()
                                    )))
                                }
                            }
                        }
                    }
                    e = Expr {
                        kind: ExprKind::MethodCall(Box::new(e), member, args),
                        line,
                        col,
                    };
                } else {
                    e = Expr {
                        kind: ExprKind::Member(Box::new(e), member),
                        line,
                        col,
                    };
                }
                continue;
            }
            break;
        }
        Ok(e)
    }

    fn parse_primary(&mut self) -> Result<Expr, StrategyError> {
        let tok = self.next();
        let (line, col) = (tok.line, tok.col);
        match tok.kind {
            TokKind::Num(v) => Ok(Expr {
                kind: ExprKind::Num(v),
                line,
                col,
            }),
            TokKind::Str(s) => Ok(Expr {
                kind: ExprKind::Str(s),
                line,
                col,
            }),
            TokKind::Ident(name) => {
                if self.is_op_token_call() {
                    self.next(); // (
                    let mut args = Vec::new();
                    if matches!(self.peek().kind, TokKind::RParen) {
                        self.next();
                        return Ok(Expr {
                            kind: ExprKind::Call(name, args),
                            line,
                            col,
                        });
                    }
                    loop {
                        args.push(self.parse_expr()?);
                        match self.peek().kind {
                            TokKind::Comma => {
                                self.next();
                            }
                            TokKind::RParen => {
                                self.next();
                                break;
                            }
                            _ => {
                                return Err(self.err_here(format!(
                                    "diharapkan ',' atau ')' dalam argumen fungsi, ditemukan {}",
                                    self.tok_desc()
                                )))
                            }
                        }
                    }
                    Ok(Expr {
                        kind: ExprKind::Call(name, args),
                        line,
                        col,
                    })
                } else {
                    Ok(Expr {
                        kind: ExprKind::Var(name),
                        line,
                        col,
                    })
                }
            }
            TokKind::LParen => {
                let e = self.parse_expr()?;
                if !matches!(self.peek().kind, TokKind::RParen) {
                    return Err(self.err_here(format!(
                        "diharapkan ')', ditemukan {}",
                        self.tok_desc()
                    )));
                }
                self.next();
                Ok(e)
            }
            other => Err(err(
                line,
                col,
                format!("token tidak terduga: {}", describe_kind(&other)),
            )),
        }
    }

    /// `[` di lexer adalah token sendiri (bukan Op), jadi cek khusus.
    fn is_op_token_call(&self) -> bool {
        matches!(self.peek().kind, TokKind::LParen)
    }
}

fn describe_kind(k: &TokKind) -> String {
    match k {
        TokKind::Num(v) => format!("angka {v}"),
        TokKind::Str(s) => format!("string \"{s}\""),
        TokKind::Ident(s) => format!("'{s}'"),
        TokKind::Op(o) => format!("'{o}'"),
        TokKind::LParen => "'('".into(),
        TokKind::RParen => "')'".into(),
        TokKind::LBrace => "'{'".into(),
        TokKind::RBrace => "'}'".into(),
        TokKind::LBracket => "'['".into(),
        TokKind::RBracket => "']'".into(),
        TokKind::Comma => "','".into(),
        TokKind::Semi => "';'".into(),
        TokKind::Assign => "'='".into(),
        TokKind::Eof => "akhir formula".into(),
    }
}

pub fn valid_param_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(super) fn parse_optimize_args(
    func: &str,
    args: &[Expr],
    line: usize,
    col: usize,
) -> Result<FormulaParam, StrategyError> {
    if args.len() != 5 {
        return Err(err(
            line,
            col,
            format!("{func} butuh 5 argumen: (nama, default, min, max, step)"),
        ));
    }
    let name = match &args[0].kind {
        ExprKind::Str(s) => s.trim().to_string(),
        _ => {
            return Err(err(
                args[0].line,
                args[0].col,
                format!("{func}: argumen pertama harus string nama parameter"),
            ))
        }
    };
    if name.is_empty() {
        return Err(err(args[0].line, args[0].col, format!("{func}: nama parameter tidak boleh kosong")));
    }
    if !valid_param_name(&name) {
        return Err(err(
            args[0].line,
            args[0].col,
            format!("{func}: nama parameter '{name}' hanya boleh huruf, angka, dan underscore"),
        ));
    }
    let default = const_f64(&args[1], &format!("{func} \"{name}\": default"))?;
    let min = const_f64(&args[2], &format!("{func} \"{name}\": min"))?;
    let max = const_f64(&args[3], &format!("{func} \"{name}\": max"))?;
    let step = const_f64(&args[4], &format!("{func} \"{name}\": step"))?;
    if step <= 0.0 {
        return Err(err(args[4].line, args[4].col, format!("{func} \"{name}\": step harus > 0")));
    }
    if max < min {
        return Err(err(args[3].line, args[3].col, format!("{func} \"{name}\": max harus >= min")));
    }
    Ok(FormulaParam {
        name,
        default,
        min,
        max,
        step,
    })
}

fn collect_params_expr(e: &Expr, out: &mut Vec<FormulaParam>) -> Result<(), StrategyError> {
    match &e.kind {
        ExprKind::Call(name, args) => {
            let up = name.to_ascii_uppercase();
            if up == "OPTIMIZE" || up == "PARAM" {
                out.push(parse_optimize_args(&up, args, e.line, e.col)?);
            } else {
                for a in args {
                    collect_params_expr(a, out)?;
                }
            }
        }
        ExprKind::Unary(_, inner) => collect_params_expr(inner, out)?,
        ExprKind::Binary(_, l, r) => {
            collect_params_expr(l, out)?;
            collect_params_expr(r, out)?;
        }
        ExprKind::Ternary(c, t, f) => {
            collect_params_expr(c, out)?;
            collect_params_expr(t, out)?;
            collect_params_expr(f, out)?;
        }
        ExprKind::Index(a, b) => {
            collect_params_expr(a, out)?;
            collect_params_expr(b, out)?;
        }
        _ => {}
    }
    Ok(())
}

fn collect_params_stmt(s: &Stmt, out: &mut Vec<FormulaParam>) -> Result<(), StrategyError> {
    match s {
        Stmt::Assign { expr, .. } => collect_params_expr(expr, out)?,
        Stmt::IndexAssign { index, expr, .. } => {
            collect_params_expr(index, out)?;
            collect_params_expr(expr, out)?;
        }
        Stmt::CompoundAssign { expr, .. } => collect_params_expr(expr, out)?,
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            collect_params_expr(cond, out)?;
            for x in then_block {
                collect_params_stmt(x, out)?;
            }
            if let Some(b) = else_block {
                for x in b {
                    collect_params_stmt(x, out)?;
                }
            }
        }
        Stmt::For {
            init,
            cond,
            update,
            body,
            ..
        } => {
            if let Some(i) = init {
                collect_params_stmt(i, out)?;
            }
            if let Some(c) = cond {
                collect_params_expr(c, out)?;
            }
            if let Some(u) = update {
                collect_params_stmt(u, out)?;
            }
            for x in body {
                collect_params_stmt(x, out)?;
            }
        }
        Stmt::While { cond, body, .. } => {
            collect_params_expr(cond, out)?;
            for x in body {
                collect_params_stmt(x, out)?;
            }
        }
        Stmt::Return { value: Some(v), .. } => collect_params_expr(v, out)?,
        Stmt::Block(b) => {
            for x in b {
                collect_params_stmt(x, out)?;
            }
        }
        Stmt::ExprStmt(e) => collect_params_expr(e, out)?,
        _ => {}
    }
    Ok(())
}

pub fn collect_params(prog: &Program) -> Result<Vec<FormulaParam>, StrategyError> {
    let mut out: Vec<FormulaParam> = Vec::new();
    for s in &prog.stmts {
        collect_params_stmt(s, &mut out)?;
    }
    for f in &prog.functions {
        for s in &f.body {
            collect_params_stmt(s, &mut out)?;
        }
    }
    for (i, p) in out.iter().enumerate() {
        if let Some(q) = out[..i].iter().find(|q| q.name == p.name) {
            return Err(err(
                0,
                0,
                format!(
                    "parameter Optimize duplikat: \"{}\" (default {} vs {})",
                    p.name, q.default, p.default
                ),
            ));
        }
    }
    Ok(out)
}

/// Nama fungsi bawaan (tidak boleh ditimpa user function).
pub fn is_reserved_function(name: &str) -> bool {
    matches!(
        name.to_ascii_uppercase().as_str(),
        "MA" | "SMA"
            | "EMA"
            | "WMA"
            | "DEMA"
            | "TEMA"
            | "WILDERS"
            | "SMMA"
            | "RSI"
            | "ATR"
            | "HHV"
            | "LLV"
            | "REF"
            | "CROSS"
            | "CROSSUP"
            | "CROSSDOWN"
            | "IIF"
            | "ABS"
            | "MAX"
            | "MIN"
            | "STDDEV"
            | "MACD"
            | "MACDSIGNAL"
            | "MACDHIST"
            | "SUM"
            | "CUM"
            | "ROC"
            | "MOM"
            | "CCI"
            | "STOCHK"
            | "STOCHD"
            | "ADX"
            | "PLUSDI"
            | "MINUSDI"
            | "MFI"
            | "OBV"
            | "TRIX"
            | "WILLIAMSPERCENTR"
            | "WILLR"
            | "BBANDTOP"
            | "BBANDBOT"
            | "BBANDMID"
            | "DONCHIANTOP"
            | "DONCHIANBOT"
            | "VALUEWHEN"
            | "BARSSINCE"
            | "HIGHESTSINCE"
            | "LOWESTSINCE"
            | "EXREM"
            | "FLIP"
            | "LOG"
            | "LOG10"
            | "EXP"
            | "SQRT"
            | "POW"
            | "FLOOR"
            | "CEIL"
            | "ROUND"
            | "SIGN"
            | "SIN"
            | "COS"
            | "TAN"
            | "BETWEEN"
            | "ISNAN"
            | "YEAR"
            | "MONTH"
            | "DAY"
            | "DAYOFWEEK"
            | "DATENUM"
            | "TIMENUM"
            | "LASTVALUE"
            | "BARINDEX"
            | "BARCOUNT"
            | "OPTIMIZE"
            | "PARAM"
    )
}
