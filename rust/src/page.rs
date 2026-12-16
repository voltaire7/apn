// Browser builds (apn --html, --site): a program and the files it uses,
// bundled (the standard library under /lib/, the program's folder under
// /app/), checked from the bundle as the browser will run it, and written
// into a page with the interpreter compiled to WebAssembly and the page's
// script (web/runtime.js).

use crate::ast::{children, Expr, TopLevel, E};
use crate::engine::Engine;
use crate::error::{runtime, Result};
use crate::json::quote;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const RUNTIME: &str = include_str!("../web/runtime.js");
const EDITOR: &str = include_str!("../web/editor.js");
const EDITOR_PAGE: &str = include_str!("../web/editor.html");
// A program's page: a readable base font, and how it shows an error (apn-error).
const PAGE_STYLE: &str = "body{margin:0;padding:16px;font:16px/1.5 system-ui,-apple-system,'Segoe UI',sans-serif;color:#1f2430}#apn-error{white-space:pre-wrap;color:#b42318;background:#fff4f2;border:1px solid #f4c7c0;border-radius:8px;padding:10px 14px;font:13px/1.5 'SF Mono',SFMono-Regular,ui-monospace,Menlo,Consolas,monospace}";

type Bundle = BTreeMap<String, String>;

// Text inside a <script> element: nothing in it may close the element.
fn script_text(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (n, _) in lower.match_indices("</script") {
        out.push_str(&text[at..n]);
        out.push_str("<\\");
        at = n + 1;
    }
    out + &text[at..]
}
fn script_json(json: &str) -> String {
    json.replace('<', "\\u003c")
}
fn object(entries: &BTreeMap<String, String>) -> String {
    format!("{{{}}}", entries.iter().map(|(k, v)| format!("{}:{}", quote(k), quote(v))).collect::<Vec<_>>().join(","))
}

// ---- bundling (src/modules.ts bundleProgram)

const MIME: &[(&str, &str)] = &[
    ("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("gif", "image/gif"), ("webp", "image/webp"), ("svg", "image/svg+xml"),
    ("mp4", "video/mp4"), ("webm", "video/webm"), ("mov", "video/quicktime"), ("mp3", "audio/mpeg"), ("ogg", "audio/ogg"), ("wav", "audio/wav"),
    ("otf", "font/otf"), ("ttf", "font/ttf"), ("woff", "font/woff"), ("woff2", "font/woff2"),
    ("json", "application/json"), ("csv", "text/csv"), ("txt", "text/plain"),
];
fn mime_of(path: &Path) -> &'static str {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    MIME.iter().find(|(e, _)| *e == extension).map(|(_, m)| *m).unwrap_or("application/octet-stream")
}
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}
// A data file's bundle entry: its text when it is UTF-8 text, else a data URL.
fn data_entry(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let mime = mime_of(path);
    let media = ["image/", "video/", "audio/", "font/"].iter().any(|m| mime.starts_with(m));
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') && !media => Some(text),
        Ok(text) => Some(format!("data:{mime};base64,{}", base64(text.as_bytes()))),
        Err(e) => Some(format!("data:{mime};base64,{}", base64(e.as_bytes()))),
    }
}

// What a program names: the modules it imports and the files it loads by
// literal paths, its string literals (any may name a data file), and whether
// it imports or loads a path it computes.
#[derive(Default)]
struct Dependencies {
    imports: Vec<String>,
    loads: Vec<String>,
    strings: Vec<String>,
    computed: bool,
}
fn literal_argument<'a>(e: &'a Expr, function: &str) -> Option<&'a str> {
    let (f, a) = match e {
        Expr::App { f, a, .. } => (f, a),
        Expr::Pipe { x, f } => (f, x),
        Expr::Block { stmts, style: '(' } if stmts.len() == 1 => return literal_argument(&stmts[0], function),
        _ => return None,
    };
    match (&**f, &**a) {
        (Expr::Var(name), Expr::Str(path)) if &**name == function => Some(path),
        _ => None,
    }
}
fn dependencies(source: &str) -> Option<Dependencies> {
    let program = crate::parser::parse(source).ok()?;
    let mut found = Dependencies::default();
    let (mut loads, mut imports) = (0, 0);
    fn walk(e: &E, found: &mut Dependencies, loads: &mut usize, imports: &mut usize) {
        match &**e {
            Expr::Var(name) if &**name == "load" => *loads += 1,
            Expr::Var(name) if &**name == "import" => *imports += 1,
            Expr::Str(s) if !s.is_empty() && !s.contains('\n') => found.strings.push(s.to_string()),
            _ => {}
        }
        if let Some(path) = literal_argument(e, "import") {
            found.imports.push(path.to_string());
        }
        if let Some(path) = literal_argument(e, "load") {
            found.loads.push(path.to_string());
        }
        let mut parts = children(e);
        if let Expr::StmDef { clauses, .. } = &**e {
            parts.extend(clauses.iter().flat_map(|c| [Some(c.body.clone()), c.guard.clone()]).flatten());
        }
        for part in parts {
            walk(&part, found, loads, imports);
        }
    }
    for statement in &program.statements {
        let parts: Vec<E> = match statement {
            TopLevel::Def { clauses, .. } => clauses.iter().flat_map(|c| [Some(c.body.clone()), c.guard.clone()]).flatten().collect(),
            TopLevel::Expr(e) => vec![e.clone()],
            TopLevel::PatDef { value, .. } => vec![value.clone()],
            TopLevel::Type(_) => vec![],
        };
        for part in parts {
            walk(&part, &mut found, &mut loads, &mut imports);
        }
    }
    found.computed = loads > found.loads.len() || imports > found.imports.len();
    Some(found)
}

// The bundle of a program in directory: the whole standard library, and
// every local module it imports and file it loads by a literal path (and, in
// turn, theirs), at the same relative paths. A load or import of a computed
// path may read any file, so once one appears every .apn file in the
// program's folder and its subfolders (but hidden ones) is bundled. A string
// literal naming another file there (an image, a font, CSV or JSON data)
// bundles it too, as data. Files outside the program's folder are not.
struct Bundler {
    engine: Engine,
    root: PathBuf,
    bundle: Bundle,
    seen: Vec<PathBuf>,
    modules: Vec<String>,
    everything: bool,
}
impl Bundler {
    fn key(&self, path: &Path) -> Option<String> {
        path.strip_prefix(&self.root).ok().map(|rest| format!("/app/{}", rest.display()))
    }
    fn add(&mut self, path: PathBuf) {
        let Some(key) = self.key(&path) else { return };
        if self.seen.contains(&path) {
            return;
        }
        self.seen.push(path.clone());
        let Ok(source) = std::fs::read_to_string(&path) else { return };
        self.bundle.insert(key, source.clone());
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        self.visit(&source, &folder);
    }
    // A local module's file and, as any may be used, its folder's entries.
    fn add_module(&mut self, spec: &str, from: &Path) {
        self.engine.source_dir = from.to_path_buf();
        let Some((key, file, entries)) = self.engine.resolve(spec) else { return };
        if self.modules.contains(&key) {
            return;
        }
        self.modules.push(key);
        if let Some(file) = file.and_then(|f| std::fs::canonicalize(f).ok()) {
            self.add(file);
        }
        for (_, entry) in entries {
            self.add_module(&entry, from);
        }
    }
    fn add_all(&mut self, folder: &Path) {
        let Ok(read) = std::fs::read_dir(folder) else { return };
        let mut entries: Vec<_> = read.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let (name, path) = (entry.file_name().to_string_lossy().to_string(), entry.path());
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                self.add_all(&path);
            } else if name.ends_with(".apn") {
                self.add(path);
            }
        }
    }
    fn visit(&mut self, source: &str, from: &Path) {
        let Some(found) = dependencies(source) else { return };
        for spec in &found.imports {
            if spec != "std" && !spec.starts_with("std/") {
                self.add_module(spec, from);
            }
        }
        for name in &found.loads {
            self.add(crate::files::normal(&from.join(format!("{name}.apn"))));
        }
        for name in found.strings.iter().filter(|n| !n.ends_with(".apn")) {
            let path = crate::files::normal(&from.join(name));
            let Some(key) = self.key(&path) else { continue };
            if self.bundle.contains_key(&key) || !path.is_file() {
                continue;
            }
            if let Some(entry) = data_entry(&path) {
                self.bundle.insert(key, entry);
            }
        }
        if found.computed && !self.everything {
            self.everything = true;
            let root = self.root.clone();
            self.add_all(&root);
        }
    }
}
fn add_library(bundle: &mut Bundle, folder: &Path, prefix: &str) {
    let Ok(read) = std::fs::read_dir(folder) else { return };
    for entry in read.filter_map(|e| e.ok()) {
        let (name, path) = (entry.file_name().to_string_lossy().to_string(), entry.path());
        if path.is_dir() {
            add_library(bundle, &path, &format!("{prefix}{name}/"));
        } else if name.ends_with(".apn") {
            if let Ok(source) = std::fs::read_to_string(&path) {
                bundle.insert(format!("/lib/{prefix}{name}"), source);
            }
        }
    }
}
fn bundle_program(source: &str, directory: &Path) -> Result<Bundle> {
    let root = std::fs::canonicalize(directory).map_err(|e| runtime(format!("cannot read {}: {e}", directory.display())))?;
    let mut engine = crate::cli::new_engine()?;
    engine.program_dir = root.clone();
    let mut b = Bundler { engine, root: root.clone(), bundle: Bundle::new(), seen: vec![], modules: vec![], everything: false };
    add_library(&mut b.bundle, &b.engine.files.std_dir(), "");
    b.visit(source, &root);
    Ok(b.bundle)
}

// ---- pages

// A program and its modules, checked from the bundle exactly as the browser
// will run them, without running their effects.
struct Program {
    source: String,
    modules: Bundle,
}
fn checked_program(file: &Path) -> std::result::Result<Program, String> {
    let source = std::fs::read_to_string(file).map_err(|e| format!("error: cannot read {}: {e}", quote(&file.display().to_string())))?;
    let failed = |e: crate::error::Error| crate::cli::format_error(&e, Some(&source), std::io::IsTerminal::is_terminal(&std::io::stderr()));
    let folder = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let modules = bundle_program(&source, folder).map_err(failed)?;
    let mut engine = crate::cli::new_engine().map_err(failed)?;
    engine.files.bundle = Some(std::rc::Rc::new(modules.clone()));
    engine.source_dir = "/app".into();
    engine.program_dir = "/app".into();
    engine.check_only(&source).map_err(failed)?;
    Ok(Program { source, modules })
}
// The interpreter compiled to WebAssembly, as base64: built (or found up to
// date) by cargo, as the page carries it.
fn interpreter() -> std::result::Result<String, String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let built = std::process::Command::new("cargo")
        .args(["build", "--quiet", "--release", "--target", "wasm32-unknown-unknown", "--lib", "--manifest-path"])
        .arg(manifest.join("Cargo.toml"))
        .output();
    match built {
        Ok(out) if out.status.success() => {}
        Ok(out) => return Err(format!("error: building the WebAssembly interpreter failed:\n{}\n  hint: rustup target add wasm32-unknown-unknown", String::from_utf8_lossy(&out.stderr).trim_end())),
        Err(e) => return Err(format!("error: building the WebAssembly interpreter needs cargo: {e}")),
    }
    let wasm = manifest.join("target/wasm32-unknown-unknown/release/apn.wasm");
    std::fs::read(&wasm).map(|b| base64(&b)).map_err(|e| format!("error: cannot read {}: {e}", wasm.display()))
}

fn program_json(program: &Program) -> String {
    script_json(&format!("{{\"source\":{},\"modules\":{}}}", quote(&program.source), object(&program.modules)))
}
fn program_page(program: &Program, wasm: &str) -> String {
    format!("<!doctype html>\n<html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>APN application</title><style>{PAGE_STYLE}</style><body><div id=\"app\"></div><pre id=\"apn-error\" role=\"alert\" hidden></pre><script id=\"apn-program\" type=\"application/json\">{}</script><script id=\"apn-wasm\" type=\"text/plain\">{wasm}</script><script type=\"module\">{}</script></body></html>\n", program_json(program), script_text(RUNTIME))
}

pub fn build_html(source: &Path, output: &Path) -> std::result::Result<(), String> {
    let program = checked_program(source)?;
    let page = program_page(&program, &interpreter()?);
    std::fs::write(output, page).map_err(|e| format!("error: cannot write {}: {e}", output.display()))
}

// The token colors of each theme, as the editor's CSS.
fn theme_css() -> String {
    use crate::highlight::{dark, light, TOKEN_TYPES};
    let themes: Vec<String> = [("light", light as fn(&str) -> &'static str), ("dark", dark)].iter()
        .map(|(theme, color)| format!(":root[data-theme=\"{theme}\"]{{{}}}", TOKEN_TYPES.iter().map(|t| format!("--t-{t}:{};", color(t))).collect::<String>()))
        .collect();
    themes.join("\n") + &TOKEN_TYPES.iter().map(|t| format!(".t-{t}{{color:var(--t-{t})}}")).collect::<String>() + ".t-comment{font-style:italic}"
}

// A folder of examples as a site: index.html is the folder's index.apn (a
// page linking to editor.html#NAME), and editor.html edits and runs each
// other NAME.apn there, with the standard library and the data files the
// examples name (each run gets those its source names). Every example is checked.
pub fn build_site(folder: &Path, output: &Path) -> std::result::Result<(), String> {
    let mut files: Vec<String> = std::fs::read_dir(folder).map_err(|e| format!("error: cannot read {}: {e}", folder.display()))?
        .filter_map(|e| e.ok()).filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".apn")).collect();
    files.sort();
    if !files.iter().any(|f| f == "index.apn") {
        return Err(format!("error: {}/index.apn is missing: it is the site's front page", folder.display().to_string().trim_end_matches('/')));
    }
    let (mut examples, mut data) = (BTreeMap::new(), BTreeMap::new());
    let mut index = None;
    for file in &files {
        let program = checked_program(&folder.join(file))?;
        for (path, entry) in &program.modules {
            if let Some(rest) = path.strip_prefix("/app/").filter(|p| !p.ends_with(".apn")) {
                data.insert(rest.to_string(), entry.clone());
            }
        }
        if file == "index.apn" {
            index = Some(program);
        } else {
            examples.insert(file.trim_end_matches(".apn").to_string(), program.source);
        }
    }
    let index = index.expect("index.apn was checked");
    // The editor runs each example with the standard library.
    let library: Bundle = index.modules.iter().filter(|(k, _)| k.starts_with("/lib/")).map(|(k, v)| (k.clone(), v.clone())).collect();
    let wasm = interpreter()?;
    std::fs::create_dir_all(output).map_err(|e| format!("error: cannot write {}: {e}", output.display()))?;
    let site = script_json(&format!("{{\"examples\":{},\"modules\":{},\"data\":{},\"style\":{},\"theme\":{}}}",
        object(&examples), object(&library), object(&data), quote(PAGE_STYLE), quote(&theme_css())));
    let editor = EDITOR_PAGE.replacen("/*SITE*/", &site, 1).replacen("/*RUNTIME*/", &script_text(RUNTIME), 1)
        .replacen("/*EDITOR*/", &script_text(EDITOR), 1).replacen("/*WASM*/", &wasm, 1);
    let write = |name: &str, text: String| std::fs::write(output.join(name), text).map_err(|e| format!("error: cannot write {}: {e}", output.join(name).display()));
    write("index.html", program_page(&index, &wasm))?;
    write("editor.html", editor)
}
