//! Tokens to a syntax tree. Layout is handled here: `margin` is the column of the enclosing block, and a line that
//! starts at or left of it ends the expression being read.

use crate::ast::*;
use crate::diag::{Diag, Span};
use crate::lexer::{Tok, Token, lex};

type Res<T> = Result<T, Diag>;

/// Deep nesting would overflow the compiler's own stack.
const MAX_DEPTH: usize = 100;
/// So would a very long `a + b + c + ...`, where each operator nests one level deeper.
const MAX_CHAIN: usize = 400;

/// Binary operators and how tightly they bind.
const OPERATORS: &[(&str, u8)] = &[
    ("|>", 1),
    ("or", 2),
    ("and", 3),
    ("==", 5),
    ("!=", 5),
    ("<", 5),
    ("<=", 5),
    (">", 5),
    (">=", 5),
    ("|", 6),
    ("^", 7),
    ("&", 8),
    ("<<", 9),
    (">>", 9),
    (">>>", 9),
    ("+", 10),
    ("-", 10),
    ("*", 11),
    ("/", 11),
    ("%", 11),
];
const NOT: u8 = 4;
const COMPARE: u8 = 5;

pub fn parse(src: &str) -> Result<Program, Vec<Diag>> {
    let (program, errors) = parse_partly(src);
    if errors.is_empty() { Ok(program) } else { Err(errors) }
}

/// The declarations that could be read, and the errors in the others.
pub fn parse_partly(src: &str) -> (Program, Vec<Diag>) {
    let tokens = match lex(src) {
        Ok(tokens) => tokens,
        Err(d) => return (Program::default(), vec![d]),
    };
    let mut p = Parser { tokens, at: 0, margin: 1, depth: 0, open: 0 };
    let mut program = Program::default();
    let mut errors = Vec::new();
    while p.raw().tok != Tok::End {
        let before = p.at;
        p.margin = 1;
        p.depth = 0;
        p.open = 0;
        if let Err(d) = p.declaration(&mut program) {
            errors.push(d);
            // Carry on from the next declaration, to report its errors too.
            if p.at == before {
                p.at += 1;
            }
            while !(p.raw().first && p.raw().col <= 1) {
                p.at += 1;
            }
        }
    }
    (program, errors)
}

/// The text of one signature, as stored in a compiled module.
pub fn parse_signature(src: &str) -> Option<Signature> {
    let tokens = lex(src).ok()?;
    let mut p = Parser { tokens, at: 0, margin: 0, depth: 0, open: 0 };
    let sig = p.signature().ok()?;
    (p.raw().tok == Tok::End).then_some(sig)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    margin: usize,
    depth: usize,
    /// How many parentheses are open around the expression being read.
    open: usize,
}

impl Parser {
    fn raw(&self) -> &Token {
        &self.tokens[self.at]
    }

    /// The next token, unless the current line of thought ended before it.
    fn peek(&self) -> &Tok {
        let t = self.raw();
        if t.first && t.col <= self.margin {
            let continues = t.col == self.margin
                && self.margin > 1
                && match &t.tok {
                    Tok::Sym("-") => false,
                    Tok::Sym(s) | Tok::Word(s) => OPERATORS.iter().any(|(o, _)| o == s),
                    _ => false,
                };
            if !continues {
                return &Tok::End;
            }
        }
        &t.tok
    }

    fn bump(&mut self) -> Span {
        let span = self.raw().span;
        if self.at + 1 < self.tokens.len() {
            self.at += 1;
        }
        span
    }

    fn previous(&self) -> Span {
        self.tokens[self.at.saturating_sub(1)].span
    }

    fn is(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Sym(t) | Tok::Word(t) if *t == s)
    }

    fn eat(&mut self, s: &str) -> bool {
        let found = self.is(s);
        if found {
            self.bump();
        }
        found
    }

    fn describe(&self) -> String {
        match self.peek() {
            Tok::End if self.raw().tok == Tok::End => "the end of the file".into(),
            Tok::End => "the end of the line".into(),
            Tok::Name(n) => format!("`{n}`"),
            Tok::Word(w) | Tok::Sym(w) => format!("`{w}`"),
            Tok::Int { .. } | Tok::Float(_) => "a number".into(),
            Tok::Text(_) => "quoted text".into(),
        }
    }

    /// Where to point when something is missing.
    fn here(&self) -> Span {
        if *self.peek() == Tok::End {
            let p = self.previous();
            Span::new(p.end.saturating_sub(1).max(p.start), p.end)
        } else {
            self.raw().span
        }
    }

    fn expected<T>(&self, what: &str) -> Res<T> {
        Err(Diag::error(self.here(), format!("expected {what}, found {}", self.describe())))
    }

    fn expect(&mut self, s: &str) -> Res<Span> {
        if self.is(s) { Ok(self.bump()) } else { self.expected(&format!("`{s}`")) }
    }

    fn name(&mut self, what: &str) -> Res<(String, Span)> {
        match self.peek().clone() {
            Tok::Name(n) => Ok((n, self.bump())),
            Tok::Word(w) => Err(Diag::error(self.here(), format!("expected {what}, but `{w}` is a reserved word"))),
            _ => self.expected(what),
        }
    }

    fn end_of_line(&self) -> Res<()> {
        if *self.peek() == Tok::End || self.open > 0 && (self.is(")") || self.is(",")) {
            return Ok(());
        }
        let d = Diag::error(self.here(), format!("didn't expect {} here", self.describe()));
        Err(match self.peek() {
            Tok::Sym("=") => d.help("use `==` to compare two values"),
            Tok::Name(_) | Tok::Int { .. } | Tok::Float(_) => {
                d.help("calls need parentheses, as in `f(x)`, and multiplication needs a `*`")
            }
            _ => d,
        })
    }

    fn declaration(&mut self, program: &mut Program) -> Res<()> {
        if self.raw().col != 1 {
            return Err(Diag::error(self.raw().span, "this line is indented, but doesn't belong to anything")
                .help("declarations start in the first column"));
        }
        // The first token sits at the margin, so it has to be read without the layout rule.
        let first = self.raw().clone();
        self.bump();
        match &first.tok {
            Tok::Word("import") => {
                let (name, _) = self.name("a name for the module")?;
                if *self.peek() != Tok::Name("from".into()) {
                    return self.expected("`from`");
                }
                self.bump();
                match self.peek().clone() {
                    Tok::Text(file) => {
                        let span = self.bump();
                        program.imports.push(Import { name, file, span });
                    }
                    _ => return self.expected("a file name in quotes"),
                }
                self.end_of_line()
            }
            Tok::Word("type") => {
                let (name, span) = self.name("a name for the type")?;
                self.expect("=")?;
                let ty = self.type_expr()?;
                program.types.push(TypeDecl { name, span, ty });
                self.end_of_line()
            }
            Tok::Word("export") => {
                let (name, span) = self.name("a function name")?;
                if !self.is(":") {
                    return Err(Diag::error(span, format!("the exported function `{name}` needs a type"))
                        .help(format!("write `export {name} : i32 -> i32` on its own line, then the equations")));
                }
                self.sig_decl(program, name, span, true)
            }
            Tok::Name(name) if self.is(":") => self.sig_decl(program, name.clone(), first.span, false),
            Tok::Name(name) => {
                let params = if self.is("(") { Some(self.params()?) } else { None };
                let guard = if self.eat("if") { Some(self.expr()?) } else { None };
                if !self.is("=") {
                    let d = Diag::error(self.here(), format!("expected `=`, found {}", self.describe()));
                    return Err(match self.peek() {
                        Tok::Name(_) if params.is_none() => {
                            d.help(format!("parameters go in parentheses: `{name}(x)`"))
                        }
                        _ => d,
                    });
                }
                self.bump();
                let body = self.block()?;
                let name = name.clone();
                program.equations.push(Equation { name, span: first.span, params, guard, body });
                self.end_of_line()
            }
            _ => Err(Diag::error(first.span, "expected a declaration, such as `main = 1 + 2`")),
        }
    }

    fn sig_decl(&mut self, program: &mut Program, name: String, span: Span, exported: bool) -> Res<()> {
        self.expect(":")?;
        let sig = self.signature()?;
        program.sigs.push(SigDecl { name, span, sig, exported });
        self.end_of_line()
    }

    fn signature(&mut self) -> Res<Signature> {
        let first = self.type_expr()?;
        if !self.eat("->") {
            return Ok(Signature { params: None, result: first });
        }
        let params = match first {
            TypeExpr::Tuple(parts) => parts,
            one => vec![one],
        };
        let result = self.type_expr()?;
        if self.is("->") {
            return Err(Diag::error(self.here(), "a signature has only one `->`")
                .help("write two arguments as `(i32, i32) -> i32`"));
        }
        Ok(Signature { params: Some(params), result })
    }

    fn type_expr(&mut self) -> Res<TypeExpr> {
        self.deeper()?;
        let ty = if self.eat("(") {
            let mut parts = vec![self.type_expr()?];
            while self.eat(",") {
                parts.push(self.type_expr()?);
            }
            self.expect(")")?;
            // `((f64, f64))` is kept as a tuple holding one tuple: one argument that is a pair.
            if parts.len() == 1 && !matches!(parts[0], TypeExpr::Tuple(_)) {
                parts.remove(0)
            } else {
                TypeExpr::Tuple(parts)
            }
        } else {
            let (name, span) = self.name("a type")?;
            TypeExpr::Name(name, span)
        };
        self.depth -= 1;
        Ok(ty)
    }

    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Diag::error(self.raw().span, "this is nested too deeply"));
        }
        Ok(())
    }

    fn params(&mut self) -> Res<Vec<Pattern>> {
        let open = self.expect("(")?;
        if self.is(")") {
            return Err(Diag::error(open.to(self.raw().span), "a function without parameters is a constant")
                .help("leave out the parentheses: `name = ...`"));
        }
        let mut params = vec![self.pattern()?];
        while self.eat(",") {
            params.push(self.pattern()?);
        }
        self.expect(")")?;
        Ok(params)
    }

    fn pattern(&mut self) -> Res<Pattern> {
        self.deeper()?;
        let first = self.pattern_atom()?;
        self.depth -= 1;
        if !self.is("|") {
            return Ok(first);
        }
        let start = first.span;
        let mut options = vec![first];
        while self.eat("|") {
            options.push(self.pattern_atom()?);
        }
        Ok(Pattern { kind: PatternKind::Or(options), span: start.to(self.previous()) })
    }

    fn pattern_atom(&mut self) -> Res<Pattern> {
        let start = self.here();
        let kind = match self.peek().clone() {
            Tok::Name(n) if n == "_" => PatternKind::Any,
            Tok::Name(n) => PatternKind::Name(n),
            Tok::Word("true") => PatternKind::Bool(true),
            Tok::Word("false") => PatternKind::Bool(false),
            Tok::Int { value, bits } => PatternKind::Number(Number::Int { value: value as i128, bits }),
            Tok::Float(v) => PatternKind::Number(Number::Float(v)),
            Tok::Sym("-") => {
                self.bump();
                match *self.peek() {
                    Tok::Int { value, bits } => PatternKind::Number(Number::Int { value: -(value as i128), bits }),
                    Tok::Float(v) => PatternKind::Number(Number::Float(-v)),
                    _ => return self.expected("a number"),
                }
            }
            Tok::Sym("(") => {
                self.bump();
                let mut parts = vec![self.pattern()?];
                while self.eat(",") {
                    parts.push(self.pattern()?);
                }
                let end = self.expect(")")?;
                if parts.len() == 1 {
                    return Ok(parts.remove(0));
                }
                return Ok(Pattern { kind: PatternKind::Tuple(parts), span: start.to(end) });
            }
            Tok::Word(w) => {
                return Err(Diag::error(start, format!("`{w}` is a reserved word")).help("pick another name"));
            }
            _ => return self.expected("a pattern"),
        };
        let end = self.bump();
        Ok(Pattern { kind, span: start.to(end) })
    }

    /// What follows `=`, `then`, `else` or `->`: an expression on this line, or an indented block below.
    fn block(&mut self) -> Res<Expr> {
        let t = self.raw();
        if !t.first {
            return self.expr();
        }
        if t.col <= self.margin {
            return self.expected("an expression");
        }
        let (col, start) = (t.col, t.span);
        let outer = std::mem::replace(&mut self.margin, col);
        let mut bindings = Vec::new();
        let result = loop {
            // Each line starts at the margin, which `peek` would take for the end. Read it as if just inside.
            self.margin = col - 1;
            if let Some(pattern) = self.binding_start() {
                self.margin = col;
                let pattern = pattern?;
                self.expect("=")?;
                let value = self.block()?;
                self.end_of_line()?;
                bindings.push((pattern, value));
                if self.raw().first && self.raw().col == col {
                    continue;
                }
                let d = Diag::error(self.previous(), "this block has no result");
                return Err(d.help("after the bindings, add a line with the value of the whole block"));
            }
            let value = self.expr_from_line_start(col)?;
            if self.raw().first && self.raw().col == col && !matches!(self.raw().tok, Tok::Word("then" | "else")) {
                return Err(Diag::error(value.span, "this value isn't used")
                    .help("only the last line of a block is its value; name this one with `name = ...`"));
            }
            break value;
        };
        self.margin = outer;
        if self.raw().first
            && self.raw().col > outer.max(1)
            && self.raw().col < col
            && self.raw().tok != Tok::End
            && !matches!(self.raw().tok, Tok::Word("then" | "else") | Tok::Sym(")" | ","))
        {
            return Err(Diag::error(self.raw().span, "this line's indentation doesn't match any block above"));
        }
        if bindings.is_empty() {
            return Ok(result);
        }
        let span = start.to(result.span);
        Ok(Expr { kind: ExprKind::Block(bindings, Box::new(result)), span })
    }

    /// Reads `pattern` if this line is `pattern = ...`.
    fn binding_start(&mut self) -> Option<Res<Pattern>> {
        let mut i = self.at;
        match &self.tokens[i].tok {
            Tok::Name(_) => i += 1,
            Tok::Sym("(") => {
                let mut open = 0;
                loop {
                    match self.tokens[i].tok {
                        Tok::Sym("(") => open += 1,
                        Tok::Sym(")") => open -= 1,
                        Tok::End => return None,
                        _ => {}
                    }
                    i += 1;
                    if open == 0 {
                        break;
                    }
                }
            }
            _ => return None,
        }
        let t = &self.tokens[i];
        (t.tok == Tok::Sym("=") && !t.first).then(|| self.pattern())
    }

    /// An expression whose first token sits at the block's margin.
    fn expr_from_line_start(&mut self, col: usize) -> Res<Expr> {
        self.tokens[self.at].first = false;
        self.margin = col;
        let at = self.at;
        let r = self.expr();
        self.tokens[at].first = true;
        r
    }

    fn expr(&mut self) -> Res<Expr> {
        self.binary(0)
    }

    fn binary(&mut self, min: u8) -> Res<Expr> {
        self.deeper()?;
        let mut left = self.unary()?;
        let mut chain = 0;
        while let Tok::Sym(s) | Tok::Word(s) = *self.peek() {
            let Some(&(op, level)) = OPERATORS.iter().find(|(o, _)| *o == s) else { break };
            if level < min.max(1) {
                break;
            }
            let op_span = self.bump();
            chain += 1;
            if chain > MAX_CHAIN {
                return Err(Diag::error(op_span, "this expression is too long").help("give parts of it names"));
            }
            if op == "|>" {
                let right = self.binary(level + 1)?;
                let span = left.span.to(right.span);
                let ExprKind::Call { module, name, name_span, mut args } = right.kind else {
                    return Err(Diag::error(right.span, "`|>` needs a call on its right")
                        .help("`x |> f(y)` means `f(x, y)`, and `x |> f()` means `f(x)`"));
                };
                args.insert(0, left);
                left = Expr { kind: ExprKind::Call { module, name, name_span, args }, span };
                continue;
            }
            let right = self.binary(level + 1)?;
            if level == COMPARE
                && let Tok::Sym(next) = *self.peek()
                && OPERATORS.iter().any(|(o, l)| *o == next && *l == COMPARE)
            {
                return Err(Diag::error(self.here(), "comparisons don't chain").help("write `a < b and b < c`"));
            }
            let span = left.span.to(right.span);
            left = Expr { kind: ExprKind::Binary { op, op_span, left: Box::new(left), right: Box::new(right) }, span };
        }
        self.depth -= 1;
        Ok(left)
    }

    fn unary(&mut self) -> Res<Expr> {
        let start = self.here();
        if self.eat("not") {
            let e = self.binary(NOT)?;
            let span = start.to(e.span);
            return Ok(Expr { kind: ExprKind::Not(Box::new(e)), span });
        }
        if self.eat("-") {
            self.deeper()?;
            let e = self.unary()?;
            self.depth -= 1;
            let span = start.to(e.span);
            let kind = match e.kind {
                ExprKind::Number(Number::Int { value, bits }) if value > 0 => {
                    ExprKind::Number(Number::Int { value: -value, bits })
                }
                ExprKind::Number(Number::Float(v)) if v.is_sign_positive() => ExprKind::Number(Number::Float(-v)),
                kind => ExprKind::Negate(Box::new(Expr { kind, span: e.span })),
            };
            return Ok(Expr { kind, span });
        }
        self.atom()
    }

    fn atom(&mut self) -> Res<Expr> {
        let start = self.here();
        let kind = match self.peek().clone() {
            Tok::Int { value, bits } => {
                self.bump();
                ExprKind::Number(Number::Int { value: value as i128, bits })
            }
            Tok::Float(v) => {
                self.bump();
                ExprKind::Number(Number::Float(v))
            }
            Tok::Word(w @ ("true" | "false")) => {
                self.bump();
                ExprKind::Bool(w == "true")
            }
            Tok::Word("if") => return self.if_expr(),
            Tok::Word("match") => return self.match_expr(),
            Tok::Name(first) => {
                self.bump();
                if first == "_" {
                    return Err(Diag::error(start, "`_` is only for patterns").help("give the value a name to use it"));
                }
                let (module, name) =
                    if self.eat(".") { (Some(first), self.name("the name of an export")?.0) } else { (None, first) };
                let name_span = start.to(self.previous());
                if self.is("(") && !self.raw().first {
                    let args = self.args()?;
                    ExprKind::Call { module, name, name_span, args }
                } else {
                    ExprKind::Name { module, name }
                }
            }
            Tok::Sym("(") => {
                let mut items = self.args()?;
                match items.len() {
                    0 => return Err(Diag::error(start.to(self.previous()), "there is nothing in these parentheses")),
                    1 => {
                        let mut e = items.remove(0);
                        e.span = start.to(self.previous());
                        return Ok(e);
                    }
                    _ => ExprKind::Tuple(items),
                }
            }
            _ => return self.expected("an expression"),
        };
        Ok(Expr { kind, span: start.to(self.previous()) })
    }

    /// `(a, b, ...)`. Layout doesn't matter inside, except that the first column still starts a new declaration.
    fn args(&mut self) -> Res<Vec<Expr>> {
        let open = self.expect("(")?;
        let outer = std::mem::replace(&mut self.margin, 1);
        self.open += 1;
        let mut items = Vec::new();
        if !self.is(")") {
            loop {
                items.push(self.expr()?);
                if !self.eat(",") {
                    break;
                }
            }
        }
        if !self.is(")") {
            if *self.peek() == Tok::End {
                return Err(Diag::error(open, "this parenthesis is never closed"));
            }
            self.open = 0;
            return self.end_of_line().map(|_| items);
        }
        self.bump();
        self.open -= 1;
        self.margin = outer;
        Ok(items)
    }

    /// `then` and `else` may start a line at any indentation inside the declaration.
    fn branch(&mut self, word: &'static str) -> Res<Expr> {
        let t = self.raw();
        if t.tok != Tok::Word(word) || t.col == 1 {
            let d = self.expected::<()>(&format!("`{word}`")).unwrap_err();
            return Err(if word == "else" {
                d.help("an `if` always has an `else`, because it must have a value")
            } else {
                d
            });
        }
        self.bump();
        self.block()
    }

    fn if_expr(&mut self) -> Res<Expr> {
        self.deeper()?;
        let start = self.bump();
        let condition = self.expr()?;
        let yes = self.branch("then")?;
        let no = self.branch("else")?;
        self.depth -= 1;
        let span = start.to(no.span);
        Ok(Expr { kind: ExprKind::If(Box::new(condition), Box::new(yes), Box::new(no)), span })
    }

    fn match_expr(&mut self) -> Res<Expr> {
        self.deeper()?;
        let start = self.bump();
        let value = self.expr()?;
        let t = self.raw();
        if !t.first || t.col <= self.margin {
            return Err(Diag::error(self.here(), "expected the cases of this `match`, indented below it")
                .help("each case is a line such as `0 -> 1`"));
        }
        let col = t.col;
        let outer = self.margin;
        let mut cases = Vec::new();
        while self.raw().first && self.raw().col == col {
            self.margin = col - 1;
            let pattern = self.pattern()?;
            self.margin = col;
            let guard = if self.eat("if") { Some(self.expr()?) } else { None };
            self.expect("->")?;
            let body = self.block()?;
            self.end_of_line()?;
            cases.push(Case { pattern, guard, body });
        }
        self.margin = outer;
        self.depth -= 1;
        let span = start.to(self.previous());
        Ok(Expr { kind: ExprKind::Match(Box::new(value), cases), span })
    }
}
