// apn --lsp: a language server over standard input and output.
// It publishes each open document's diagnostics (lint.rs), colors it
// (highlight.rs), outlines its top-level definitions, completes names (the
// built-ins, the document's words, the standard library's exports with the
// import they need) and describes a built-in or a definition on hover. Top
// level only: no guesses about dynamic imports or lexical references.

use crate::ast::{Clause, Expr, Pattern, TopLevel};
use crate::json::{quote, Json};
use crate::lint::{position, range};
use std::collections::HashMap;
use std::io::{Read, Write};

// The standard natives each standard module exports, by module.
const NATIVE_EXPORTS: &[(&str, &[&str])] = &[
    ("ffi", &["withLibrary", "allocate", "peek", "poke", "offset", "nullPointer"]),
    ("io", &["withFile", "readFile", "readStdin", "getArgs"]),
    ("function", &["bracket", "do"]),
    ("text", &["upper", "lower"]),
    ("json", &["prettyJson"]),
    ("random", &["entropy"]),
    ("time", &["currentTime", "zoneOffset"]),
    ("p5", &["p5Object", "p5SketchType"]),
];
// Natives that to and from spell now: not offered.
const RETIRED_NATIVES: &[&str] = &["chars", "fromChars", "toJson", "fromJson"];
// Standard modules whose names repeat other modules' (decode.int and
// random.int): a program using both imports one qualified, so they offer no
// "add import" names.
const QUALIFIED_MODULES: &[&str] = &["random", "decode", "svg", "parser"];
const DESCRIBED: &[(&str, &str)] = &[
    ("debug", "debug value — action printing the value as code: a list's items as written ([1 + 1]), any other value as source writes it (strings quoted), highlighted on a terminal; yields []. step n code descends into code."),
    ("reduce", "reduce list — the list's values alone, without its code."),
    ("intrinsics", "intrinsics — the record of functions APN cannot define (the prelude binds (+) to intrinsics.add)."),
];
const DESCRIBED_AFTER_TYPES: &[(&str, &str)] = &[
    ("print", "print value — action printing the value and a newline; yields []."),
    ("repl", "repl — action starting a REPL session on the names visible where it runs; what the session binds stays in it. Yields [] when the session ends (:quit or end of input)."),
    ("emit", "emit value — action printing the value without a newline; yields []."),
    ("set", "set cell value — action replacing a Mutable cell's contents; yields []."),
    ("IO", "IO T — the type of actions yielding T; IO [] action checks an action (return x makes one)."),
    ("map", "map f m — m with f applied to what it holds: an action, a list, or a type with an instance."),
    ("to", "to T x — x written as a T: to String, to JSON; another type converts as ascription does (x : T). A method: define to T = ... for your types."),
    ("from", "from T x — a T read back: from String parses, from JSON decodes. A method: define from T = ... for your types."),
    ("JSON", "JSON — JSON text, a named String: to JSON x encodes, from JSON text decodes."),
    ("Z", "Z — the natural number zero, UInt 0; the pattern Z matches 0."),
    ("S", "S n — the natural number after n (n + 1, a UInt); the pattern S k matches 1 and up, binding k to one less."),
    ("Lambda", "Lambda [p] [e] — the function p -> e; the pattern Lambda p b matches a function of one clause, binding its pattern and body as code."),
    ("return", "return x — x in the monad the context decides (an annotation, a >>=, or IO when run)."),
    ("sequence", "sequence actions — action running each, yielding the list of results."),
    ("mapM", "mapM f xs — sequence (map f xs)."),
    ("when", "when condition action — run the action when the condition is True."),
    ("unless", "unless condition action — run the action when the condition is False."),
    ("loop", "loop action — run the action forever."),
    ("while", "while [condition] action — run the code again before each pass, and the action while the condition holds."),
    ("for", "for [start, condition, step] action — start, then the action and the step while the condition holds."),
    ("guard", "guard condition — return [] when the condition holds, else throw \"guard failed\": a False guard stops a do-block."),
    ("empty", "empty — throw \"empty\": the monad's value holding nothing."),
    ("throw", "throw e — the monad's failure, decided by the context: [] in a list, None in an Option, Err e in a Result, a failing action in IO."),
    ("do", "do statements — the block with those statements: do [a, b] is { a; b }; do [] is {}."),
    ("~", "value ~ [alternatives] — the most specific unary pattern function that fits, as among clauses."),
    ("assert", "assert c x — x once c holds, as Haskell's; a failure is where the call is."),
    ("bracket", "bracket acquire release use — action; finishes returned data before cleanup, even on failure (function)."),
    ("withFile", "withFile path use — action scoping a UTF-8 file reader; the callback receives the action file.read (io)."),
];

// An ordered map that keeps a key's first place when its value is replaced,
// as JavaScript's Map does.
#[derive(Default, Clone)]
pub struct Ordered<V> {
    keys: Vec<String>,
    values: HashMap<String, V>,
}
impl<V: Clone> Ordered<V> {
    fn set(&mut self, k: &str, v: V) {
        if !self.values.contains_key(k) {
            self.keys.push(k.to_string());
        }
        self.values.insert(k.to_string(), v);
    }
    pub fn get(&self, k: &str) -> Option<&V> {
        self.values.get(k)
    }
    fn has(&self, k: &str) -> bool {
        self.values.contains_key(k)
    }
    fn entries(&self) -> Vec<(String, V)> {
        self.keys.iter().map(|k| (k.clone(), self.values[k].clone())).collect()
    }
}

// Each built-in's description.
fn builtins() -> Ordered<String> {
    let mut out = Ordered::default();
    let natives = crate::numbers::NUMBER_NATIVES.iter().chain(crate::engine::NATIVES);
    for (name, arity) in natives {
        if name.starts_with("intrinsics.") || name.starts_with('$') {
            continue;
        }
        out.set(name, format!("Built-in function; {arity} argument{}.", if *arity == 1 { "" } else { "s" }));
    }
    for (name, detail) in DESCRIBED {
        out.set(name, detail.to_string());
    }
    for name in crate::engine::TYPE_NAMES.iter().chain(&["Vect", "List"]) {
        out.set(name, "Built-in type constructor.".into());
    }
    for (name, detail) in DESCRIBED_AFTER_TYPES {
        out.set(name, detail.to_string());
    }
    out
}
fn native_module(name: &str) -> Option<&'static str> {
    NATIVE_EXPORTS.iter().find(|(_, names)| names.contains(&name)).map(|(m, _)| *m)
}

// The type names a clause's patterns name, and its result's.
fn clause_type_names(clause: &Clause) -> (Vec<String>, Option<String>) {
    fn head(e: &Expr) -> Option<String> {
        let mut e = e;
        while let Expr::App { f, .. } = e {
            e = f;
        }
        match e {
            Expr::Var(n) if n.starts_with(|c: char| c.is_ascii_uppercase()) => Some(n.to_string()),
            _ => None,
        }
    }
    fn walk(p: &Pattern, out: &mut Vec<String>) {
        match p {
            Pattern::Constr { tag, args, .. } => {
                out.push(tag.to_string());
                args.iter().for_each(|a| walk(a, out));
            }
            Pattern::List(v) => {
                out.push("List".into());
                v.iter().for_each(|a| walk(a, out));
            }
            Pattern::Cons { head, tail, op } => {
                out.push(op.as_ref().filter(|o| &***o != "::").map_or("List".to_string(), |o| o.to_string()));
                walk(head, out);
                walk(tail, out);
            }
            Pattern::As { left, right } => {
                walk(left, out);
                walk(right, out);
            }
            Pattern::TypeBind { value, .. } => walk(value, out),
            Pattern::Schema { type_, value, .. } => {
                if let Some(n) = head(type_) {
                    out.push(n);
                }
                walk(value, out);
            }
            _ => {}
        }
    }
    let mut params = vec![];
    clause.params.iter().for_each(|p| walk(p, &mut params));
    (params, head(&clause.body))
}

// The standard library's exports by name, with the modules defining each:
// top-level names not starting with _, and each module's natives. The
// prelude needs no import.
pub fn standard_exports() -> Ordered<Vec<String>> {
    let mut index: Ordered<Vec<String>> = Ordered::default();
    let mut add = |name: &str, module: &str| {
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return;
        }
        let module = format!("std/{module}");
        let mut modules = index.get(name).cloned().unwrap_or_default();
        if !modules.contains(&module) {
            modules.push(module);
        }
        index.set(name, modules);
    };
    for (module, names) in NATIVE_EXPORTS {
        for name in *names {
            add(name, module);
        }
    }
    let dir = crate::files::Files::default().std_dir();
    let mut files: Vec<String> = std::fs::read_dir(&dir).map(|r| r.filter_map(|e| e.ok()).filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".apn")).collect()).unwrap_or_default();
    files.sort();
    let mut prelude: Vec<String> = crate::engine::METHODS.iter().map(|(_, n)| n.to_string()).chain(["to".to_string(), "from".to_string()]).collect();
    if let Ok(program) = crate::parser::parse(&std::fs::read_to_string(dir.join("../prelude.apn")).unwrap_or_default()) {
        prelude.extend(program.statements.iter().filter_map(|s| match s {
            TopLevel::Def { name, .. } => Some(name.to_string()),
            _ => None,
        }));
    }
    for file in files {
        let module = file.trim_end_matches(".apn");
        if ["prelude", "do"].contains(&module) || QUALIFIED_MODULES.contains(&module) {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(dir.join(&file)) else { continue };
        let recording = crate::ast::RECORDING.with(|r| r.replace(false));
        let parsed = crate::parser::parse(&source);
        crate::ast::RECORDING.with(|r| r.set(recording));
        let Ok(program) = parsed else { continue };
        let Some(TopLevel::Expr(last)) = program.statements.last() else { continue };
        let Expr::Record { items: Some(items), .. } = &**last else { continue };
        // (A definition for the module's own types extends the function it is
        // named after, defining no name: map f (Some x) = ....)
        let mut declared: Vec<String> = vec![];
        for item in items {
            if let Expr::TypeDef(d) = &**item {
                declared.push(d.name.to_string());
                declared.extend(d.variants.iter().map(|v| v.tag.to_string()));
            }
        }
        for item in items {
            match &**item {
                Expr::StmDef { name, clauses, .. } => {
                    let for_types = clauses.iter().any(|c| {
                        let (params, result) = clause_type_names(c);
                        params.iter().any(|p| declared.contains(p)) || result.is_some_and(|r| declared.contains(&r))
                    });
                    if !(prelude.iter().any(|p| **p == **name) && for_types) {
                        add(name, module);
                    }
                }
                Expr::TypeDef(d) => {
                    add(&d.name, module);
                    for v in &d.variants {
                        add(&v.tag, module);
                    }
                }
                _ => {}
            }
        }
    }
    index
}

struct Symbol {
    name: String,
    kind: u8,
    start: (usize, usize),
    end: (usize, usize),
    selection_end: (usize, usize),
    detail: String,
}
// The top-level outline: the definitions a line starts.
fn symbols(text: &str) -> Vec<Symbol> {
    let Ok(program) = crate::parser::parse(text) else { return vec![] };
    let mut names: Ordered<u8> = Ordered::default();
    for item in &program.statements {
        match item {
            TopLevel::Def { name, clauses } => names.set(name, if clauses.first().is_some_and(|c| !c.params.is_empty()) { 12 } else { 13 }),
            TopLevel::PatDef { pattern: Pattern::Var(name), eager: true, .. } => names.set(name, 13),
            TopLevel::Type(d) => names.set(&d.name, 10),
            _ => {}
        }
    }
    let src: Vec<char> = text.chars().collect();
    let mut out = vec![];
    let mut offset = 0;
    for line in text.split('\n') {
        let name: String = line.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '\'').collect();
        let starts = line.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        if starts && names.has(&name) {
            let Ok(tokens) = crate::lexer::lex_source(line) else { return vec![] };
            if tokens.iter().any(|t| t.is_sym("=") || t.is_sym("<-")) {
                let length = line.chars().count();
                out.push(Symbol {
                    kind: *names.get(&name).unwrap(),
                    detail: line.trim().to_string(),
                    start: position(&src, offset),
                    end: position(&src, offset + length),
                    selection_end: position(&src, offset + name.chars().count()),
                    name,
                });
            }
        }
        offset += line.chars().count() + 1;
    }
    out
}

// The standard modules a document opens: its [..] = std.x and
// [..] = std.[x,y] lines, as the paths that import them, with where their
// names stand.
struct Opened {
    line: usize,
    start: usize,
    end: usize,
    modules: Vec<String>,
}
fn imports_of(text: &str) -> Vec<Opened> {
    let mut found = vec![];
    for (n, line) in text.split('\n').enumerate() {
        let indent = line.len() - line.trim_start().len();
        let Some(rest) = line[indent..].strip_prefix("[..] = std.") else { continue };
        let before = indent + "[..] = std.".len();
        let target_len = if rest.starts_with('[') {
            match rest.find(']') {
                Some(close) if rest[1..close].chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == ',') => close + 1,
                _ => continue,
            }
        } else {
            rest.chars().take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_').count()
        };
        let tail = rest[target_len..].trim_start();
        if target_len == 0 || !(tail.is_empty() || tail.starts_with('#')) {
            continue;
        }
        let target = &rest[..target_len];
        let names: Vec<&str> = if target.starts_with('[') { target[1..target.len() - 1].split(',').filter(|s| !s.is_empty()).collect() } else { vec![target] };
        found.push(Opened { line: n, start: before, end: before + target_len, modules: names.iter().map(|m| format!("std/{m}")).collect() });
    }
    found
}
// The edit opening a module (std/name): its name joins the first [..] = std.
// line; else [..] = std.name follows the line binding std; else both lines
// start the document, a blank line apart from what follows.
fn import_edit(text: &str, module: &str) -> String {
    let name = module.trim_start_matches("std/");
    let at = |line: usize, start: usize, end: usize| range((line, start), (line, end));
    let edit = |r: String, t: String| format!("{{\"range\":{r},\"newText\":{}}}", quote(&t));
    if let Some(first) = imports_of(text).into_iter().next() {
        let names: Vec<&str> = first.modules.iter().map(|m| m.trim_start_matches("std/")).chain([name]).collect();
        return edit(at(first.line, first.start, first.end), format!("[{}]", names.join(",")));
    }
    let std = text.split('\n').position(|line| {
        let l = line.strip_prefix("std <- import \"std\"").map(str::trim_start);
        l.is_some_and(|rest| rest.is_empty() || rest.starts_with('#'))
    });
    if let Some(n) = std {
        return edit(at(n + 1, 0, 0), format!("[..] = std.{name}\n"));
    }
    let first_blank = text.split('\n').next().is_none_or(|l| l.trim().is_empty());
    edit(at(0, 0, 0), format!("std <- import \"std\"\n[..] = std.{name}\n{}", if first_blank { "" } else { "\n" }))
}

// A file URI's folder, where its imports resolve; "." for any other document.
fn folder_of(uri: &str) -> std::path::PathBuf {
    let Some(rest) = uri.strip_prefix("file://") else { return ".".into() };
    let path = &rest[rest.find('/').unwrap_or(0)..];
    std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_else(|| ".".into())
}

#[derive(Default)]
pub struct Server {
    type_checking: bool,
    documents: HashMap<String, (String, f64)>,
    initialized: bool,
    shutdown: bool,
    pub exit_code: Option<i32>,
}
impl Server {
    pub fn handle(&mut self, message: &Json) -> Vec<String> {
        let mut out = vec![];
        let id = message.get("id").map(Json::text);
        let id_field = id.as_ref().map(|i| format!(",\"id\":{i}")).unwrap_or_default();
        let reply = |out: &mut Vec<String>, result: String| out.push(format!("{{\"jsonrpc\":\"2.0\"{id_field},\"result\":{result}}}"));
        let error = |out: &mut Vec<String>, code: i32, text: &str| out.push(format!("{{\"jsonrpc\":\"2.0\"{id_field},\"error\":{{\"code\":{code},\"message\":{}}}}}", quote(text)));
        let p = message.get("params").cloned().unwrap_or(Json::Null);
        let method = message.get("method").and_then(Json::str).unwrap_or("");
        let uri = p.get("textDocument").and_then(|d| d.get("uri")).and_then(Json::str).unwrap_or("").to_string();
        if method == "exit" {
            self.exit_code = Some(if self.shutdown { 0 } else { 1 });
            return out;
        }
        if method == "initialize" && !self.initialized {
            self.initialized = true;
            self.type_checking = p.get("initializationOptions").and_then(|o| o.get("typeChecking")) == Some(&Json::Bool(true));
            let legend = crate::highlight::TOKEN_TYPES.iter().map(|t| quote(t)).collect::<Vec<_>>().join(",");
            reply(&mut out, format!("{{\"capabilities\":{{\"positionEncoding\":\"utf-16\",\"textDocumentSync\":{{\"openClose\":true,\"change\":1}},\"semanticTokensProvider\":{{\"legend\":{{\"tokenTypes\":[{legend}],\"tokenModifiers\":[]}},\"full\":true}},\"completionProvider\":{{}},\"hoverProvider\":true,\"documentSymbolProvider\":true}},\"serverInfo\":{{\"name\":\"apn\",\"version\":\"0.1.0\"}}}}"));
            return out;
        }
        if !self.initialized || self.shutdown {
            if id.is_some() {
                if self.shutdown { error(&mut out, -32600, "Server shut down") } else { error(&mut out, -32002, "Server not initialized") }
            }
            return out;
        }
        let publish = |out: &mut Vec<String>, server: &Server, uri: &str| {
            let (version, diagnostics) = match server.documents.get(uri) {
                Some((text, version)) => {
                    let found = crate::lint::lint(text, server.type_checking, &folder_of(uri));
                    (format!(",\"version\":{}", crate::numbers::js_number(*version)), found.iter().map(crate::lint::Diagnostic::json).collect::<Vec<_>>().join(","))
                }
                None => (String::new(), String::new()),
            };
            out.push(format!("{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{{\"uri\":{}{version},\"diagnostics\":[{diagnostics}]}}}}", quote(uri)));
        };
        let text = self.documents.get(&uri).map(|(t, _)| t.clone()).unwrap_or_default();
        match method {
            "shutdown" => {
                self.shutdown = true;
                reply(&mut out, "null".into());
            }
            "textDocument/didOpen" => {
                let d = p.get("textDocument").cloned().unwrap_or(Json::Null);
                let body = d.get("text").and_then(Json::str).unwrap_or("").to_string();
                let version = d.get("version").and_then(Json::num).unwrap_or(0.0);
                self.documents.insert(uri.clone(), (body, version));
                publish(&mut out, self, &uri);
            }
            "textDocument/didChange" => {
                let version = p.get("textDocument").and_then(|d| d.get("version")).and_then(Json::num).unwrap_or(0.0);
                let Some((old, old_version)) = self.documents.get(&uri).cloned() else { return out };
                if version <= old_version {
                    return out;
                }
                // (Full synchronization is advertised: a ranged change is never read as the whole file.)
                let Some(Json::Arr(changes)) = p.get("contentChanges") else { return out };
                if changes.iter().any(|c| c.get("range").is_some()) {
                    return out;
                }
                let body = changes.last().and_then(|c| c.get("text")).and_then(Json::str).map(str::to_string).unwrap_or(old);
                self.documents.insert(uri.clone(), (body, version));
                publish(&mut out, self, &uri);
            }
            "textDocument/didClose" => {
                self.documents.remove(&uri);
                publish(&mut out, self, &uri);
            }
            "textDocument/semanticTokens/full" => {
                let (mut line, mut start) = (0, 0);
                let mut data = vec![];
                // (An editor counts a line in UTF-16 units.)
                let lines: Vec<Vec<char>> = text.split('\n').map(|l| l.chars().collect()).collect();
                let units = |line: usize, from: usize, length: usize| lines[line].iter().skip(from).take(length).map(|c| c.len_utf16()).sum::<usize>();
                for token in crate::highlight::tokens(&text, &mut vec![0]) {
                    let kind = crate::highlight::TOKEN_TYPES.iter().position(|k| *k == token.kind).unwrap_or(0);
                    let (from, length) = (units(token.line, 0, token.start), units(token.line, token.start, token.length));
                    data.extend([token.line - line, if token.line == line { from - start } else { from }, length, kind, 0]);
                    line = token.line;
                    start = from;
                }
                reply(&mut out, format!("{{\"data\":[{}]}}", data.iter().map(usize::to_string).collect::<Vec<_>>().join(",")));
            }
            "textDocument/documentSymbol" => {
                let shown: Vec<String> = symbols(&text).iter().map(|s| format!("{{\"name\":{},\"kind\":{},\"detail\":{},\"range\":{},\"selectionRange\":{}}}", quote(&s.name), s.kind, quote(&s.detail), range(s.start, s.end), range(s.start, s.selection_end))).collect();
                reply(&mut out, format!("[{}]", shown.join(",")));
            }
            "textDocument/completion" => reply(&mut out, completion(&text)),
            "textDocument/hover" => {
                let line_no = p.get("position").and_then(|x| x.get("line")).and_then(Json::num).unwrap_or(0.0) as usize;
                let column = p.get("position").and_then(|x| x.get("character")).and_then(Json::num).unwrap_or(0.0) as usize;
                let line: Vec<u16> = text.split('\n').nth(line_no).unwrap_or("").encode_utf16().collect();
                let word = word_at(&line, column);
                let definitions: Vec<String> = symbols(&text).into_iter().filter(|s| Some(&s.name) == word.as_ref()).map(|s| s.detail).collect();
                let detail = if !definitions.is_empty() {
                    Some(format!("Top-level declarations in this document:\n{}", definitions.join("\n")))
                } else {
                    word.and_then(|w| builtins().get(&w).cloned())
                };
                reply(&mut out, match detail {
                    Some(d) => format!("{{\"contents\":{{\"kind\":\"plaintext\",\"value\":{}}}}}", quote(&d)),
                    None => "null".into(),
                });
            }
            other => {
                if id.is_some() {
                    error(&mut out, -32601, &format!("Method not found: {other}"));
                }
            }
        }
        out
    }
}
// The name under a UTF-16 column.
fn word_at(line: &[u16], column: usize) -> Option<String> {
    let word = |c: u16| c < 128 && ((c as u8).is_ascii_alphanumeric() || c == b'_' as u16 || c == b'\'' as u16);
    let starts = |c: u16| c < 128 && ((c as u8).is_ascii_alphabetic() || c == b'_' as u16);
    let mut i = 0;
    while i < line.len() {
        if starts(line[i]) {
            let s = i;
            while i < line.len() && word(line[i]) {
                i += 1;
            }
            if s <= column && column < i {
                return Some(String::from_utf16_lossy(&line[s..i]));
            }
        } else {
            i += 1;
        }
    }
    None
}
fn completion(text: &str) -> String {
    let builtins = builtins();
    // (kind, detail, documentation, import edit)
    let mut entries: Ordered<(u8, String, Option<String>, Option<String>)> = Ordered::default();
    // (Natives a standard module exports come with their module, below.)
    for (label, detail) in builtins.entries() {
        if native_module(&label).is_none() && !RETIRED_NATIVES.contains(&label.as_str()) {
            entries.set(&label, (3, detail, None, None));
        }
    }
    for word in crate::lexer::KEYWORDS {
        entries.set(word, (14, "APN keyword".into(), None, None));
    }
    // Lexical suggestions, including local parameters; not a claim of scope resolution.
    if let Ok(tokens) = crate::lexer::lex_source(text) {
        for t in tokens {
            if let crate::lexer::Tok::Ident { name, .. } = &t.tok {
                if !entries.has(name) {
                    entries.set(name, (6, "Identifier in this document".into(), None, None));
                }
            }
        }
    }
    // The standard library's names: accepting one not imported yet adds its
    // module to the document's imports.
    let imported: Vec<String> = imports_of(text).into_iter().flat_map(|i| i.modules).collect();
    let defined: Vec<String> = symbols(text).into_iter().map(|s| s.name).collect();
    for (name, modules) in standard_exports().entries() {
        if defined.contains(&name) || entries.get(&name).is_some_and(|e| e.0 != 6) {
            continue;
        }
        let kind = if name.starts_with(|c: char| c.is_ascii_uppercase()) { 4 } else { 3 };
        let have = modules.iter().find(|m| imported.contains(m));
        let from = have.unwrap_or(&modules[0]).replacen('/', ".", 1);
        let edit = if have.is_none() { Some(import_edit(text, &modules[0])) } else { None };
        entries.set(&name, (kind, format!("From {from}"), builtins.get(&name).cloned(), edit));
    }
    let items: Vec<String> = entries.entries().into_iter().map(|(label, (kind, detail, documentation, edit))| {
        let mut item = format!("{{\"label\":{},\"detail\":{},\"kind\":{kind}", quote(&label), quote(&detail));
        if let Some(d) = documentation {
            item += &format!(",\"documentation\":{}", quote(&d));
        }
        if let Some(e) = edit {
            item += &format!(",\"additionalTextEdits\":[{e}]");
        }
        item + "}"
    }).collect();
    format!("{{\"isIncomplete\":false,\"items\":[{}]}}", items.join(","))
}

// Messages framed by Content-Length headers.
#[derive(Default)]
pub struct Reader {
    buffer: Vec<u8>,
}
impl Reader {
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Json>, String> {
        self.buffer.extend_from_slice(chunk);
        let mut messages = vec![];
        loop {
            let Some(end) = self.buffer.windows(4).position(|w| w == b"\r\n\r\n") else {
                if self.buffer.len() > 8192 {
                    return Err("LSP header too large".into());
                }
                break;
            };
            let header = String::from_utf8_lossy(&self.buffer[..end]).to_string();
            let length = header.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok()).flatten()
            }).ok_or("Missing Content-Length")?;
            if length > 16 * 1024 * 1024 {
                return Err("LSP message too large".into());
            }
            if self.buffer.len() < end + 4 + length {
                break;
            }
            let body = String::from_utf8_lossy(&self.buffer[end + 4..end + 4 + length]).to_string();
            messages.push(crate::json::parse(&body)?);
            self.buffer.drain(..end + 4 + length);
        }
        Ok(messages)
    }
}

pub fn main() -> i32 {
    let mut server = Server::default();
    let mut reader = Reader::default();
    let mut stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut buffer = [0u8; 8192];
    loop {
        let n = match stdin.read(&mut buffer) {
            Ok(0) | Err(_) => return if server.shutdown { 0 } else { 1 },
            Ok(n) => n,
        };
        let messages = match reader.push(&buffer[..n]) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("runtime error: {e}");
                return 1;
            }
        };
        for message in messages {
            for response in server.handle(&message) {
                let _ = write!(stdout, "Content-Length: {}\r\n\r\n{response}", response.len());
                let _ = stdout.flush();
            }
            if let Some(code) = server.exit_code {
                return code;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn message(text: &str) -> Json {
        crate::json::parse(text).unwrap()
    }
    // What the server answers, each answer read back.
    fn send(server: &mut Server, text: &str) -> Vec<Json> {
        server.handle(&message(text)).iter().map(|a| crate::json::parse(a).unwrap()).collect()
    }
    fn initialized() -> Server {
        let mut server = Server::default();
        send(&mut server, r#"{"id":1,"method":"initialize","params":{}}"#);
        server
    }
    fn open(server: &mut Server, uri: &str, text: &str) -> Vec<Json> {
        send(server, &format!(r#"{{"method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{uri}","version":1,"text":{}}}}}}}"#, quote(text)))
    }
    fn diagnostics(answer: &Json) -> usize {
        answer.get("params").and_then(|p| p.get("diagnostics")).map(|d| d.arr().len()).unwrap_or(0)
    }

    // Colors are placed in UTF-16 units, in a source still being written.
    #[test]
    fn semantic_tokens_count_utf16_units() {
        let mut server = initialized();
        let mut colors = |text: &str| {
            open(&mut server, "file:///tmp/colors.apn", text);
            let answers = send(&mut server, r#"{"id":2,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":"file:///tmp/colors.apn"}}}"#);
            answers[0].get("result").and_then(|r| r.get("data")).unwrap().text()
        };
        let kind = |k: &str| crate::highlight::TOKEN_TYPES.iter().position(|t| *t == k).unwrap();
        let (p, s) = (kind("punctuation"), kind("string"));
        assert_eq!(colors("[\"😀\nhello"), format!("[0,0,1,{p},0,0,1,3,{s},0,1,0,5,{s},0]"));
        assert_eq!(colors("[\"😀\"]"), format!("[0,0,1,{p},0,0,1,4,{s},0,0,4,1,{p},0]"));
    }

    // Diagnostics follow open, change and close, and stale versions are ignored.
    #[test]
    fn diagnostics_follow_the_document() {
        let mut server = initialized();
        let uri = "file:///tmp/a.apn";
        assert_eq!(diagnostics(&open(&mut server, uri, "x =")[0]), 1);
        let change = send(&mut server, r#"{"method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///tmp/a.apn","version":2},"contentChanges":[{"text":"x = 1"}]}}"#);
        assert_eq!(diagnostics(&change[0]), 0);
        assert_eq!(change[0].get("params").and_then(|p| p.get("version")).and_then(Json::num), Some(2.0));
        assert!(send(&mut server, r#"{"method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///tmp/a.apn","version":1},"contentChanges":[{"text":"x ="}]}}"#).is_empty());
        let close = send(&mut server, r#"{"method":"textDocument/didClose","params":{"textDocument":{"uri":"file:///tmp/a.apn"}}}"#);
        assert_eq!(diagnostics(&close[0]), 0);
        assert!(server.documents.is_empty());
    }
    // Completion, hover, the outline and the lifecycle.
    #[test]
    fn completion_hover_outline_lifecycle() {
        let mut server = initialized();
        let uri = "file:///tmp/a.apn";
        open(&mut server, uri, "double x = x * 2");
        let request = |server: &mut Server, method: &str| send(server, &format!(r#"{{"id":2,"method":"{method}","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":0,"character":2}}}}}}"#)).remove(0);
        let completion = request(&mut server, "textDocument/completion");
        let labels: Vec<String> = completion.get("result").and_then(|r| r.get("items")).map(|i| i.arr().iter().filter_map(|x| x.get("label").and_then(Json::str).map(str::to_string)).collect()).unwrap_or_default();
        for name in ["double", "x", "print", "Int"] {
            assert!(labels.iter().any(|l| l == name), "missing {name}");
        }
        let hover = request(&mut server, "textDocument/hover");
        assert_eq!(hover.get("result").and_then(|r| r.get("contents")).and_then(|c| c.get("value")).and_then(Json::str), Some("Top-level declarations in this document:\ndouble x = x * 2"));
        let outline = request(&mut server, "textDocument/documentSymbol");
        assert_eq!(outline.get("result").map(|r| r.arr()[0].get("name").and_then(Json::str)), Some(Some("double")));
        let unknown = request(&mut server, "unknown");
        assert_eq!(unknown.get("error").and_then(|e| e.get("code")).and_then(Json::num), Some(-32601.0));
        assert_eq!(server.handle(&message(r#"{"id":3,"method":"shutdown"}"#)), vec![r#"{"jsonrpc":"2.0","id":3,"result":null}"#.to_string()]);
        send(&mut server, r#"{"method":"exit"}"#);
        assert_eq!(server.exit_code, Some(0));
        let mut early = Server::default();
        send(&mut early, r#"{"method":"exit"}"#);
        assert_eq!(early.exit_code, Some(1));
    }
    // Framing handles fragmented and batched Unicode messages.
    #[test]
    fn framing() {
        let bodies = [r#"{"id":1,"method":"initialize","params":{"label":"😀é"}}"#, r#"{"method":"exit"}"#];
        let mut bytes = vec![];
        for b in bodies {
            bytes.extend(format!("Content-Length: {}\r\n\r\n{b}", b.len()).into_bytes());
        }
        for size in [1, 3, 20, bytes.len()] {
            let mut reader = Reader::default();
            let mut got = vec![];
            for chunk in bytes.chunks(size) {
                got.extend(reader.push(chunk).unwrap());
            }
            let texts: Vec<String> = got.iter().map(Json::text).collect();
            let wanted: Vec<String> = bodies.iter().map(|b| message(b).text()).collect();
            assert_eq!(texts, wanted, "chunks of {size}");
        }
    }
    // The outline: top-level names only, apostrophes included, comparisons not.
    #[test]
    fn outline() {
        let names = |s: &str| symbols(s).into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names("f x = {\n    local = 1\n    local + x\n}\n"), vec!["f"]);
        assert_eq!(names("double' x = x * 2\ndouble' 1 == 2\ndouble' \"=\"\n"), vec!["double'"]);
    }
    // Type diagnostics, when asked for, share the checker.
    #[test]
    fn type_diagnostics_on_request() {
        let mut server = Server::default();
        send(&mut server, r#"{"id":1,"method":"initialize","params":{"initializationOptions":{"typeChecking":true}}}"#);
        let answer = open(&mut server, "file:///types.apn", "f (x : Int) = x\nf \"bad\"");
        let types = answer[0].get("params").and_then(|p| p.get("diagnostics")).map(|d| d.arr().iter().filter(|x| x.get("code").and_then(Json::str) == Some("type")).count());
        assert_eq!(types, Some(1));
    }
    // Completing a standard name adds its import, as a list beside another.
    #[test]
    fn completion_adds_imports() {
        let complete = |text: &str, name: &str| -> Option<(String, Option<Vec<(usize, usize, usize, String)>>)> {
            let mut server = initialized();
            open(&mut server, "file:///tmp/imports.apn", text);
            let answer = send(&mut server, r#"{"id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":"file:///tmp/imports.apn"},"position":{"line":0,"character":0}}}"#).remove(0);
            let items = answer.get("result")?.get("items")?.arr().to_vec();
            let item = items.into_iter().find(|x| x.get("label").and_then(Json::str) == Some(name))?;
            let detail = item.get("detail").and_then(Json::str).unwrap_or("").to_string();
            let edits = item.get("additionalTextEdits").map(|e| e.arr().iter().map(|e| {
                let at = |k: &str, f: &str| e.get("range").and_then(|r| r.get(k)).and_then(|p| p.get(f)).and_then(Json::num).unwrap_or(-1.0) as usize;
                (at("start", "line"), at("start", "character"), at("end", "character"), e.get("newText").and_then(Json::str).unwrap_or("").to_string())
            }).collect());
            Some((detail, edits))
        };
        let edit = |l, s, e, t: &str| Some(vec![(l, s, e, t.to_string())]);
        assert_eq!(complete("x = 1", "sum"), Some(("From std.sequence".into(), edit(0, 0, 0, "std <- import \"std\"\n[..] = std.sequence\n\n"))));
        assert_eq!(complete("\nx = 1", "sum").and_then(|c| c.1), edit(0, 0, 0, "std <- import \"std\"\n[..] = std.sequence\n"));
        assert_eq!(complete("std <- import \"std\"\n[..] = std.io # files\nx = 1", "upper"), Some(("From std.text".into(), edit(1, 11, 13, "[io,text]"))));
        assert_eq!(complete("std <- import \"std\"\n[..] = std.[io,text]", "sum"), Some(("From std.sequence".into(), edit(1, 11, 20, "[io,text,sequence]"))));
        assert_eq!(complete("std <- import \"std\"\nx = 1", "sum").and_then(|c| c.1), edit(1, 0, 0, "[..] = std.sequence\n"));
        // (Already imported, defined here, or in the prelude: nothing to add.)
        assert_eq!(complete("std <- import \"std\"\n[..] = std.[io,text]", "readFile"), Some(("From std.io".into(), None)));
        assert_eq!(complete("sum xs = 0", "sum").and_then(|c| c.1), None);
        assert_eq!(complete("x = 1", "print").and_then(|c| c.1), None);
        // (Retired natives are not offered; a native needing an import names it.)
        assert_eq!(complete("x = 1", "toString"), None);
        assert_eq!(complete("x = 1", "withFile").and_then(|c| c.1).map(|e| e[0].3.clone()), Some("std <- import \"std\"\n[..] = std.io\n\n".to_string()));
    }
}
