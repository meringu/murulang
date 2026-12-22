//! A language server: errors, hover, definitions, references, rename, completion, symbols and parameter help.

use murulang::analysis::{Analysis, BUILTIN_DOCS, Name, Origin, analyse};
use murulang::diag::Span;
use murulang::lexer::WORDS;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;

struct Document {
    source: String,
    analysis: Analysis,
}

pub fn serve() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut documents: HashMap<String, Document> = HashMap::new();
    while let Some(message) = read(&mut input)? {
        let method = message["method"].as_str().unwrap_or("");
        let params = &message["params"];
        let uri = params["textDocument"]["uri"].as_str().unwrap_or("").to_string();
        match method {
            "exit" => break,
            "textDocument/didOpen" | "textDocument/didChange" => {
                let text = match method {
                    "textDocument/didOpen" => &params["textDocument"]["text"],
                    // The server asks for whole documents, so the last change holds everything.
                    _ => &params["contentChanges"].as_array().and_then(|c| c.last()).unwrap_or(&Value::Null)["text"],
                };
                if let Some(source) = text.as_str() {
                    let document = open(&uri, source.to_string());
                    let diagnostics = document.diagnostics(&uri);
                    write(
                        &mut output,
                        &json!({
                            "jsonrpc": "2.0",
                            "method": "textDocument/publishDiagnostics",
                            "params": { "uri": uri, "diagnostics": diagnostics },
                        }),
                    )?;
                    documents.insert(uri, document);
                }
            }
            "textDocument/didClose" => {
                documents.remove(&uri);
                write(
                    &mut output,
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "textDocument/publishDiagnostics",
                        "params": { "uri": uri, "diagnostics": [] },
                    }),
                )?;
            }
            _ if message.get("id").is_some() && !method.is_empty() => {
                let answer = match (method, documents.get(&uri)) {
                    ("initialize", _) => Ok(capabilities()),
                    ("shutdown", _) => Ok(Value::Null),
                    (m, Some(d)) => d.request(m, &uri, params),
                    (m, None) if m.starts_with("textDocument/") => Ok(Value::Null),
                    (m, None) => Err((-32601, format!("{m} isn't supported"))),
                };
                let mut reply = json!({ "jsonrpc": "2.0", "id": message["id"] });
                match answer {
                    Ok(result) => reply["result"] = result,
                    Err((code, text)) => reply["error"] = json!({ "code": code, "message": text }),
                }
                write(&mut output, &reply)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// None when the editor has gone.
fn read(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().map_err(io::Error::other)?;
        }
    }
    let mut body = Vec::new();
    input.take(length).read_to_end(&mut body)?;
    if (body.len() as u64) < length {
        return Ok(None);
    }
    serde_json::from_slice(&body).map(Some).map_err(io::Error::other)
}

fn write(output: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n{body}", body.len())?;
    output.flush()
}

fn capabilities() -> Value {
    json!({
        "capabilities": {
            "positionEncoding": "utf-16",
            "textDocumentSync": 1,
            "hoverProvider": true,
            "definitionProvider": true,
            "referencesProvider": true,
            "documentHighlightProvider": true,
            "documentSymbolProvider": true,
            "renameProvider": { "prepareProvider": true },
            "completionProvider": { "triggerCharacters": [".", "/"] },
            "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
        },
        "serverInfo": { "name": "muru", "version": env!("CARGO_PKG_VERSION") },
    })
}

fn open(uri: &str, source: String) -> Document {
    let folder = file_path(uri).and_then(|p| p.parent().map(PathBuf::from));
    let analysis = analyse(&source, &|name| std::fs::read(folder.as_ref()?.join(name)).ok());
    Document { source, analysis }
}

fn file_path(uri: &str) -> Option<PathBuf> {
    let path = uri.strip_prefix("file://")?;
    let mut bytes = Vec::new();
    let mut rest = path.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        let hex = (b == b'%').then(|| tail.get(..2)).flatten().and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(v) => {
                bytes.push(v);
                rest = &tail[2..];
            }
            None => {
                bytes.push(b);
                rest = tail;
            }
        }
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

type Answer = Result<Value, (i32, String)>;

impl Document {
    fn position(&self, byte: usize) -> Value {
        let byte = byte.min(self.source.len());
        let start = self.source[..byte].rfind('\n').map_or(0, |i| i + 1);
        let line = self.source[..byte].matches('\n').count();
        json!({ "line": line, "character": self.source[start..byte].encode_utf16().count() })
    }

    fn range(&self, span: Span) -> Value {
        json!({ "start": self.position(span.start), "end": self.position(span.end) })
    }

    fn byte(&self, position: &Value) -> usize {
        let line = position["line"].as_u64().unwrap_or(0) as usize;
        let mut units = position["character"].as_u64().unwrap_or(0) as usize;
        let start = match line {
            0 => 0,
            n => self.source.match_indices('\n').nth(n - 1).map_or(self.source.len(), |(i, _)| i + 1),
        };
        for (i, c) in self.source[start..].char_indices() {
            if units == 0 || c == '\n' {
                return start + i;
            }
            units = units.saturating_sub(c.len_utf16());
        }
        self.source.len()
    }

    fn diagnostics(&self, uri: &str) -> Value {
        let all = self.analysis.diagnostics.iter().map(|d| {
            let mut out = json!({
                "range": self.range(d.span),
                "severity": if d.warning { 2 } else { 1 },
                "source": "muru",
                "message": d.message,
            });
            if let Some(help) = &d.help {
                let location = json!({ "uri": uri, "range": self.range(d.span) });
                out["relatedInformation"] = json!([{ "location": location, "message": help }]);
            }
            if d.warning {
                out["tags"] = json!([1]); // shown faded
            }
            out
        });
        all.collect()
    }

    fn request(&self, method: &str, uri: &str, params: &Value) -> Answer {
        let byte = self.byte(&params["position"]);
        let name = self.analysis.at(byte);
        Ok(match method {
            "textDocument/hover" => match name {
                Some(n) => {
                    let mut text = format!("```muru\n{} : {}\n```", n.name, n.ty);
                    if let Some(doc) = self.analysis.doc(&self.source, n) {
                        text.push_str(&format!("\n\n{doc}"));
                    }
                    json!({ "contents": { "kind": "markdown", "value": text }, "range": self.range(n.span) })
                }
                None => Value::Null,
            },
            "textDocument/definition" => match name.and_then(definition) {
                // Point at the whole name, not only its first letter.
                Some(start) => json!({ "uri": uri, "range": self.range(start) }),
                None => Value::Null,
            },
            "textDocument/references" => match name {
                Some(n) => self.analysis.same(n).map(|n| json!({ "uri": uri, "range": self.range(n.span) })).collect(),
                None => json!([]),
            },
            "textDocument/documentHighlight" => match name {
                Some(n) => self.analysis.same(n).map(|n| json!({ "range": self.range(n.span) })).collect(),
                None => json!([]),
            },
            "textDocument/prepareRename" => match name.filter(|n| definition(n).is_some()) {
                Some(n) => json!({ "range": self.range(n.span), "placeholder": n.name }),
                None => Value::Null,
            },
            "textDocument/rename" => {
                let new = params["newName"].as_str().unwrap_or("");
                let Some(n) = name.filter(|n| definition(n).is_some()) else {
                    return Err((-32803, "only names from this file can be renamed".into()));
                };
                // A name keeps its `!`, whether or not it is typed again.
                let effect = n.name.ends_with('!');
                let new = if effect { new.strip_suffix('!').unwrap_or(new) } else { new };
                let valid = new.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && new.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && new != "_"
                    && !WORDS.contains(&new);
                if !valid {
                    return Err((-32803, format!("`{new}` can't be used as a name")));
                }
                let new = if effect { format!("{new}!") } else { new.to_string() };
                let edits: Vec<Value> =
                    self.analysis.same(n).map(|n| json!({ "range": self.range(n.span), "newText": new })).collect();
                json!({ "changes": { uri: edits } })
            }
            "textDocument/documentSymbol" => self.symbols(),
            "textDocument/completion" => self.completion(byte),
            "textDocument/signatureHelp" => self.signature(byte),
            m => return Err((-32601, format!("{m} isn't supported"))),
        })
    }

    fn symbols(&self) -> Value {
        let mut seen = Vec::new();
        let mut out = Vec::new();
        for n in &self.analysis.names {
            if n.of == Origin::Function(n.span) && !seen.contains(&&n.name) {
                seen.push(&n.name);
                out.push(json!({
                    "name": n.name,
                    "detail": n.ty.to_string(),
                    "kind": if n.ty.params.is_some() { 12 } else { 14 }, // function or constant
                    "range": self.range(n.span),
                    "selectionRange": self.range(n.span),
                }));
            }
        }
        out.into()
    }

    fn completion(&self, byte: usize) -> Value {
        let before = &self.source[..byte];
        let word = before.trim_end_matches(in_name);
        if word.rsplit('\n').next() == Some("import std/") {
            let names = murulang::std_modules::ALL.iter();
            return names.map(|(name, _)| json!({ "label": name, "kind": 9 })).collect();
        }
        if let Some(rest) = word.strip_suffix('.') {
            let start = rest.trim_end_matches(in_name).len();
            let module = self.analysis.modules.iter().find(|m| m.0 == rest[start..]);
            let fields = || {
                let all = self.analysis.fields.iter();
                all.map(|(name, ty, of)| json!({ "label": name, "kind": 5, "detail": format!("{ty}, in {of}") }))
                    .collect()
            };
            return module.map_or_else(fields, |(_, file, exports)| {
                exports
                    .iter()
                    .map(|(name, ty)| {
                        let kind = if ty.params.is_some() { 3 } else { 21 };
                        json!({
                            "label": name, "kind": kind, "detail": ty.to_string(),
                            "documentation": self.analysis.export_doc(file, name),
                        })
                    })
                    .collect()
            });
        }
        let mut items = Vec::new();
        let mut seen = Vec::new();
        let here = self.declaration(byte);
        for n in &self.analysis.names {
            // Locals are only offered inside their own equation.
            let reachable = match n.of {
                Origin::Local(_) => self.declaration(n.span.start) == here && n.span.end < byte,
                _ => true,
            };
            if definition(n).is_some() && reachable && !seen.contains(&&n.name) {
                seen.push(&n.name);
                let kind = if n.ty.params.is_some() { 3 } else { 6 };
                let doc = self.analysis.doc(&self.source, n);
                items.push(json!({ "label": n.name, "kind": kind, "detail": n.ty.to_string(), "documentation": doc }));
            }
        }
        for (name, params, doc) in BUILTIN_DOCS {
            items
                .push(json!({ "label": name, "kind": 3, "detail": format!("{name}({params})"), "documentation": doc }));
        }
        items.extend(self.analysis.modules.iter().map(|m| json!({ "label": m.0, "kind": 9, "detail": m.1 })));
        items.extend(WORDS.iter().map(|w| json!({ "label": w, "kind": 14 })));
        items.into()
    }

    /// Where the declaration around a byte starts.
    fn declaration(&self, byte: usize) -> usize {
        let mut start = 0;
        for (i, _) in self.source[..byte].match_indices('\n') {
            if self.source[i + 1..].starts_with(|c: char| !c.is_whitespace() && c != '#') && i < byte {
                start = i + 1;
            }
        }
        start
    }

    /// Shows the types of the function whose call is being written.
    fn signature(&self, byte: usize) -> Value {
        let (mut depth, mut argument) = (0, 0);
        for (i, c) in self.source[..byte].char_indices().rev() {
            match c {
                ')' | ']' => depth += 1,
                '(' | '[' if depth > 0 => depth -= 1,
                // Commas in a list that is still open don't count.
                '[' => argument = 0,
                '(' => {
                    let Some(n) = self.called(i) else { return Value::Null };
                    let params: Vec<Value> =
                        n.1.params.iter().flatten().map(|p| json!({ "label": p.to_string() })).collect();
                    return json!({
                        "signatures": [{ "label": format!("{} : {}", n.0, n.1), "parameters": params }],
                        "activeSignature": 0,
                        "activeParameter": argument,
                    });
                }
                ',' if depth == 0 => argument += 1,
                _ => {}
            }
        }
        Value::Null
    }

    /// The function named just before a parenthesis. The call may not parse yet, so this goes by name.
    fn called(&self, at: usize) -> Option<(String, murulang::types::FnTy)> {
        let before = &self.source[..at];
        let start = before.trim_end_matches(in_name).len();
        let name = &before[start..];
        if let Some(rest) = before[..start].strip_suffix('.') {
            let m = rest.trim_end_matches(in_name).len();
            let module = self.analysis.modules.iter().find(|x| x.0 == rest[m..])?;
            return module.2.iter().find(|e| e.0 == name).cloned();
        }
        let n = self.analysis.names.iter().find(|n| n.name == name && n.ty.params.is_some())?;
        Some((n.name.clone(), n.ty.clone()))
    }
}

fn in_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '!'
}

/// Where a name from this file is defined.
fn definition(n: &Name) -> Option<Span> {
    match n.of {
        Origin::Local(span) | Origin::Function(span) => Some(span),
        Origin::Module(_) | Origin::Builtin | Origin::Field => None,
    }
}
