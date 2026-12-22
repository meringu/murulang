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
    ("++", 10),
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
            // No declaration starts with a closing bracket, so it can be in the first column.
            let closes = self.open > 0 && self.margin == 1 && matches!(t.tok, Tok::Sym(")" | "]"));
            if !continues && !closes {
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
            Tok::Text(_) | Tok::Char(_) => "quoted text".into(),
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
        if *self.peek() == Tok::End || self.open > 0 && (self.is(")") || self.is("]") || self.is(",")) {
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
                program.imports.push(self.import()?);
                self.end_of_line()
            }
            Tok::Word("type") => {
                program.types.push(self.type_decl()?);
                self.end_of_line()
            }
            Tok::Word("host") => {
                let (name, span) = self.name("a name for the host's function")?;
                self.expect(":")?;
                let sig = self.signature()?;
                if *self.peek() != Tok::Name("from".into()) {
                    let d = Diag::error(self.here(), format!("expected `from`, found {}", self.describe()));
                    return Err(d.help(format!("say where it comes from: `host {name} : ... from \"module\"`")));
                }
                self.bump();
                let (module, _) = self.quoted("the host's module in quotes")?;
                let field = name.trim_end_matches('!').to_string();
                program.hosts.push(HostDecl { name, span, sig, module, field });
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

    /// `std/math`, `"file" as name` or `"file"`
    fn import(&mut self) -> Res<Import> {
        let start = self.here();
        if let Tok::Name(first) = self.peek().clone() {
            self.bump();
            if self.eat("/") {
                let (name, end) = self.name("the name of a library")?;
                return Ok(Import { file: format!("{first}/{name}"), name, span: start.to(end) });
            }
            let d = Diag::error(start, "expected a library such as `std/math`, or a file in quotes");
            return Err(match (self.peek().clone(), self.tokens.get(self.at + 1).map(|t| &t.tok)) {
                (Tok::Name(from), Some(Tok::Text(file))) if from == "from" => {
                    d.help(format!("write `import \"{}\" as {first}`", String::from_utf8_lossy(file)))
                }
                _ => d.help(format!("write `import std/{first}` or `import \"{first}.muru\"`")),
            });
        }
        let (file, span) = self.quoted("a library such as `std/math`, or a file in quotes")?;
        if *self.peek() == Tok::Name("as".into()) {
            self.bump();
            let (name, end) = self.name("a name for the module")?;
            return Ok(Import { name, file, span: span.to(end) });
        }
        let stem = file.rsplit('/').next().unwrap().split('.').next().unwrap();
        let plain = stem.starts_with(|c: char| c.is_ascii_lowercase())
            && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !plain {
            return Err(Diag::error(span, "this file's name can't be used in a program")
                .help(format!("give it another: `import \"{file}\" as name`")));
        }
        Ok(Import { name: stem.to_string(), file, span })
    }

    fn quoted(&mut self, what: &str) -> Res<(String, Span)> {
        match self.peek().clone() {
            Tok::Text(t) => {
                let span = self.bump();
                String::from_utf8(t).map(|t| (t, span)).map_err(|_| Diag::error(span, "this isn't valid UTF-8"))
            }
            _ => self.expected(what),
        }
    }

    fn type_decl(&mut self) -> Res<TypeDecl> {
        let (name, span) = self.name("a name for the type")?;
        let mut params = Vec::new();
        if self.eat("(") {
            loop {
                let (p, at) = self.name("a letter for a type")?;
                let &[letter @ b'a'..=b'z'] = p.as_bytes() else {
                    return Err(Diag::error(at, "a type's parameters are single small letters, such as `a`"));
                };
                if params.contains(&letter) {
                    return Err(Diag::error(at, format!("`{p}` is already a parameter")));
                }
                params.push(letter);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        self.expect("=")?;
        // The cases may be written one per line, indented below.
        let outer = std::mem::replace(&mut self.margin, 1);
        let next = self.tokens.get(self.at + 1).map(|t| &t.tok);
        let body = match self.peek() {
            Tok::Name(n) if capital(n) && next != Some(&Tok::Sym(".")) => {
                let mut cases = Vec::new();
                loop {
                    let (name, span) = self.name("the name of a case")?;
                    if !capital(&name) {
                        return Err(Diag::error(span, "the name of a case starts with a capital letter"));
                    }
                    let (mut fields, mut names) = (Vec::new(), Vec::new());
                    if self.eat("(") {
                        loop {
                            if self.followed_by(":") {
                                let (field, at) = self.name("a name for the field")?;
                                if capital(&field) || field.ends_with('!') || field == "_" {
                                    return Err(Diag::error(at, "the name of a field is a plain name, such as `size`"));
                                }
                                if names.contains(&field) {
                                    return Err(Diag::error(at, format!("there is already a field called `{field}`")));
                                }
                                self.bump();
                                names.push(field);
                            }
                            fields.push(self.type_expr()?);
                            if !names.is_empty() && names.len() != fields.len() {
                                return Err(Diag::error(
                                    self.previous(),
                                    "either all of the fields have a name, or none",
                                ));
                            }
                            if !self.eat(",") || self.is(")") {
                                break;
                            }
                        }
                        self.expect(")")?;
                    }
                    cases.push(CaseDecl { name, span, fields, names });
                    if !self.eat("|") {
                        break;
                    }
                }
                if cases.len() > 1
                    && let Some(c) = cases.iter().find(|c| !c.names.is_empty())
                {
                    return Err(Diag::error(c.span, "only a type with one case can name its fields")
                        .help("give the fields a type of their own, and let this case hold a value of that type"));
                }
                TypeBody::Cases(cases)
            }
            _ => TypeBody::Alias(self.type_expr()?),
        };
        self.margin = outer;
        Ok(TypeDecl { name, span, params, body })
    }

    /// Whether this is a name, and `s` comes after it.
    fn followed_by(&self, s: &'static str) -> bool {
        matches!(self.peek(), Tok::Name(_)) && self.tokens.get(self.at + 1).is_some_and(|t| t.tok == Tok::Sym(s))
    }

    /// Whether what follows is `(name = ...` or `(..`: fields by their names.
    fn named(&self) -> bool {
        let after = |n: usize| self.tokens.get(self.at + n).map(|t| &t.tok);
        self.is("(")
            && !self.raw().first
            && (after(1) == Some(&Tok::Sym(".."))
                || matches!(after(1), Some(Tok::Name(_))) && after(2) == Some(&Tok::Sym("=")))
    }

    /// `name =`, before the value of a field.
    fn field(&mut self) -> Res<(String, Span)> {
        if !self.followed_by("=") {
            return Err(Diag::error(self.here(), "expected a field, such as `size = 1`")
                .help("if one field is given by name, all of them are"));
        }
        let field = self.name("a field")?;
        self.bump();
        Ok(field)
    }

    fn sig_decl(&mut self, program: &mut Program, name: String, span: Span, exported: bool) -> Res<()> {
        self.expect(":")?;
        let sig = self.signature()?;
        program.sigs.push(SigDecl { name, span, sig, exported });
        self.end_of_line()
    }

    fn signature(&mut self) -> Res<Signature> {
        let first = self.type_atom()?;
        if self.is("->!") {
            return Err(Diag::error(self.here(), "a signature is written with `->`")
                .help("the `!` at the end of the function's name already says that it does something"));
        }
        if !self.eat("->") {
            return Ok(Signature { params: None, result: first, effect: false });
        }
        let params = match first {
            TypeExpr::Tuple(parts) => parts,
            one => vec![one],
        };
        let result = self.type_atom()?;
        if self.is("->") || self.is("->!") {
            return Err(Diag::error(self.here(), "a signature has only one `->`").help(
                "write two arguments as `(i32, i32) -> i32`, and a function as an argument as `(i32 -> i32) -> i32`",
            ));
        }
        Ok(Signature { params: Some(params), result, effect: false })
    }

    /// A type, or the type of a function.
    fn type_expr(&mut self) -> Res<TypeExpr> {
        let first = self.type_atom()?;
        let effect = self.is("->!");
        if !effect && !self.is("->") {
            return Ok(first);
        }
        self.bump();
        let params = match first {
            TypeExpr::Tuple(parts) => parts,
            one => vec![one],
        };
        let result = self.type_atom()?;
        Ok(TypeExpr::Fn(Box::new(Signature { params: Some(params), result, effect })))
    }

    fn type_atom(&mut self) -> Res<TypeExpr> {
        self.deeper()?;
        let ty = if self.eat("(") {
            let mut parts = Vec::new();
            if !self.is(")") {
                parts.push(self.type_expr()?);
                while self.eat(",") {
                    parts.push(self.type_expr()?);
                }
            }
            self.expect(")")?;
            // `((f64, f64))` is kept as a tuple holding one tuple: one argument that is a pair.
            if parts.len() == 1 && !matches!(parts[0], TypeExpr::Tuple(_)) {
                parts.remove(0)
            } else {
                TypeExpr::Tuple(parts)
            }
        } else if self.eat("[") {
            let item = self.type_expr()?;
            self.expect("]")?;
            TypeExpr::List(Box::new(item))
        } else {
            let (mut name, mut span) = self.name("a type")?;
            let mut module = None;
            if self.eat(".") {
                let (inner, end) = self.name("a type of the module")?;
                module = Some(std::mem::replace(&mut name, inner));
                span = span.to(end);
            }
            let mut args = Vec::new();
            if self.eat("(") {
                args.push(self.type_expr()?);
                while self.eat(",") {
                    args.push(self.type_expr()?);
                }
                self.expect(")")?;
            }
            TypeExpr::Name { module, name, args, span }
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
                .help("leave out the parentheses: `name = ...`, or `name! = ...` for one that does something"));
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
            Tok::Name(first) => {
                let dotted = matches!(self.tokens.get(self.at + 1), Some(t) if t.tok == Tok::Sym("."));
                if !dotted && !capital(&first) {
                    self.bump();
                    return Ok(Pattern { kind: PatternKind::Name(first), span: start });
                }
                self.bump();
                let (module, name) =
                    if self.eat(".") { (Some(first), self.name("the name of a case")?.0) } else { (None, first) };
                if self.named() {
                    self.bump();
                    let (mut fields, mut rest) = (Vec::new(), false);
                    while !self.is(")") {
                        if self.eat("..") {
                            rest = true;
                            break;
                        }
                        let (field, span) = self.field()?;
                        fields.push((field, span, self.pattern()?));
                        if !self.eat(",") {
                            break;
                        }
                    }
                    let end = self.expect(")")?;
                    let kind = PatternKind::Record { module, name, fields, rest };
                    return Ok(Pattern { kind, span: start.to(end) });
                }
                let args = if self.is("(") && !self.raw().first { self.params()? } else { Vec::new() };
                return Ok(Pattern { kind: PatternKind::Case { module, name, args }, span: start.to(self.previous()) });
            }
            Tok::Text(text) => {
                let end = self.bump();
                if !self.eat("++") {
                    return Ok(Pattern { kind: PatternKind::Text(text), span: end });
                }
                let rest = self.rest("a name for what follows the text")?;
                return Ok(Pattern {
                    kind: PatternKind::Prefix(text, Box::new(rest)),
                    span: start.to(self.previous()),
                });
            }
            Tok::Char(c) => PatternKind::Number(Number::Int { value: c as i128, bits: false }),
            Tok::Sym("[") => {
                self.bump();
                let (mut items, mut rest) = (Vec::new(), None);
                while !self.is("]") {
                    if self.eat("..") {
                        rest = Some(Box::new(if self.is("]") {
                            Pattern { kind: PatternKind::Any, span: self.previous() }
                        } else {
                            self.rest("a name for the rest of the list")?
                        }));
                        if !self.is("]") {
                            return Err(Diag::error(self.here(), "`..` has to come last")
                                .help("patterns look at the start of a list: `[first, ..rest]`"));
                        }
                        break;
                    }
                    items.push(self.pattern()?);
                    if !self.eat(",") {
                        break;
                    }
                }
                let end = self.expect("]")?;
                return Ok(Pattern { kind: PatternKind::List(items, rest), span: start.to(end) });
            }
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
                if self.is(")") {
                    let end = self.bump();
                    return Ok(Pattern { kind: PatternKind::Tuple(vec![]), span: start.to(end) });
                }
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

    /// A name or `_`.
    fn rest(&mut self, what: &str) -> Res<Pattern> {
        let (name, span) = self.name(what)?;
        let kind = if name == "_" { PatternKind::Any } else { PatternKind::Name(name) };
        Ok(Pattern { kind, span })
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
                bindings.push((Some(pattern), value));
                if self.raw().first && self.raw().col == col {
                    continue;
                }
                let d = Diag::error(self.previous(), "this block has no result");
                return Err(d.help("after the bindings, add a line with the value of the whole block"));
            }
            let value = self.expr_from_line_start(col)?;
            if self.raw().first && self.raw().col == col && !matches!(self.raw().tok, Tok::Word("then" | "else")) {
                self.not_changed(&value)?;
                self.end_of_line()?;
                bindings.push((None, value));
                continue;
            }
            self.not_changed(&value)?;
            break value;
        };
        self.margin = outer;
        if self.raw().first
            && self.raw().col > outer.max(1)
            && self.raw().col < col
            && self.raw().tok != Tok::End
            && !matches!(self.raw().tok, Tok::Word("then" | "else") | Tok::Sym(")" | "]" | ","))
        {
            return Err(Diag::error(self.raw().span, "this line's indentation doesn't match any block above"));
        }
        if bindings.is_empty() {
            return Ok(result);
        }
        let span = start.to(result.span);
        Ok(Expr { kind: ExprKind::Block(bindings, Box::new(result)), span })
    }

    /// Explains what to do instead of `ball.x = 3`.
    fn not_changed(&self, value: &Expr) -> Res<()> {
        let field = matches!(value.kind, ExprKind::Field(..) | ExprKind::Name { module: Some(_), .. });
        if !field || !self.is("=") {
            return Ok(());
        }
        Err(Diag::error(self.here(), "a value never changes, so its fields can't be set")
            .help("make a new value: `new = Name(field = ..., ..old)`"))
    }

    /// Reads `pattern` if this line is `pattern = ...`.
    fn binding_start(&mut self) -> Option<Res<Pattern>> {
        let i = match &self.tokens[self.at].tok {
            Tok::Name(n) => {
                let mut i = self.at + 1;
                if self.tokens[i].tok == Tok::Sym(".") && matches!(self.tokens[i + 1].tok, Tok::Name(_)) {
                    i += 2;
                }
                let case = matches!(&self.tokens[i - 1].tok, Tok::Name(n) if capital(n));
                if i > self.at + 1 && !case {
                    return None;
                }
                if n != "_" && case && self.tokens[i].tok == Tok::Sym("(") { self.closing(i)? } else { i }
            }
            Tok::Sym("(") => self.closing(self.at)?,
            _ => return None,
        };
        let t = &self.tokens[i];
        (t.tok == Tok::Sym("=") && !t.first).then(|| self.pattern())
    }

    /// Where the bracket at `i` is closed: the token after it.
    fn closing(&self, mut i: usize) -> Option<usize> {
        let mut open = 0;
        loop {
            match self.tokens[i].tok {
                Tok::Sym("(" | "[") => open += 1,
                Tok::Sym(")" | "]") => open -= 1,
                Tok::End => return None,
                _ => {}
            }
            i += 1;
            if open == 0 {
                return Some(i);
            }
        }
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
        let after = match self.peek() {
            Tok::Name(_) => Some(self.at + 1),
            Tok::Sym("(") => self.closing(self.at),
            _ => None,
        };
        if !after.is_some_and(|i| self.tokens[i].tok == Tok::Sym("=>")) {
            return self.binary(0);
        }
        self.deeper()?;
        let start = self.here();
        let params = if self.eat("(") {
            let mut params = Vec::new();
            if !self.is(")") {
                params.push(self.pattern()?);
                while self.eat(",") {
                    params.push(self.pattern()?);
                }
            }
            self.expect(")")?;
            params
        } else {
            vec![self.pattern()?]
        };
        self.expect("=>")?;
        let body = self.block()?;
        self.depth -= 1;
        let span = start.to(body.span);
        Ok(Expr { kind: ExprKind::Lambda(params, Box::new(body)), span })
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
        let mut e = self.atom()?;
        while (self.is("[") || self.is(".")) && !self.raw().first {
            if self.eat(".") {
                let (field, at) = self.name("the name of a field")?;
                let span = start.to(at);
                e = Expr { kind: ExprKind::Field(Box::new(e), field, at), span };
                continue;
            }
            self.bump();
            let outer = std::mem::replace(&mut self.margin, 1);
            self.open += 1;
            let index = self.expr()?;
            self.open -= 1;
            let end = self.expect("]")?;
            self.margin = outer;
            let span = start.to(end);
            e = Expr { kind: ExprKind::Index(Box::new(e), Box::new(index)), span };
        }
        Ok(e)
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
            Tok::Text(t) => {
                self.bump();
                ExprKind::Text(t)
            }
            Tok::Char(c) => {
                self.bump();
                ExprKind::Number(Number::Int { value: c as i128, bits: false })
            }
            Tok::Sym("[") => ExprKind::List(self.items("[", "]")?),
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
                if capital(&name) && self.named() {
                    return self.record(start, module, name);
                }
                if capital(&name) {
                    let args = if self.is("(") && !self.raw().first { self.args()? } else { Vec::new() };
                    return Ok(Expr { kind: ExprKind::Case { module, name, args }, span: start.to(self.previous()) });
                }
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
        self.items("(", ")")
    }

    fn items(&mut self, opening: &str, closing: &str) -> Res<Vec<Expr>> {
        let (open, outer) = self.enter(opening)?;
        let mut items = Vec::new();
        // A comma may follow the last one.
        while !self.is(closing) {
            items.push(self.expr()?);
            if !self.eat(",") {
                break;
            }
        }
        self.leave(closing, open, outer)?;
        Ok(items)
    }

    /// `(x = 1, ..old)`
    #[inline(never)]
    fn record(&mut self, start: Span, module: Option<String>, name: String) -> Res<Expr> {
        let (open, outer) = self.enter("(")?;
        let (mut fields, mut base) = (Vec::new(), None);
        while !self.is(")") {
            if self.eat("..") {
                base = Some(Box::new(self.expr()?));
                if self.is(",") {
                    return Err(Diag::error(self.here(), "`..` has to come last"));
                }
                break;
            }
            let (field, span) = self.field()?;
            fields.push((field, span, self.expr()?));
            if !self.eat(",") {
                break;
            }
        }
        self.leave(")", open, outer)?;
        Ok(Expr { kind: ExprKind::Record { module, name, fields, base }, span: start.to(self.previous()) })
    }

    /// Reads an opening bracket. Gives its place, and the margin outside of it.
    fn enter(&mut self, opening: &str) -> Res<(Span, usize)> {
        let open = self.expect(opening)?;
        self.open += 1;
        Ok((open, std::mem::replace(&mut self.margin, 1)))
    }

    fn leave(&mut self, closing: &str, open: Span, outer: usize) -> Res<()> {
        if !self.is(closing) {
            if *self.peek() == Tok::End {
                let what = if closing == ")" { "parenthesis" } else { "bracket" };
                return Err(Diag::error(open, format!("this {what} is never closed")));
            }
            self.open = 0;
            return match self.end_of_line() {
                Ok(()) => self.expected(&format!("`{closing}`")),
                Err(d) => Err(d),
            };
        }
        self.bump();
        self.open -= 1;
        self.margin = outer;
        Ok(())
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
        // The value ends with its line, so that a case can start with `-1` or `(`.
        let outer = std::mem::replace(&mut self.margin, usize::MAX);
        let value = self.expr()?;
        self.margin = outer;
        let t = self.raw();
        if !t.first || t.col <= self.margin {
            return Err(Diag::error(self.here(), "expected the cases of this `match`, indented below it")
                .help("each case is a line such as `0 -> 1`"));
        }
        let col = t.col;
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

/// Cases of types start with a capital letter, and nothing else does.
fn capital(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}
