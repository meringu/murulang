//! Finds, reads and checks the modules that a program imports.

use crate::ast::{Program, Signature, TypeExpr};
use crate::check::{FnDef, Module, Source, World, check};
use crate::diag::Diag;
use crate::lower::{INTERNAL, flatten};
use crate::types::{FnTy, Ty};
use crate::{parser, std_modules, wasm};
use std::collections::{HashMap, HashSet};

pub type Files<'f> = &'f dyn Fn(&str) -> Option<Vec<u8>>;

pub struct Loader<'f> {
    files: Files<'f>,
    pub world: World,
    /// The modules read so far, by their path.
    pub done: HashMap<String, usize>,
    /// Those being read, to notice files that import each other.
    open: Vec<String>,
    pub sources: HashMap<String, String>,
    /// If set, the functions of libraries with other names are left out.
    wanted: Option<HashSet<&'static str>>,
}

impl<'f> Loader<'f> {
    pub fn new(files: Files<'f>) -> Self {
        let mut l = Loader {
            files,
            world: World::default(),
            done: HashMap::new(),
            open: Vec::new(),
            sources: HashMap::new(),
            wanted: None,
        };
        l.source("std/prelude", std_modules::PRELUDE.into()).unwrap_or_else(|e| panic!("{e}"));
        l
    }

    /// Leaves out what the program and the files that it imports don't mention of the libraries, which takes less time than
    /// checking it.
    pub fn trim(&mut self, program: &str) {
        let mut files = vec![(String::new(), program.to_string())];
        let mut at = 0;
        while at < files.len() {
            let (from, source) = files[at].clone();
            for line in source.lines().filter(|l| l.starts_with("import \"")) {
                let path = beside(&from, line["import \"".len()..].split('"').next().unwrap_or(""));
                if files.iter().all(|f| f.0 != path)
                    && let Some(text) = (self.files)(&path).and_then(|b| String::from_utf8(b).ok())
                {
                    files.push((path, text));
                }
            }
            at += 1;
        }
        let sources: Vec<&str> = files.iter().map(|f| f.1.as_str()).collect();
        self.wanted = Some(std_modules::wanted(&sources));
    }

    /// The modules a program imports, by the names it gives them. Those that fail are left out.
    pub fn imports(&mut self, program: &Program, from: &str) -> (Vec<(String, usize)>, Vec<Diag>) {
        let mut errors = Vec::new();
        let mut out: Vec<(String, usize)> = Vec::new();
        for i in &program.imports {
            if out.iter().any(|m| m.0 == i.name) {
                errors.push(Diag::error(i.span, format!("another import is already called `{}`", i.name)));
                continue;
            }
            match self.module(&i.file, from) {
                Ok(m) => out.push((i.name.clone(), m)),
                Err(message) if message.is_empty() => {
                    let d = Diag::error(i.span, format!("can't find the module `{}`", i.file));
                    let names: Vec<String> = std_modules::ALL.iter().map(|m| format!("`std/{}`", m.0)).collect();
                    errors.push(if i.file.starts_with("std/") {
                        d.help(format!("the libraries that come with Murulang are {}", names.join(", ")))
                    } else {
                        d.help("a file is looked for from the folder of the one that imports it")
                    });
                }
                Err(message) => errors.push(Diag::error(i.span, message)),
            }
        }
        if !from.starts_with("std/") {
            for h in program.hosts.iter().filter(|h| h.module == INTERNAL) {
                errors.push(Diag::error(
                    h.span,
                    format!("only the libraries that come with Murulang can use \"{INTERNAL}\""),
                ));
            }
        }
        (out, errors)
    }

    /// An empty error says that there is no such module.
    pub fn module(&mut self, file: &str, from: &str) -> Result<usize, String> {
        let path = if file.starts_with("std/") { file.to_string() } else { beside(from, file) };
        if let Some(&m) = self.done.get(&path) {
            return Ok(m);
        }
        if self.open.contains(&path) {
            return Err(format!("`{file}` imports this file again, so neither can come first"));
        }
        let library = match from.starts_with("std/") {
            true => std_modules::internal(&path),
            false => std_modules::source(&path),
        };
        if let Some(source) = library {
            let source = match &self.wanted {
                Some(wanted) => std_modules::only(source, wanted),
                None => source.into(),
            };
            return self.source(&path, source);
        }
        let bytes = if path.starts_with("std/") { None } else { (self.files)(&path) };
        let bytes = bytes.ok_or_else(String::new)?;
        if bytes.starts_with(b"\0asm") || path.ends_with(".wasm") {
            return self.compiled(&path, &bytes).map_err(|e| format!("can't import `{file}`: {e}"));
        }
        let source = String::from_utf8(bytes).map_err(|_| format!("`{file}` isn't a text file"))?;
        self.source(&path, source)
    }

    fn source(&mut self, path: &str, source: String) -> Result<usize, String> {
        let say = |errors: Vec<Diag>| {
            let d = &errors[0];
            let line = source[..d.span.start.min(source.len())].matches('\n').count() + 1;
            format!("`{path}` has an error in line {line}: {}", d.message)
        };
        let program = parser::parse(&source).map_err(say)?;
        self.open.push(path.to_string());
        let (imports, errors) = self.imports(&program, path);
        self.open.pop();
        if !errors.is_empty() {
            return Err(say(errors));
        }
        let (result, _) = check(&program, path, &mut self.world, &imports, false);
        let (module, _) = result.map_err(say)?;
        self.done.insert(path.to_string(), module);
        self.sources.insert(path.to_string(), source);
        Ok(module)
    }

    fn compiled(&mut self, path: &str, bytes: &[u8]) -> Result<usize, String> {
        let compiled = wasm::Module::decode(bytes)?;
        let mut module = Module { file: path.to_string(), ..Module::default() };
        let (index, linked) = (self.world.modules.len(), self.world.linked.len());
        for (name, ty) in interface(&compiled)? {
            module.exports.insert(name.clone(), self.world.fns.len());
            let source = Source::Linked { module: linked, name: name.clone() };
            self.world.fns.push(FnDef { name, module: index, ty, exported: false, source });
        }
        self.world.modules.push(module);
        self.world.linked.push(compiled);
        self.done.insert(path.to_string(), index);
        Ok(index)
    }
}

/// The path of `file` when `from` names it.
fn beside(from: &str, file: &str) -> String {
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for p in file.split('/') {
        match p {
            "." => {}
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// The exports of a compiled module, with their types.
pub fn interface(module: &wasm::Module) -> Result<Vec<(String, FnTy)>, String> {
    let bad = || "its list of types is damaged".to_string();
    let line = |line: &str| {
        let (name, sig) = line.split_once(" : ")?;
        let ty = plain_signature(&parser::parse_signature(sig)?)?;
        let func = module.funcs.iter().find(|f| f.export.as_deref() == Some(name))?;
        let params: Vec<_> = ty.params.iter().flatten().flat_map(flatten).collect();
        (func.params == params && func.results == flatten(&ty.result)).then_some((name.to_string(), ty))
    };
    module.interface.lines().map(|l| line(l).ok_or_else(bad)).collect()
}

fn plain_signature(sig: &Signature) -> Option<FnTy> {
    let params = match &sig.params {
        Some(p) => Some(p.iter().map(plain_type).collect::<Option<Vec<_>>>()?),
        None => None,
    };
    Some(FnTy { params, result: plain_type(&sig.result)?, effect: false })
}

fn plain_type(t: &TypeExpr) -> Option<Ty> {
    match t {
        TypeExpr::Name { module: None, name, args, .. } if args.is_empty() => {
            Ty::from_name(name).filter(|t| *t != Ty::Bytes)
        }
        TypeExpr::Tuple(parts) if parts.len() == 1 => plain_type(&parts[0]),
        TypeExpr::Tuple(parts) => Some(Ty::Tuple(parts.iter().map(plain_type).collect::<Option<_>>()?)),
        _ => None,
    }
}

/// Whether the type is made of numbers and bools only.
pub fn plain(t: &Ty) -> bool {
    match t {
        Ty::Tuple(parts) => parts.iter().all(plain),
        t => matches!(t, Ty::I32 | Ty::I64 | Ty::F32 | Ty::F64 | Ty::Bool),
    }
}
