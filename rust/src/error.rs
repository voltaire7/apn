// Every user-facing failure: its kind, message, and where it is (a character
// index into the source) with an optional hint.
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Lex,
    Parse,
    Runtime,
    Type,
    // What a static run cannot know: a value only a run gives.
    Unknown,
}

#[derive(Clone)]
pub struct Error {
    pub kind: Kind,
    pub message: String,
    pub pos: Option<usize>,
    pub hint: Option<String>,
    // How many characters from pos, and the source pos is in, where the
    // failure took the place of an expression (see parser::location).
    pub len: Option<usize>,
    pub src: Option<std::rc::Rc<crate::ast::Source>>,
    // An Unknown's type, where the static run knows it: line <- readStdin
    // makes line a String whose text only the run reads.
    pub typed: Option<crate::value::V>,
    // Which value it is, for the facts the static run learns about it: null
    // xs is the term of the call given xs's.
    pub(crate) term: Option<std::rc::Rc<crate::engine::typed::Term>>,
    // Whether it is the run's own (see of_run).
    pub run: bool,
    // The name with no rule that stopped it.
    pub name: Option<std::rc::Rc<str>>,
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(kind: Kind, message: impl Into<String>, pos: Option<usize>) -> Error {
        Error { kind, message: message.into(), pos, hint: None, len: None, src: None, typed: None, term: None, run: false, name: None }
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Error {
        self.hint = Some(hint.into());
        self
    }
    // A failure only a run has: the program's own (fail, throw), the host's (a
    // file that is not there) or a limit. A static run that reaches it leaves
    // it to the run; any other it reaches is an error before the run.
    pub fn of_run(mut self) -> Error {
        self.run = true;
        self
    }
    // Whether a name with no rule stopped it: the value is a finished term
    // (see Engine::finished).
    pub fn unbound(&self) -> bool {
        self.kind == Kind::Runtime && self.name.is_some()
    }
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Lex => "lex",
            Kind::Parse => "parse",
            Kind::Runtime => "runtime",
            Kind::Type => "type",
            Kind::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.kind_name(), self.message)
    }
}

pub fn lex(message: impl Into<String>, pos: usize) -> Error {
    Error::new(Kind::Lex, message, Some(pos))
}
pub fn parse(message: impl Into<String>, pos: usize) -> Error {
    Error::new(Kind::Parse, message, Some(pos))
}
pub fn runtime(message: impl Into<String>) -> Error {
    Error::new(Kind::Runtime, message, None)
}

// A name nothing binds.
pub fn unbound(name: &str) -> Error {
    let what = if name.chars().any(|c| c.is_alphanumeric() || c == '_') { "variable" } else { "operator" };
    Error { name: Some(name.into()), ..runtime(format!("unbound {what} '{name}'")) }
}

pub fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d: Vec<Vec<usize>> = (0..=a.len()).map(|i| { let mut row = vec![0; b.len() + 1]; row[0] = i; row }).collect();
    for j in 1..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
            // (Two letters swapped are one slip: nmae.)
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

// The closest candidate within a small edit distance, for "did you mean".
pub fn did_you_mean(name: &str, candidates: &[String]) -> Option<String> {
    let mut best: Option<String> = None;
    let mut best_d = usize::MAX;
    for c in candidates {
        if c == name {
            continue;
        }
        let d = edit_distance(name, c);
        // (One letter is any name of one letter; size is not sin.)
        let cap = match name.chars().count() {
            0 | 1 => 0,
            2..=5 => 1,
            _ => 2,
        };
        if d <= cap && d < best_d {
            best = Some(c.clone());
            best_d = d;
        }
    }
    best
}
