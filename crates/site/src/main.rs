//! Builds the website into `dist/`: the playground, and the documentation from `docs/*.md`.
//!
//! Code blocks marked `muru` are programs: `muru = 4` also says what `main` is, `muru prints = text` what it prints
//! (with `\\n` where a line ends), `muru live` draws the result, `muru
//! error` must not compile, and `muru part` isn't a whole program. `crates/murulang/tests/docs.rs` checks all of them.

use murulang::analysis::{BUILTIN_DOCS, analyse};
use murulang::highlight::html as highlight;
use murulang::std_modules;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd, html};
use std::fs;
use std::path::Path;

/// File name, title, and description of each page made from Markdown, in reading order.
const PAGES: &[(&str, &str, &str)] = &[
    ("learn", "Learn Murulang", "An introduction to Murulang, with programs to run and change."),
    ("reference", "Language reference", "Syntax, types, patterns, effects, imports and built-in functions."),
    ("libraries", "Libraries", "The functions that come with Murulang."),
    ("playground", "Playground guide", "Pictures, animation, sound and games in the playground."),
    ("javascript", "Using it from JavaScript", "Calling compiled programs from a web page, and the muru command."),
    ("editors", "Editors", "Highlighting, errors and completion in VS Code, Neovim, Vim and others."),
    ("internals", "How it works", "The steps of the compiler, its optimiser, how it manages memory, and benchmarks."),
];

struct Example {
    section: String,
    id: String,
    title: String,
    description: String,
    source: String,
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dist = root.join("dist");
    fs::create_dir_all(&dist).unwrap();
    for file in fs::read_dir(root.join("site/static")).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), dist.join(file.file_name())).unwrap();
    }
    let template = fs::read_to_string(root.join("site/template.html")).unwrap();
    let page = |file: &str, title: &str, description: &str, nav: &str, body: &str, script: &str| {
        let out = template
            .replace("{{title}}", &escape(title))
            .replace("{{description}}", &escape(description))
            .replace("{{script}}", script)
            .replace("{{nav}}", nav)
            .replace("{{body}}", body);
        fs::write(dist.join(format!("{file}.html")), out).unwrap();
    };

    let examples = examples(&root);
    let options: String = sections(&examples)
        .iter()
        .map(|(section, items)| {
            let items: String =
                items.iter().map(|e| format!("<option value=\"{}\">{}</option>", e.id, escape(&e.title))).collect();
            format!("<optgroup label=\"{}\">{items}</optgroup>", escape(section))
        })
        .collect();
    let playground = fs::read_to_string(root.join("site/playground.html")).unwrap().replace("{{examples}}", &options);
    let description =
        "Murulang is a small functional language that compiles to WebAssembly. Write and run programs in your browser.";
    page("index", "Playground", description, &nav("index"), &playground, "playground.js");

    for (file, title, description) in PAGES {
        let text = match *file {
            "libraries" => libraries(&root),
            _ => fs::read_to_string(root.join(format!("docs/{file}.md"))).unwrap(),
        };
        let (body, contents) = markdown(&text);
        page(file, title, description, &nav(file), &docs_page(file, &body, &contents), "docs.js");
    }

    let gallery: String = sections(&examples)
        .iter()
        .map(|(section, items)| {
            let cards: String = items.iter().map(|e| card(e)).collect();
            format!(
                "<h2 id=\"{0}\">{1}</h2><ul class=\"cards\" role=\"list\">{cards}</ul>",
                slug(section),
                escape(section)
            )
        })
        .collect();
    let body = format!(
        "<main class=\"gallery\"><h1 id=\"content\" tabindex=\"-1\">Examples</h1>\
         <p>Each of these opens in the playground, where you can change it and see what happens.</p>{gallery}</main>"
    );
    page(
        "examples",
        "Examples",
        "Pictures, animations, sounds, games and numbers.",
        &nav("examples"),
        &body,
        "docs.js",
    );
    let missing = "<main class=\"gallery\"><h1 id=\"content\" tabindex=\"-1\">There is no page here</h1>\
                   <p>Try the <a href=\"/\">playground</a> or the <a href=\"/learn.html\">tour of the language</a>.</p></main>";
    page("404", "Page not found", "There is no page here.", &nav(""), missing, "docs.js");

    let json: Vec<String> = examples.iter().map(|e| format!("{}:{}", quote(&e.id), quote(&e.source))).collect();
    fs::write(dist.join("examples.json"), format!("{{{}}}", json.join(","))).unwrap();
    println!("{} pages and {} examples in {}", PAGES.len() + 3, examples.len(), dist.display());
}

fn nav(current: &str) -> String {
    let mut out = String::new();
    let links =
        [("index", "/", "Playground"), ("examples", "/examples.html", "Examples"), ("learn", "/learn.html", "Docs")];
    let docs = PAGES.iter().any(|p| p.0 == current);
    for (id, href, text) in links {
        let here = id == current;
        let mark = if here {
            " aria-current=\"page\""
        } else if id == "learn" && docs {
            " aria-current=\"true\""
        } else {
            ""
        };
        out += &format!("<li><a href=\"{href}\"{mark}>{text}</a></li>");
    }
    out
}

fn docs_page(current: &str, body: &str, contents: &[(String, String)]) -> String {
    let mut side = String::new();
    for (file, title, _) in PAGES {
        let here = *file == current;
        let mark = if here { " aria-current=\"page\"" } else { "" };
        side += &format!("<li><a href=\"/{file}.html\"{mark}>{}</a>", escape(title));
        if here && !contents.is_empty() {
            side += "<ul>";
            for (id, text) in contents {
                side += &format!("<li><a href=\"#{id}\">{text}</a></li>");
            }
            side += "</ul>";
        }
        side += "</li>";
    }
    let at = PAGES.iter().position(|p| p.0 == current).unwrap();
    let next = PAGES.get(at + 1).map_or(String::new(), |(file, title, _)| {
        format!("<p class=\"next\">Next: <a href=\"/{file}.html\">{}</a></p>", escape(title))
    });
    format!(
        "<div class=\"docs\"><details class=\"contents\" open><summary>Contents</summary>\
         <nav aria-label=\"Documentation\"><ul>{side}</ul></nav></details><main>{body}{next}</main></div>"
    )
}

fn examples(root: &Path) -> Vec<Example> {
    let index = fs::read_to_string(root.join("examples/index.txt")).unwrap();
    index
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let parts: Vec<&str> = l.split(" | ").collect();
            let [section, id, title, description] = parts[..] else { panic!("four parts expected: {l}") };
            Example {
                section: section.into(),
                id: id.into(),
                title: title.into(),
                description: description.into(),
                source: fs::read_to_string(root.join(format!("examples/{id}.muru"))).unwrap(),
            }
        })
        .collect()
}

fn sections(examples: &[Example]) -> Vec<(&str, Vec<&Example>)> {
    let mut out: Vec<(&str, Vec<&Example>)> = Vec::new();
    for e in examples {
        match out.last_mut() {
            Some((s, items)) if *s == e.section => items.push(e),
            _ => out.push((&e.section, vec![e])),
        }
    }
    out
}

fn card(e: &Example) -> String {
    let drawn = e.source.contains("import \"canvas.muru\"");
    let picture = if drawn {
        format!("<canvas data-example=\"{}\" width=\"240\" height=\"240\" aria-hidden=\"true\"></canvas>", e.id)
    } else {
        // The first lines that aren't comments say more than an empty frame.
        let code: Vec<&str> =
            e.source.lines().skip_while(|l| l.is_empty() || l.starts_with('#') || l.starts_with("import")).collect();
        format!("<pre aria-hidden=\"true\">{}</pre>", highlight(&code[..code.len().min(12)].join("\n")))
    };
    format!(
        "<li>{picture}<h3><a href=\"/#{}\">{}</a></h3><p>{}</p></li>",
        e.id,
        escape(&e.title),
        escape(&e.description)
    )
}

/// The HTML of a page, and its second-level headings.
fn markdown(text: &str) -> (String, Vec<(String, String)>) {
    let mut events = Vec::new();
    let mut contents = Vec::new();
    let mut parser = Parser::new_ext(text, Options::ENABLE_TABLES);
    while let Some(event) = parser.next() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let mut code = String::new();
                for e in parser.by_ref() {
                    match e {
                        Event::Text(t) => code += &t,
                        _ => break,
                    }
                }
                events.push(Event::Html(code_block(&info, code.trim_end()).into()));
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let inner: Vec<Event> =
                    parser.by_ref().take_while(|e| !matches!(e, Event::End(TagEnd::Heading(_)))).collect();
                let plain: String = inner
                    .iter()
                    .filter_map(|e| match e {
                        Event::Text(t) | Event::Code(t) => Some(t.as_ref()),
                        _ => None,
                    })
                    .collect();
                let mut body = String::new();
                html::push_html(&mut body, inner.into_iter());
                let id = slug(&plain);
                events.push(Event::Html(CowStr::from(match level {
                    HeadingLevel::H1 => format!("<h1 id=\"content\" tabindex=\"-1\">{body}</h1>"),
                    _ => format!("<{level} id=\"{id}\">{body} <a class=\"anchor\" href=\"#{id}\" aria-label=\"Link to {}\">#</a></{level}>", escape(&plain)),
                })));
                if level == HeadingLevel::H2 {
                    contents.push((id, escape(&plain)));
                }
            }
            // Wide tables scroll on their own.
            Event::Start(Tag::Table(a)) => {
                events.push(Event::Html("<div class=\"table\">".into()));
                events.push(Event::Start(Tag::Table(a)));
            }
            Event::End(TagEnd::Table) => {
                events.push(event);
                events.push(Event::Html("</div>".into()));
            }
            e => events.push(e),
        }
    }
    let mut out = String::new();
    html::push_html(&mut out, events.into_iter());
    (out, contents)
}

fn code_block(info: &str, code: &str) -> String {
    let (language, mark) = info.split_once(' ').unwrap_or((info, ""));
    if language != "muru" {
        return format!("<pre><code>{}</code></pre>", escape(code));
    }
    let shown = highlight(code);
    if mark == "part" {
        return format!("<pre><code>{shown}</code></pre>");
    }
    let open = format!("<a class=\"try\" href=\"/#code={}\">Open in playground</a>", base64(code));
    match mark.split_once("= ") {
        _ if mark == "live" => format!(
            "<figure class=\"live\"><pre><code>{shown}</code></pre><canvas width=\"320\" height=\"320\" data-live \
             role=\"img\" aria-label=\"The picture this program draws\"></canvas><figcaption>{open}</figcaption></figure>"
        ),
        Some(("prints ", value)) => format!(
            "<figure><pre><code>{shown}</code></pre><figcaption><span>It prints <code>{}</code></span>{open}</figcaption></figure>",
            escape(value)
        ),
        Some((_, value)) => format!(
            "<figure><pre><code>{shown}</code></pre><figcaption><span><code>main</code> is <code>{}</code></span>{open}</figcaption></figure>",
            escape(value)
        ),
        _ => format!("<figure><pre><code>{shown}</code></pre><figcaption>{open}</figcaption></figure>"),
    }
}

/// The libraries page, made from their source and from the list of built-in functions.
fn libraries(root: &Path) -> String {
    let mut out = String::from(
        "# Libraries\n\nThese come with Murulang, and are written in it. Import the ones you need at the top of a program:\n\n\
         ```muru = 1\nimport std/math\n\nmain = math.cos(0)\n```\n\n\
         Only the functions you use end up in your module. [Built-in functions](/reference.html#built-in-functions) such as `sqrt` need no import.\n\n\
         A `!` at the end of a name says that the function does something, such as reading a file. \
         [Effects](/reference.html#effects) explains the rules.\n",
    );
    for (name, source) in std_modules::ALL {
        out += &library(&format!("std/{name}"), name, source, &|_| None);
    }
    out += "\n## Built-in functions\n\nThese are always there. Those for numbers are mostly a single WebAssembly instruction.\n\n| Function | |\n|---|---|\n";
    for (name, params, doc) in BUILTIN_DOCS {
        out += &format!("| `{name}({params})` | {doc} |\n");
    }
    out += "\n## The playground's files\n\nThe examples in the [playground](/) import these files. They aren't a part of Murulang: they are programs in Murulang, made with the libraries above. Open one in the playground to read it, and copy it next to a program of your own to use it.\n";
    let folder = root.join("examples");
    let files = |name: &str| fs::read(folder.join(name)).ok();
    for name in ["canvas", "game", "color", "noise", "vec"] {
        let source = fs::read_to_string(folder.join(format!("{name}.muru"))).unwrap();
        out += &library(&format!("{name}.muru"), name, &source, &files);
    }
    out
}

/// A table of a library's functions.
fn library(file: &str, name: &str, source: &str, files: &dyn Fn(&str) -> Option<Vec<u8>>) -> String {
    let intro: Vec<&str> = source.lines().take_while(|l| l.starts_with('#')).map(|l| l[1..].trim()).collect();
    let mut out = format!("\n## {file}\n\n{}\n\n| | Type | |\n|---|---|---|\n", intro.join(" "));
    let import = if file.starts_with("std/") { format!("import {file}\n") } else { format!("import \"{file}\"\n") };
    let analysis = analyse(&import, &|n| if n == file { Some(source.as_bytes().to_vec()) } else { files(n) });
    let (_, module, mut exports) = analysis.modules.into_iter().next().expect("the library compiles");
    assert_eq!(module, file);
    exports.sort_by_key(|(n, _)| source.find(&format!("\nexport {n} :")));
    for (n, ty) in exports {
        let doc = murulang::analysis::export_doc(source, &n).unwrap_or_default().replace('\n', " ").replace('|', "\\|");
        // Lines may break after a hyphen, but not inside of an arrow.
        let ty = escape(&ty.to_string()).replace("-&gt;", "<span>-&gt;</span>");
        out += &format!("| `{name}.{n}` | <code>{ty}</code> | {doc} |\n");
    }
    out
}

fn slug(text: &str) -> String {
    let words: String =
        text.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    words.split_whitespace().collect::<Vec<_>>().join("-")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            c => out.push(c),
        }
    }
    out + "\""
}

/// The URL-safe kind, without padding.
fn base64(s: &str) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in s.as_bytes().chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}
