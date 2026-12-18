//! The parsed program.

use crate::diag::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    Name(String, Span),
    Tuple(Vec<TypeExpr>),
}

/// `params` is None for a constant.
#[derive(Debug, Clone)]
pub struct Signature {
    pub params: Option<Vec<TypeExpr>>,
    pub result: TypeExpr,
}

#[derive(Debug, Clone)]
pub struct SigDecl {
    pub name: String,
    pub span: Span,
    pub sig: Signature,
    pub exported: bool,
}

#[derive(Debug, Clone)]
pub struct Equation {
    pub name: String,
    pub span: Span,
    /// None for a constant.
    pub params: Option<Vec<Pattern>>,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Debug, Clone)]
pub struct Import {
    pub name: String,
    pub file: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: String,
    pub span: Span,
    pub ty: TypeExpr,
}

#[derive(Debug, Clone, Default)]
pub struct Program {
    pub imports: Vec<Import>,
    pub types: Vec<TypeDecl>,
    pub sigs: Vec<SigDecl>,
    pub equations: Vec<Equation>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Int { value: i128, bits: bool },
    Float(f64),
}

#[derive(Debug, Clone)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum PatternKind {
    Any,
    Name(String),
    Number(Number),
    Bool(bool),
    Tuple(Vec<Pattern>),
    Or(Vec<Pattern>),
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Case {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Number(Number),
    Bool(bool),
    /// A local name or a constant; `module` is set for `module.name`.
    Name {
        module: Option<String>,
        name: String,
    },
    Call {
        module: Option<String>,
        name: String,
        name_span: Span,
        args: Vec<Expr>,
    },
    Negate(Box<Expr>),
    Not(Box<Expr>),
    Binary {
        op: &'static str,
        op_span: Span,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Match(Box<Expr>, Vec<Case>),
    Block(Vec<(Pattern, Expr)>, Box<Expr>),
    Tuple(Vec<Expr>),
}
