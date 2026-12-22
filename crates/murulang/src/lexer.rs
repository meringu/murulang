//! Source text to tokens.

use crate::diag::{Diag, Span};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Name(String),
    /// A reserved word.
    Word(&'static str),
    /// `bits` is true for hexadecimal and binary literals, which may use the sign bit.
    Int {
        value: u64,
        bits: bool,
    },
    Float(f64),
    Text(Vec<u8>),
    /// `'a'`: the number of one byte.
    Char(u8),
    Sym(&'static str),
    End,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
    /// Column of the token, from 1.
    pub col: usize,
    /// Whether it is the first token on its line.
    pub first: bool,
}

pub const WORDS: &[&str] =
    &["and", "else", "export", "false", "host", "if", "import", "match", "not", "or", "then", "true", "type"];

/// Longest first, so that `>>>` wins over `>>`.
pub const SYMBOLS: &[&str] = &[
    ">>>", "->!", "->", "=>", "|>", "==", "!=", "<=", ">=", "<<", ">>", "++", "..", "(", ")", "[", "]", ",", ".", ":",
    "=", "+", "-", "*", "/", "%", "&", "|", "^", "<", ">",
];

pub fn lex(src: &str) -> Result<Vec<Token>, Diag> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut line_start, mut first) = (0, 0, true);
    while i < bytes.len() {
        let start = i;
        let c = bytes[i];
        match c {
            b'\n' => {
                i += 1;
                line_start = i;
                first = true;
                continue;
            }
            b' ' | b'\r' => {
                i += 1;
                continue;
            }
            b'\t' => {
                return Err(Diag::error(Span::new(i, i + 1), "this is a tab").help("indent with spaces instead"));
            }
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            _ => {}
        }
        let tok = if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            // A name that does something ends in `!`. `a!=b` is still a comparison.
            if bytes.get(i) == Some(&b'!') && bytes.get(i + 1) != Some(&b'=') {
                i += 1;
            }
            let name = &src[start..i];
            match WORDS.iter().find(|w| **w == name) {
                Some(w) => Tok::Word(w),
                None => Tok::Name(name.to_string()),
            }
        } else if c.is_ascii_digit() {
            let (tok, end) = number(src, start)?;
            i = end;
            tok
        } else if c == b'"' {
            let (value, end) = quoted(src, start, b'"')?;
            i = end;
            Tok::Text(value)
        } else if c == b'\'' {
            let (value, end) = quoted(src, start, b'\'')?;
            i = end;
            let [byte] = value[..] else {
                return Err(Diag::error(Span::new(start, end), "single quotes hold exactly one byte, as in `'a'`")
                    .help("text goes in double quotes"));
            };
            Tok::Char(byte)
        } else if let Some(s) = SYMBOLS.iter().find(|s| s.as_bytes()[0] == c && src[i..].starts_with(**s)) {
            i += s.len();
            Tok::Sym(s)
        } else {
            let ch = src[i..].chars().next().unwrap();
            let span = Span::new(i, i + ch.len_utf8());
            let diag = Diag::error(span, format!("`{ch}` isn't used in Murulang"));
            return Err(match ch {
                '!' => diag.help("write `not x` for logical not, or `a != b` to compare"),
                '?' => diag.help("write `if a then b else c`"),
                '{' | '}' | ';' => diag.help("blocks are made by indenting, one binding per line"),
                _ => diag,
            });
        };
        out.push(Token { tok, span: Span::new(start, i), col: start - line_start + 1, first });
        first = false;
    }
    let end = src.len();
    out.push(Token { tok: Tok::End, span: Span::new(end, end), col: 0, first: true });
    Ok(out)
}

/// Text between quotes, with its escapes replaced, and where it ends.
fn quoted(src: &str, start: usize, quote: u8) -> Result<(Vec<u8>, usize), Diag> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = start + 1;
    loop {
        match bytes.get(i) {
            None | Some(b'\n') => return Err(Diag::error(Span::new(start, i), "this text has no closing quote")),
            Some(&c) if c == quote => return Ok((out, i + 1)),
            Some(b'\\') => {
                let hex = src.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok());
                match (bytes.get(i + 1), hex) {
                    (Some(b'n'), _) => out.push(b'\n'),
                    (Some(b't'), _) => out.push(b'\t'),
                    (Some(b'r'), _) => out.push(b'\r'),
                    (Some(b'0'), _) => out.push(0),
                    (Some(&c @ (b'\\' | b'"' | b'\'')), _) => out.push(c),
                    (Some(b'x'), Some(v)) => {
                        out.push(v);
                        i += 2;
                    }
                    _ => {
                        return Err(Diag::error(Span::new(i, i + 1), "there is no such escape")
                            .help("use `\\n`, `\\t`, `\\r`, `\\0`, `\\\\`, `\\\"`, `\\'`, or a byte such as `\\x1b`"));
                    }
                }
                i += 2;
            }
            Some(&c) => {
                out.push(c);
                i += 1;
            }
        }
    }
}

fn number(src: &str, start: usize) -> Result<(Tok, usize), Diag> {
    let bytes = src.as_bytes();
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        end += 1;
    }
    let digits = |from: usize, to: usize| src[from..to].replace('_', "");
    for (prefix, radix) in [("0x", 16), ("0b", 2)] {
        if src[start..end].starts_with(prefix) {
            return u64::from_str_radix(&digits(start + 2, end), radix)
                .map(|value| (Tok::Int { value, bits: true }, end))
                .map_err(|_| Diag::error(Span::new(start, end), "this isn't a valid number"));
        }
    }
    let mut float = false;
    if bytes.get(end) == Some(&b'.')
        && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)
        && src[start..end].bytes().all(|b| b.is_ascii_digit() || b == b'_')
    {
        float = true;
        end += 1;
        while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
            end += 1;
        }
    }
    // An exponent's sign isn't alphanumeric, so it ended the scan above.
    if matches!(bytes[end - 1], b'e' | b'E') && matches!(bytes.get(end), Some(b'+' | b'-')) {
        end += 1;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
    }
    let text = digits(start, end);
    let bad = || Diag::error(Span::new(start, end), "this isn't a valid number");
    if float || text.contains(['e', 'E']) {
        if text.ends_with(|c: char| !c.is_ascii_digit()) {
            return Err(bad());
        }
        return text.parse().map(|v| (Tok::Float(v), end)).map_err(|_| bad());
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return text
            .parse()
            .map(|value| (Tok::Int { value, bits: false }, end))
            .map_err(|_| Diag::error(Span::new(start, end), "this number doesn't fit in 64 bits"));
    }
    Err(bad().help("names can't start with a digit, and multiplication needs a `*`"))
}
