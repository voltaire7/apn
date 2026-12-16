// The files a program reads (its modules, loads and readFile): the disk, or
// in a browser the bundle a build made (src/modules.ts: the standard
// library under /lib/, the program's folder under /app/), each file its
// text, a binary one a data: URL.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Default)]
pub struct Files {
    pub bundle: Option<Rc<BTreeMap<String, String>>>,
}

// A path with its . and .. read, without consulting a disk.
pub fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

impl Files {
    // Where the standard library's modules are.
    pub fn std_dir(&self) -> PathBuf {
        match self.bundle {
            Some(_) => PathBuf::from("/lib"),
            None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../lib/std"),
        }
    }
    // Where the library is: a folder inside it finds its modules beside it.
    pub fn library(&self) -> PathBuf {
        match self.bundle {
            Some(_) => PathBuf::from("/lib"),
            None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../lib"),
        }
    }
    pub fn canonical(&self, path: &Path) -> Option<PathBuf> {
        match &self.bundle {
            Some(_) => Some(normal(&Path::new("/app").join(path))),
            None => std::fs::canonicalize(path).ok(),
        }
    }
    pub fn is_file(&self, path: &Path) -> bool {
        match &self.bundle {
            Some(b) => b.contains_key(&normal(&Path::new("/app").join(path)).display().to_string()),
            None => path.is_file(),
        }
    }
    // A folder's entries: each name, and whether it is a folder.
    pub fn read_dir(&self, path: &Path) -> Option<Vec<(String, bool)>> {
        match &self.bundle {
            Some(b) => {
                let prefix = format!("{}/", normal(&Path::new("/app").join(path)).display().to_string().trim_end_matches('/'));
                let mut out: Vec<(String, bool)> = vec![];
                for key in b.keys().filter(|k| k.starts_with(&prefix)) {
                    let rest = &key[prefix.len()..];
                    let entry = match rest.split_once('/') {
                        Some((dir, _)) => (dir.to_string(), true),
                        None => (rest.to_string(), false),
                    };
                    if !out.contains(&entry) {
                        out.push(entry);
                    }
                }
                (!out.is_empty()).then_some(out)
            }
            None => Some(std::fs::read_dir(path).ok()?.filter_map(|e| {
                let e = e.ok()?;
                Some((e.file_name().into_string().ok()?, e.path().is_dir()))
            }).collect()),
        }
    }
    pub fn read(&self, path: &Path) -> Result<String, String> {
        match &self.bundle {
            Some(b) => b.get(&normal(&Path::new("/app").join(path)).display().to_string()).cloned().ok_or_else(|| format!("'{}' is not bundled", path.display())),
            None => std::fs::read_to_string(path).map_err(|e| e.to_string()),
        }
    }
}
