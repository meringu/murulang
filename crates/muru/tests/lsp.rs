//! Talks to the language server the way an editor does.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdout, Command, Stdio};

struct Editor {
    server: Child,
    from: BufReader<ChildStdout>,
    next: u64,
}

const URI: &str = "file:///tmp/test.muru";

impl Editor {
    fn new() -> Self {
        let mut server = Command::new(env!("CARGO_BIN_EXE_muru"))
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let from = BufReader::new(server.stdout.take().unwrap());
        let mut e = Editor { server, from, next: 0 };
        let hello = e.ask("initialize", json!({ "capabilities": {} }));
        assert_eq!(hello["capabilities"]["hoverProvider"], true);
        e.tell("initialized", json!({}));
        e
    }

    fn send(&mut self, message: Value) {
        let body = message.to_string();
        let input = self.server.stdin.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        input.flush().unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut length = 0;
        loop {
            let mut line = String::new();
            self.from.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            length = line.trim().strip_prefix("Content-Length: ").unwrap().parse().unwrap();
        }
        let mut body = vec![0; length];
        self.from.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params }));
        let mut reply = self.receive();
        assert_eq!(reply["id"], self.next);
        match reply.get("error") {
            Some(e) => e.clone(),
            None => reply["result"].take(),
        }
    }

    /// Opens a document and returns its errors.
    fn open(&mut self, text: &str) -> Value {
        self.tell("textDocument/didOpen", json!({ "textDocument": { "uri": URI, "text": text } }));
        self.receive()["params"]["diagnostics"].take()
    }

    fn ask_at(&mut self, method: &str, line: u32, character: u32) -> Value {
        let position = json!({ "line": line, "character": character });
        self.ask(method, json!({ "textDocument": { "uri": URI }, "position": position }))
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.tell("exit", json!({}));
        self.server.wait().unwrap();
    }
}

const PROGRAM: &str = "\
import std/math
# Half of a number. Kōwhai 🌼
half(x) = x / 2
main =
  angle = half(math.pi)
  math.sin(angle)
";

#[test]
fn an_editing_session() {
    let mut e = Editor::new();
    assert_eq!(e.open(PROGRAM), json!([]));

    let hover = e.ask_at("textDocument/hover", 4, 11);
    let text = hover["contents"]["value"].as_str().unwrap();
    assert!(text.contains("half : f64 -> f64") && text.contains("Half of a number"), "{text}");
    let hover = e.ask_at("textDocument/hover", 5, 8);
    assert!(hover["contents"]["value"].as_str().unwrap().contains("sin : f64 -> f64"));

    let to = e.ask_at("textDocument/definition", 4, 11);
    assert_eq!(to["range"], json!({ "start": { "line": 2, "character": 0 }, "end": { "line": 2, "character": 4 } }));
    assert_eq!(e.ask_at("textDocument/references", 5, 12).as_array().unwrap().len(), 2);

    let symbols = e.ask("textDocument/documentSymbol", json!({ "textDocument": { "uri": URI } }));
    let names: Vec<&str> = symbols.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["half", "main"]);

    let items = e.ask_at("textDocument/completion", 5, 7);
    let labels: Vec<&str> = items.as_array().unwrap().iter().map(|s| s["label"].as_str().unwrap()).collect();
    assert!(labels.contains(&"atan2") && !labels.contains(&"half"));
    let items = e.ask_at("textDocument/completion", 5, 2);
    let labels: Vec<&str> = items.as_array().unwrap().iter().map(|s| s["label"].as_str().unwrap()).collect();
    assert!(labels.contains(&"half") && labels.contains(&"angle") && !labels.contains(&"x"), "{labels:?}");

    let help = e.ask_at("textDocument/signatureHelp", 4, 15);
    assert_eq!(help["signatures"][0]["label"], "half : f64 -> f64");

    let at = json!({ "line": 5, "character": 12 });
    let edit =
        e.ask("textDocument/rename", json!({ "textDocument": { "uri": URI }, "position": at, "newName": "turn" }));
    assert_eq!(edit["changes"][URI].as_array().unwrap().len(), 2);
    let refused =
        e.ask("textDocument/rename", json!({ "textDocument": { "uri": URI }, "position": at, "newName": "if" }));
    assert!(refused["message"].as_str().unwrap().contains("can't be used"));
}

#[test]
fn names_with_effects() {
    let mut e = Editor::new();
    assert_eq!(
        e.open("import std/io\nmain! = greet!(\"you\")\ngreet!(who) = io.print!(\"Hello \" ++ who)\n"),
        json!([])
    );
    let hover = e.ask_at("textDocument/hover", 1, 10);
    assert!(hover["contents"]["value"].as_str().unwrap().contains("greet! : bytes -> ()"), "{hover}");
    let position = json!({ "line": 1, "character": 10 });
    let edit = e
        .ask("textDocument/rename", json!({ "textDocument": { "uri": URI }, "position": position, "newName": "hail" }));
    assert_eq!(edit["changes"][URI].as_array().unwrap().len(), 2);
    assert_eq!(edit["changes"][URI][0]["newText"], "hail!");
    e.open("import std/\n");
    let items = e.ask_at("textDocument/completion", 0, 11);
    assert!(items.as_array().unwrap().iter().any(|i| i["label"] == "bytes"), "{items}");
}

#[test]
fn errors_point_at_the_right_place() {
    let mut e = Editor::new();
    // The flower is two UTF-16 units, which is how editors count.
    let found = e.open("main = 1 # 🌼\nf(x) = y");
    assert_eq!(
        found[0]["range"],
        json!({ "start": { "line": 1, "character": 7 }, "end": { "line": 1, "character": 8 } })
    );
    assert!(e.ask("workspace/nonsense", json!({}))["message"].as_str().unwrap().contains("isn't supported"));
    assert_eq!(e.open("main = 1"), json!([]));
}
