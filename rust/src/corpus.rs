// Replays the corpus (tests/corpus/README.md) on this engine. The sessions
// that pass are listed in corpus-passing.txt beside Cargo.toml: a run fails
// if any listed session no longer passes (so progress only grows), and
// `--update` writes the list anew.
use crate::engine::Engine;
use crate::json::{self, Json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

// A fresh engine's run of the session: None where it reproduces it, else what
// differs.
pub fn replay(session: &Json) -> Option<String> {
    let mut engine = match Engine::new(session.get("checked").is_some_and(|c| c.bool())) {
        Ok(e) => e,
        Err(e) => return Some(format!("engine: {}", e)),
    };
    engine.sk = session.get("sk").is_some_and(|c| c.bool());
    engine.budget = Some(20_000_000);
    engine.stdin = Some(String::new());
    for (n, step) in session.get("steps").map(|s| s.arr()).unwrap_or(&[]).iter().enumerate() {
        let source = step.get("source").and_then(|s| s.str()).unwrap_or("");
        let wanted_value = step.get("value").and_then(|v| v.str());
        let raw = step.get("raw").is_some_and(|r| r.bool());
        engine.stdout.clear();
        let outcome = engine.run(source).and_then(|v| match wanted_value {
            Some(_) => crate::show::render(&mut engine, &v, raw).map(Some),
            None => Ok(None),
        });
        let (value, error) = match outcome {
            Ok(v) => (v, None),
            Err(e) => {
                // (Where a step says them: its hint, and its place as line:column.)
                let at = e.pos.map_or(String::new(), |pos| {
                    let text = e.src.as_ref().map_or(source, |s| &s.text);
                    let before: Vec<char> = text.chars().take(pos).collect();
                    let line = before.iter().filter(|c| **c == '\n').count();
                    format!("{}:{}", line + 1, before.iter().rev().take_while(|c| **c != '\n').count() + 1)
                });
                for (field, given) in [("hint", e.hint.as_deref().unwrap_or("")), ("at", at.as_str())] {
                    if let Some(wanted) = step.get(field).and_then(|h| h.str()).filter(|w| *w != given) {
                        return Some(format!("step {n}: {field} {given:?}, not {wanted:?}"));
                    }
                }
                (None, Some(e.to_string()))
            }
        };
        let printed = step.get("stdout").and_then(|s| s.str()).unwrap_or("");
        if engine.stdout != printed {
            return Some(format!("step {}: printed {}, not {}", n, json::quote(&engine.stdout), json::quote(printed)));
        }
        let wanted_error = step.get("error").and_then(|e| e.str());
        if error.as_deref() != wanted_error {
            return Some(format!("step {}: {}, not {}", n, error.as_deref().unwrap_or("no error"), wanted_error.unwrap_or("no error")));
        }
        if wanted_value.is_some() && value.as_deref() != wanted_value {
            return Some(format!("step {}: {}, not {}", n, value.unwrap_or_default(), wanted_value.unwrap()));
        }
    }
    None
}

fn read_passing(path: &Path) -> BTreeMap<String, BTreeSet<usize>> {
    let mut out: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        let mut words = line.split_whitespace();
        let Some(file) = words.next() else { continue };
        let set = out.entry(file.to_string()).or_default();
        for w in words {
            match w.split_once('-') {
                Some((a, b)) => set.extend(a.parse::<usize>().unwrap()..=b.parse::<usize>().unwrap()),
                None => {
                    set.insert(w.parse().unwrap());
                }
            }
        }
    }
    out
}

fn write_passing(path: &Path, passing: &BTreeMap<String, BTreeSet<usize>>) {
    let mut text = String::new();
    for (file, lines) in passing {
        if lines.is_empty() {
            continue;
        }
        text.push_str(file);
        let v: Vec<usize> = lines.iter().copied().collect();
        let mut i = 0;
        while i < v.len() {
            let mut j = i;
            while j + 1 < v.len() && v[j + 1] == v[j] + 1 {
                j += 1;
            }
            text.push_str(&if j > i { format!(" {}-{}", v[i], v[j]) } else { format!(" {}", v[i]) });
            i = j + 1;
        }
        text.push('\n');
    }
    std::fs::write(path, text).unwrap();
}

// Every session of the files replayed, over as many threads as the machine
// runs at once: by file and line, what differs. (Each engine is its thread's
// own; a session shares nothing with another.)
fn replay_all(texts: &[String]) -> Vec<Vec<Option<String>>> {
    let lines: Vec<(usize, usize, &str)> = texts.iter().enumerate().flat_map(|(f, t)| t.lines().enumerate().map(move |(n, l)| (f, n, l))).collect();
    let results: Vec<Vec<Mutex<Option<String>>>> = texts.iter().map(|t| t.lines().map(|_| Mutex::new(None)).collect()).collect();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let work = || {
                while let Some((f, n, line)) = lines.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Ok(session) = json::parse(line) else { continue };
                    if session.get("typescriptOnly").is_none() {
                        *results[*f][*n].lock().unwrap() = replay(&session);
                    }
                }
            };
            std::thread::Builder::new().stack_size(crate::STACK).spawn_scoped(scope, work).expect("a thread for the corpus");
        }
    });
    results.into_iter().map(|f| f.into_iter().map(|r| r.into_inner().unwrap()).collect()).collect()
}

// Returns whether every listed session still passes.
pub fn run(args: &[String]) -> bool {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // (Programs run from the repository's root, as the tests do.)
    let _ = std::env::set_current_dir(root.join(".."));
    let corpus = root.join("../tests/corpus");
    let list = root.join("corpus-passing.txt");
    let update = args.iter().any(|a| a == "--update");
    let verbose = args.iter().any(|a| a == "--verbose");
    let named: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let mut files: Vec<String> = std::fs::read_dir(&corpus).unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".jsonl") && (named.is_empty() || named.iter().any(|m| *m == n)))
        .collect();
    files.sort();
    let listed = read_passing(&list);
    let mut passing = if named.is_empty() { BTreeMap::new() } else { listed.clone() };
    let (mut total, mut passed, mut regressed) = (0, 0, 0);
    // (Sessions only the TypeScript interpreter gave, by kind: its checker's
    // inference, its count of unresolved boundaries, its wording, its display
    // and its limits. Kept as a record, not run.)
    let mut typescript: BTreeMap<String, usize> = BTreeMap::new();
    let texts: Vec<String> = files.iter().map(|f| std::fs::read_to_string(corpus.join(f)).unwrap()).collect();
    let mut results = replay_all(&texts);
    for ((file, text), wrong) in files.iter().zip(&texts).zip(&mut results) {
        let set = passing.entry(file.clone()).or_insert_with(BTreeSet::new);
        set.clear();
        for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let session = json::parse(line).unwrap_or_else(|e| panic!("{}:{}: {}", file, n + 1, e));
            if let Some(kind) = session.get("typescriptOnly").and_then(|k| k.str()) {
                *typescript.entry(kind.to_string()).or_default() += 1;
                continue;
            }
            total += 1;
            match wrong[n].take() {
                None => {
                    passed += 1;
                    set.insert(n + 1);
                }
                Some(why) => {
                    let was = listed.get(file).is_some_and(|s| s.contains(&(n + 1)));
                    if was {
                        regressed += 1;
                        // (A regressed session stays listed: the list only grows.)
                        set.insert(n + 1);
                    }
                    if was || verbose {
                        let test = session.get("test").and_then(|t| t.str()).unwrap_or("");
                        let checked = if session.get("checked").is_some_and(|c| c.bool()) { " [checked]" } else { "" };
                        println!("{}{}:{}{}: {}: {}", if was { "REGRESSED " } else { "" }, file, n + 1, checked, test, why);
                    }
                }
            }
        }
    }
    let kinds: Vec<String> = typescript.iter().map(|(k, n)| format!("{n} {k}")).collect();
    println!("{} of {} sessions pass, {} regressed; {} TypeScript-only ({})", passed, total, regressed, typescript.values().sum::<usize>(), kinds.join(", "));
    if update {
        write_passing(&list, &passing);
    }
    regressed == 0
}
