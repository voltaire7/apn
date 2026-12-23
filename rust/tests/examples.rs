// Every example and benchmark checks, as a file of its folder's program (checking performs
// nothing, so those reading input, C libraries or a browser are here too), and
// the tour and the showcase run.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

fn sources(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "apn") {
            out.push(path);
        }
    }
}
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap()
}

#[test]
fn every_example_checks() {
    let examples = root().join("examples");
    let mut files = vec![];
    sources(&examples, &mut files);
    sources(&root().join("tests/bench"), &mut files);
    assert!(files.len() > 50, "found {} examples", files.len());
    let (left, failures) = (Mutex::new(files), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()) {
            std::thread::Builder::new().stack_size(1 << 30).spawn_scoped(s, || loop {
                let Some(file) = left.lock().unwrap().pop() else { break };
                // (A package's module finds what its folder's program does.)
                let within = file.strip_prefix(&examples).ok().filter(|w| w.components().count() > 1).and_then(|w| w.components().next());
                let top = within.map_or(file.parent().unwrap().into(), |folder| examples.join(folder));
                let source = std::fs::read_to_string(&file).unwrap();
                let mut engine = apn::cli::new_engine().unwrap();
                engine.source_dir = file.parent().unwrap().into();
                engine.program_dir = top;
                if let Err(e) = engine.check_only(&source) {
                    failures.lock().unwrap().push(format!("{}: {}", file.display(), apn::cli::format_error(&e, Some(&source), false)));
                }
            }).unwrap();
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_tour_and_the_showcase_run() {
    for file in ["examples/features.apn", "tests/fixtures/showcase.apn"] {
        let run = Command::new(env!("CARGO_BIN_EXE_apn")).arg(root().join(file)).stdin(std::process::Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{file}: {}", String::from_utf8_lossy(&run.stderr));
    }
}
