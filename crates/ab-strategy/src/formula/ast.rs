//! AST dan token untuk DSL formula AFL-like.

#[derive(Clone, Debug, PartialEq)]
pub enum TokKind {
    Num(f64),
    Str(String),
    Ident(String),
    Op(String),
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Assign,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Tok {
    pub kind: TokKind,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Num(f64),
    Str(String),
    Var(String),
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    /// Akses properti objek: `obj.Field`.
    Member(Box<Expr>, String),
    /// Panggilan method objek: `obj.Method(args)`.
    MethodCall(Box<Expr>, String, Vec<Expr>),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Assign {
        name: String,
        expr: Expr,
        line: usize,
        col: usize,
    },
    IndexAssign {
        name: String,
        index: Expr,
        expr: Expr,
        line: usize,
        col: usize,
    },
    CompoundAssign {
        name: String,
        op: String,
        expr: Expr,
        line: usize,
        col: usize,
    },
    IncDec {
        name: String,
        delta: f64,
        line: usize,
        col: usize,
    },
    If {
        cond: Expr,
        then_block: Vec<Stmt>,
        else_block: Option<Vec<Stmt>>,
        line: usize,
        col: usize,
    },
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        update: Option<Box<Stmt>>,
        body: Vec<Stmt>,
        line: usize,
        col: usize,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
        line: usize,
        col: usize,
    },
    Break {
        line: usize,
        col: usize,
    },
    Continue {
        line: usize,
        col: usize,
    },
    Return {
        value: Option<Expr>,
        line: usize,
        col: usize,
    },
    Block(Vec<Stmt>),
    /// Assignment properti objek: `obj.Field = value` (target harus ExprKind::Member).
    PropAssign {
        target: Expr,
        expr: Expr,
        line: usize,
        col: usize,
    },
    ExprStmt(Expr),
}

#[derive(Clone, Debug)]
pub struct FunctionDef {
    pub name: String,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub stmts: Vec<Stmt>,
    pub functions: Vec<FunctionDef>,
}
