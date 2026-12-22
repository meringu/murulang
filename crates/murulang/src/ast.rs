//! The parsed program.

use crate::diag::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    /// `name`, `module.name` or `name(args)`.
    Name {
        module: Option<String>,
        name: String,
        args: Vec<TypeExpr>,
        span: Span,
    },
    Tuple(Vec<TypeExpr>),
    List(Box<TypeExpr>),
    Fn(Box<Signature>),
}

/// `params` is None for a constant.
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub params: Option<Vec<TypeExpr>>,
    pub result: TypeExpr,
    /// `->!`: calling it does something.
    pub effect: bool,
}

#[derive(Debug, Clone)]
pub struct SigDecl {
    pub name: String,
    pub span: Span,
    pub sig: Signature,
    pub exported: bool,
}

/// `host name : type from "module"`
#[derive(Debug, Clone)]
pub struct HostDecl {
    pub name: String,
    pub span: Span,
    pub sig: Signature,
    pub module: String,
    pub field: String,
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
    /// `std/math`, or the file in quotes.
    pub file: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct CaseDecl {
    pub name: String,
    pub span: Span,
    pub fields: Vec<TypeExpr>,
    /// The names of the fields, if they have any. Only the case of a type with one can.
    pub names: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum TypeBody {
    Alias(TypeExpr),
    /// With only one, this may turn out to be another type's name.
    Cases(Vec<CaseDecl>),
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: String,
    pub span: Span,
    pub params: Vec<u8>,
    pub body: TypeBody,
}

#[derive(Debug, Clone, Default)]
pub struct Program {
    pub imports: Vec<Import>,
    pub types: Vec<TypeDecl>,
    pub hosts: Vec<HostDecl>,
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
    Text(Vec<u8>),
    /// `"text" ++ rest`
    Prefix(Vec<u8>, Box<Pattern>),
    Tuple(Vec<Pattern>),
    /// The last part is what `..` matches.
    List(Vec<Pattern>, Option<Box<Pattern>>),
    Case {
        module: Option<String>,
        name: String,
        args: Vec<Pattern>,
    },
    /// `Ball(x = 0, ..)`: some fields by name. `rest` says whether there may be others.
    Record {
        module: Option<String>,
        name: String,
        fields: Vec<(String, Span, Pattern)>,
        rest: bool,
    },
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
    Text(Vec<u8>),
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
    /// `Some(x)`: a value of a type with cases.
    Case {
        module: Option<String>,
        name: String,
        args: Vec<Expr>,
    },
    /// `Ball(x = 1, ..old)`: fields by name, and where the others come from.
    Record {
        module: Option<String>,
        name: String,
        fields: Vec<(String, Span, Expr)>,
        base: Option<Box<Expr>>,
    },
    /// `value.name`, and where the name is
    Field(Box<Expr>, String, Span),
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
    /// A line without a name has no pattern.
    Block(Vec<(Option<Pattern>, Expr)>, Box<Expr>),
    Tuple(Vec<Expr>),
    List(Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Lambda(Vec<Pattern>, Box<Expr>),
}
