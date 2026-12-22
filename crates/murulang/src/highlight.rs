//! Source text to HTML with a class for each kind of token. Works on programs with errors, too.

use crate::check::BUILTINS;
use crate::lexer::{SYMBOLS, WORDS};
use crate::types::Ty;

pub fn html(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len() * 3);
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let c = bytes[i];
        let class = if c == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            "c"
        } else if c == b'"' || c == b'\'' {
            i += 1;
            while i < bytes.len() && bytes[i] != c && bytes[i] != b'\n' {
                // What an escape stands for can't end the text.
                i += if bytes[i] == b'\\' && bytes.get(i + 1).is_some_and(|b| *b != b'\n') { 2 } else { 1 };
            }
            i = i.min(bytes.len());
            while !src.is_char_boundary(i) {
                i += 1;
            }
            if bytes.get(i) == Some(&c) {
                i += 1;
            }
            "s"
        } else if c.is_ascii_digit() {
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'_'
                    || (bytes[i] == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)))
            {
                i += 1;
            }
            "n"
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if bytes.get(i) == Some(&b'!') && bytes.get(i + 1) != Some(&b'=') {
                i += 1;
            }
            let word = &src[start..i];
            let line = &src[src[..start].rfind('\n').map_or(0, |n| n + 1)..start];
            let head = line.starts_with("import ") || line.starts_with("host ");
            if WORDS.contains(&word) || head && ["as", "from"].contains(&word) {
                "k"
            } else if bytes.get(i) == Some(&b'.') || start > 0 && bytes[start - 1] == b'/' {
                // A library, such as `bytes`
                ""
            } else if Ty::from_name(word).is_some() || word.starts_with(|c: char| c.is_ascii_uppercase()) {
                "t"
            } else if start == 0 || bytes[start - 1] == b'\n' {
                "d"
            } else if bytes.get(i) == Some(&b'(') {
                if BUILTINS.iter().any(|b| b.0 == word) { "b" } else { "f" }
            } else {
                ""
            }
        } else if let Some(s) = SYMBOLS.iter().find(|s| src[i..].starts_with(**s)) {
            i += s.len();
            "o"
        } else {
            i += src[i..].chars().next().unwrap().len_utf8();
            ""
        };
        let escaped = src[start..i].replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        if class.is_empty() {
            out.push_str(&escaped);
        } else {
            out.push_str(&format!("<i class={class}>{escaped}</i>"));
        }
    }
    out
}
