// What a static run holds where it cannot compute a value: the value's type.
// `line <- readStdin` makes line a String whose text only the run reads; a
// native given such a value gives a value of its signature's result type
// (length line is an Int), and one whose arguments no signature fits is the
// program's type error, found before anything runs.
use super::*;

// The natives' signatures, in APN's type syntax: a native with several lists
// each case, tried in order, the first that fits giving the result. Then how
// the run words arguments no case fits, {0} and {1} their types; None is that
// the first the first case does not take cannot be used where its parameter is.
const ONE_TYPE: &str = "cannot compare {0} and {1}: they are never equal, as no value is of both types";
// The kind of value each built-in type holds that is no number nor list:
// types of different kinds share no value (a String is a list of Chars).
const KINDS: &[(&str, &str)] = &[("Bool", "bool"), ("Char", "char"), ("HashMap", "map"), ("Record", "record"), ("Type", "type"), ("Mutable", "cell"), ("IO", "action")];
// How many types a one-of variable may be, and how many combinations of
// its arguments' members a call tries, before the checker types it apart.
const ONE_OF: usize = 6;
const COMBINATIONS: usize = 16;
// How far an argument is computed to see whether only the run knows it.
// How far a function given to a native is followed to the type it returns.
const APPLY_STEPS: u64 = 2000;
pub(super) const LOOK_STEPS: u64 = 50;
// How far a value nothing reads is computed to type it.
const UNFORCED_STEPS: u64 = 20_000;
pub(crate) const SIGNATURES: &[(&str, &[&str], Option<&str>)] = &[
    ("readStdin", &["IO String"], None),
    ("readLine", &["IO String"], None),
    ("getArgs", &["IO (List String)"], None),
    ("currentTime", &["IO Int"], None),
    ("zoneOffset", &["IO Int"], None),
    ("entropy", &["IO Int"], None),
    ("readFile", &["String -> IO String"], None),
    ("print", &["a -> IO []"], None),
    ("debug", &["a -> IO []"], None),
    ("emit", &["a -> IO []"], None),
    ("upper", &["String -> String"], None),
    ("lower", &["String -> String"], None),
    ("chars", &["String -> List Char"], None),
    ("fromChars", &["List Char -> String"], None),
    ("length", &["List a -> Int", "HashMap k v -> Int"], None),
    ("null", &["List a -> Bool", "HashMap k v -> Bool"], None),
    ("to", &["Type a -> b -> a"], None),
    ("lookup", &["a -> HashMap a b -> b"], None),
    ("has", &["a -> HashMap a b -> Bool"], None),
    ("remove", &["a -> HashMap a b -> HashMap a b"], None),
    ("insert", &["List [a,b] -> HashMap a b -> HashMap a b"], None),
    ("pairs", &["HashMap a b -> List [a,b]", "Record -> List [String,a]"], None),
    ("keys", &["HashMap a b -> List a"], None),
    ("values", &["HashMap a b -> List b"], None),
    ("head", &["List a -> a"], None),
    ("tail", &["List a -> List a"], None),
    ("take", &["Int -> List a -> List a"], None),
    ("drop", &["Int -> List a -> List a"], None),
    ("enumerate", &["List a -> List [Int,a]"], None),
    ("map", &["(a -> b) -> f a -> f b"], None),
    ("intrinsics.bind", &["f a -> (a -> f b) -> f b"], None),
    ("filter", &["(a -> Bool) -> List a -> List a"], None),
    ("foldl", &["(b -> a -> b) -> b -> List a -> b"], None),
    ("foldr", &["(a -> b -> b) -> b -> List a -> b"], None),
    ("zipWith", &["(a -> b -> c) -> List a -> List b -> List c"], None),
    ("iterate", &["(a -> a) -> a -> List a"], None),
    ("format", &["String -> List a -> String"], None),
    ("toJson", &["a -> String"], None),
    ("prettyJson", &["a -> String"], None),
    ("fromJson", &["String -> Dynamic"], None),
    ("intrinsics.truthy", &["a -> Bool"], None),
    ("intrinsics.eq", &["a -> a -> Bool"], Some(ONE_TYPE)),
    ("intrinsics.ne", &["a -> a -> Bool"], Some(ONE_TYPE)),
    ("intrinsics.negate", &["Int -> Int", "Integer -> Integer", "Number -> Number", "List Int -> List Int", "List Number -> List Number"], None),
    ("intrinsics.add", &["Int -> Int -> Int", "Char -> Int -> Char", "Integer -> Integer -> Integer", "Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], Some("operator '+' cannot combine {0} and {1}")),
    ("intrinsics.sub", &["Int -> Int -> Int", "Char -> Int -> Char", "Integer -> Integer -> Integer", "Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], Some("operator '-' cannot combine {0} and {1}")),
    ("intrinsics.mul", &["List a -> (a -> b) -> List b", "(a -> b) -> List a -> List b", "Int -> (Int -> b) -> List b", "(Int -> b) -> Int -> List b", "Int -> Int -> Int", "Integer -> Integer -> Integer", "Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], Some("operator '*' cannot combine {0} and {1}")),
    ("intrinsics.div", &["Number -> Number -> Number", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], Some("operator '/' cannot combine {0} and {1}")),
    ("intrinsics.mod", &["Int -> Int -> Int", "Number -> Number -> Integer", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], Some("operator '%' cannot combine {0} and {1}")),
    ("intrinsics.pow", &["Int -> UInt -> Int", "Integer -> UInt -> Integer", "Number -> Number -> Number", "List Int -> UInt -> List Int", "Int -> List UInt -> List Int", "List Int -> List UInt -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], Some("operator '^' cannot combine {0} and {1}")),
    ("intrinsics.lt", &["Number -> Number -> Bool", "String -> String -> Bool", "Char -> Char -> Bool"], Some("cannot compare {0} and {1}")),
    ("intrinsics.gt", &["Number -> Number -> Bool", "String -> String -> Bool", "Char -> Char -> Bool"], Some("cannot compare {0} and {1}")),
    ("intrinsics.le", &["Number -> Number -> Bool", "String -> String -> Bool", "Char -> Char -> Bool"], Some("cannot compare {0} and {1}")),
    ("intrinsics.ge", &["Number -> Number -> Bool", "String -> String -> Bool", "Char -> Char -> Bool"], Some("cannot compare {0} and {1}")),
    ("intrinsics.append", &["String -> String -> String", "List a -> List a -> List a", "Record -> Record -> Record"], Some("cannot append {0} and {1}")),
    ("isNumber", &["a -> Bool"], None),
    ("isComplex", &["a -> Bool"], None),
    ("isReal", &["a -> Bool"], None),
    ("isRational", &["a -> Bool"], None),
    ("isInteger", &["a -> Bool"], None),
    ("isExact", &["Number -> Bool"], None),
    ("isInexact", &["Number -> Bool"], None),
    ("isZero", &["Number -> Bool"], None),
    ("isPositive", &["Number -> Bool"], None),
    ("isNegative", &["Number -> Bool"], None),
    ("isOdd", &["Number -> Bool"], None),
    ("isEven", &["Number -> Bool"], None),
    ("isFinite", &["Number -> Bool"], None),
    ("isInfinite", &["Number -> Bool"], None),
    ("isNaN", &["Number -> Bool"], None),
    ("exact", &["Number -> Number"], None),
    ("inexact", &["Number -> Number"], None),
    ("numerator", &["Number -> Number"], None),
    ("denominator", &["Number -> Number"], None),
    ("floor", &["Number -> Integer"], None),
    ("ceiling", &["Number -> Integer"], None),
    ("truncate", &["Number -> Integer"], None),
    ("round", &["Number -> Integer"], None),
    ("sqrt", &["Number -> Number"], None),
    ("abs", &["Number -> Number"], None),
    ("realPart", &["Number -> Number"], None),
    ("imagPart", &["Number -> Number"], None),
    ("magnitude", &["Number -> Number"], None),
    ("angle", &["Number -> Number"], None),
    ("conjugate", &["Number -> Number"], None),
    ("exp", &["Number -> Number"], None),
    ("log", &["Number -> Number"], None),
    ("sin", &["Number -> Number"], None),
    ("cos", &["Number -> Number"], None),
    ("tan", &["Number -> Number"], None),
    ("asin", &["Number -> Number"], None),
    ("acos", &["Number -> Number"], None),
    ("atan", &["Number -> Number"], None),
    ("quotient", &["Int -> Int -> Int"], None),
    ("remainder", &["Int -> Int -> Int"], None),
    ("modulo", &["Int -> Int -> Int"], None),
    ("gcd", &["Int -> Int -> Int"], None),
    ("lcm", &["Int -> Int -> Int"], None),
    ("min", &["Number -> Number -> Number"], None),
    ("max", &["Number -> Number -> Number"], None),
    ("expt", &["Int -> UInt -> Int", "Integer -> UInt -> Integer", "Number -> Number -> Number"], None),
    ("makeRectangular", &["Number -> Number -> Number"], None),
    ("makePolar", &["Number -> Number -> Number"], None),
    ("atan2", &["Number -> Number -> Number"], None),
    ("rationalize", &["Number -> Number -> Number"], None),
    ("while", &["List a -> b -> IO []"], None),
    ("for", &["List a -> b -> IO []"], None),
    ("typeOf", &["a -> Type"], None),
    ("isType", &["a -> b -> Bool"], None),
    ("compile", &["a -> b -> IO []"], None),
    ("parse", &["String -> Dynamic"], None),
    ("exit", &["Int -> IO []"], None),
    ("step", &["Int -> a -> List b"], None),
    ("intrinsics.syntax", &["a -> List Dynamic"], None),
    ("intrinsics.written", &["a -> String"], None),
    ("intrinsics.binding", &["a -> Bool"], None),
    ("intrinsics.yields", &["a -> List b"], None),
    ("intrinsics.runs", &["a -> Bool"], None),
    ("intrinsics.bound", &["a -> b -> List c"], None),
    ("intrinsics.seq", &["a -> b -> b"], None),
    ("intrinsics.range", &["a -> b -> c -> List a"], None),
    ("intrinsics.return", &["a -> m a"], None),
    ("intrinsics.throw", &["a -> m b"], None),
    ("intrinsics.isFunction", &["a -> Bool"], None),
    ("intrinsics.lambda", &["a -> b -> Dynamic"], None),
    ("intrinsics.successor", &["UInt -> UInt"], None),
    ("intrinsics.runFile", &["String -> IO a"], None),
    ("intrinsics.readFileFrom", &["String -> IO String"], None),
    ("intrinsics.parse", &["String -> Dynamic"], None),
    ("fail", &["String -> a"], None),
];

// A signature's type: a variable, a named type given types, a function, or a
// list of a type for each item, [a,b] (the unit [] one of none).
#[derive(Clone)]
enum Sig {
    Var(Rc<str>),
    Name(Rc<str>, Vec<Sig>),
    // A variable given types: map's f a, f any type of one parameter.
    App(Rc<str>, Vec<Sig>),
    Arrow(Box<Sig>, Box<Sig>),
    Items(Vec<Sig>),
}

fn parse_sig(text: &str) -> Option<Sig> {
    let words: Vec<String> = text.replace('(', " ( ").replace(')', " ) ").replace('[', " [ ").replace(']', " ] ").replace(',', " , ").split_whitespace().map(str::to_string).collect();
    let mut at = 0;
    let s = arrow(&words, &mut at)?;
    (at == words.len()).then_some(s)
}
fn arrow(w: &[String], at: &mut usize) -> Option<Sig> {
    let left = applied(w, at)?;
    if w.get(*at).is_some_and(|x| x == "->") {
        *at += 1;
        return Some(Sig::Arrow(Box::new(left), Box::new(arrow(w, at)?)));
    }
    Some(left)
}
fn applied(w: &[String], at: &mut usize) -> Option<Sig> {
    let head = atom(w, at)?;
    let mut args = vec![];
    while w.get(*at).is_some_and(|x| !matches!(x.as_str(), "->" | ")" | "]" | ",")) {
        args.push(atom(w, at)?);
    }
    Some(match head {
        _ if args.is_empty() => head,
        Sig::Name(n, given) if given.is_empty() => Sig::Name(n, args),
        Sig::Var(v) => Sig::App(v, args),
        _ => return None,
    })
}
fn atom(w: &[String], at: &mut usize) -> Option<Sig> {
    let word = w.get(*at)?.clone();
    *at += 1;
    Some(match word.as_str() {
        "(" => {
            let s = arrow(w, at)?;
            *at += 1;
            s
        }
        "[" => {
            let mut items = vec![];
            while w.get(*at)? != "]" {
                items.push(arrow(w, at)?);
                if w.get(*at)? == "," {
                    *at += 1;
                }
            }
            *at += 1;
            Sig::Items(items)
        }
        ")" | "->" | "]" | "," => return None,
        _ if word.starts_with(char::is_lowercase) => Sig::Var(word.into()),
        _ => Sig::Name(word.into(), vec![]),
    })
}
// A signature's parameters and its result.
fn split(s: &Sig) -> (Vec<Sig>, Sig) {
    let (params, result) = parts(s);
    (params.into_iter().cloned().collect(), result.clone())
}
// The parameter at i of a signature that takes this many.
fn parameter(mut s: &Sig, i: usize, count: usize) -> Option<&Sig> {
    let mut found = None;
    let mut at = 0;
    while let Sig::Arrow(p, r) = s {
        if at == i {
            found = Some(&**p);
        }
        at += 1;
        s = r;
    }
    found.filter(|_| at == count)
}
// A signature's parameters and result, borrowed.
fn parts(mut s: &Sig) -> (Vec<&Sig>, &Sig) {
    let mut params = vec![];
    while let Sig::Arrow(p, r) = s {
        params.push(&**p);
        s = r;
    }
    (params, s)
}
// What a call given values only the run knows is to a static run.
pub(super) enum Call {
    // A value without entering it.
    Known(V),
    // Entered, as this entry of the path's calls.
    Entered(usize),
    // An ordinary call.
    Plain,
}
// An argument a call is given: a value the check shows, or one it holds.
pub(super) enum Identity {
    Shown(String),
    Held(V),
}
// A call made: its function, what is known of its arguments' types, and the
// known ones.
pub(super) type Made = ((usize, Vec<String>), Vec<V>, Vec<V>);
// The calls a path has entered, each with the value it gives once that is
// made, by function and by what is known of the arguments' types.
#[derive(Default)]
pub(super) struct Calls {
    values: Vec<Option<V>>,
    alike: HashMap<(usize, Vec<String>), Alike>,
}
#[derive(Default)]
struct Alike {
    // Those not known to be over, with the known values they were given and
    // all they were, and the last one given each arguments.
    open: Vec<(usize, Vec<V>, Vec<V>)>,
    given: HashMap<Vec<Identity>, usize>,
}
impl Eq for Identity {}
impl std::hash::Hash for Identity {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Identity::Shown(text) => text.hash(state),
            Identity::Held(v) => (Rc::as_ptr(v) as *const u8 as usize).hash(state),
        }
    }
}
impl PartialEq for Identity {
    fn eq(&self, other: &Identity) -> bool {
        match (self, other) {
            (Identity::Shown(a), Identity::Shown(b)) => a == b,
            (Identity::Held(a), Identity::Held(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}
fn mentions(s: &Sig, v: &str) -> bool {
    match s {
        Sig::Var(n) => &**n == v,
        Sig::Name(_, args) => args.iter().any(|a| mentions(a, v)),
        Sig::App(f, args) => &**f == v || args.iter().any(|a| mentions(a, v)),
        Sig::Arrow(p, r) => mentions(p, v) || mentions(r, v),
        Sig::Items(items) => items.iter().any(|a| mentions(a, v)),
    }
}

pub(super) fn type_value(name: &str, arguments: Vec<V>) -> V {
    Rc::new(Value::Type(Rc::new(TypeV { name: name.into(), arguments, family: None, choices: vec![], refine: None, counts: None, description: None, read: false })))
}

// Whether a type is a variable, or one given arguments (f a): as written, or
// one the static run made.
pub(super) fn is_variable(t: &TypeV) -> bool {
    t.family.is_none() && (lower(&t.name) || t.name.starts_with('?')) && !matches!(&*t.name, "_" | "$any")
}
// What a function type takes and gives.
fn function_parts(t: &V) -> Option<(V, V)> {
    match &**t {
        Value::Type(u) if &*u.name == "->" && u.family.is_none() => Some((u.arguments[0].clone(), u.arguments[1].clone())),
        _ => None,
    }
}
// A value of a type the static run knows and a value it does not: forcing it
// fails as what only the run knows, carrying the type.
pub(super) fn of_type(t: V) -> V {
    of_term(t, Rc::new(Term::Atom(ATOMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed))))
}
// What forcing a value only the run knows, of a type, fails with.
pub(super) fn unknown_of(t: V) -> Error {
    let mut e = Error::new(Kind::Unknown, "not known before the run", None);
    e.typed = Some(t);
    e.term = Some(fresh_term());
    e
}
// Whether a type is one of several written, Int | Bool.
fn is_union(t: &V) -> bool {
    matches!(&**t, Value::Type(u) if !u.choices.is_empty() && u.refine.is_none())
}
// Whether a type is that of each of its values: a Bool, a String, an Int.
fn own_type(t: &V) -> bool {
    matches!(&**t, Value::Type(u) if u.family.is_none() && u.arguments.is_empty() && u.choices.is_empty() && u.refine.is_none()
        && (matches!(&*u.name, "Bool" | "Char" | "String") || numbers::numeric_type_name(&u.name) && !numbers::NUMERIC_CLASSES.contains(&&*u.name)))
}
// The least and the greatest value of a type of whole numbers, where it has
// them (None: no type of whole numbers).
pub(super) type Range = (Option<i128>, Option<i128>);
fn whole_range(t: &V) -> Option<Range> {
    let Value::Type(u) = &**t else { return None };
    if u.family.is_some() || !u.arguments.is_empty() || !u.choices.is_empty() || u.refine.is_some() {
        return None;
    }
    match &*u.name {
        "Int" | "Integer" => Some((None, None)),
        "UInt" => Some((Some(0), None)),
        "Char" => Some((Some(0), Some(char::MAX as i128))),
        n => {
            let (signed, bits) = n.strip_prefix("UInt").map(|b| (false, b)).or_else(|| n.strip_prefix("Int").map(|b| (true, b)))?;
            let bits: u32 = bits.parse().ok()?;
            Some(if signed { (Some(i128::MIN >> (128 - bits)), Some(i128::MAX >> (128 - bits))) } else { (Some(0), 1i128.checked_shl(bits).filter(|_| bits < 127).map(|n| n - 1)) })
        }
    }
}
fn unshown_in(name: &str) -> Error {
    let name = if name.is_empty() { "the refinement" } else { name };
    unshown(format!("cannot show the value is in {name}")).hint("test it first (x > 0 ? f x : ...), or mark it Dynamic")
}
fn of_term(t: V, term: Rc<Term>) -> V {
    deferred(move |_| {
        let mut e = Error::new(Kind::Unknown, "not known before the run", None);
        e.typed = Some(t);
        e.term = Some(term);
        Err(e)
    })
}

// Which value only the run knows a value is: one of its own (a parameter,
// what an effect gives), or a native given such values (null xs). A value
// the run knows given there is one of its own too. Each term is made once
// (see interned), so two are the same where they are one object, however deep.
#[derive(Debug)]
pub(crate) enum Term {
    Atom(usize),
    // A number, text or other scalar the run knows, as written.
    Known(String),
    Call(Rc<str>, Vec<Rc<Term>>),
}
impl PartialEq for Term {
    fn eq(&self, other: &Term) -> bool {
        std::ptr::eq(self, other)
    }
}
thread_local! {
    // The scalars and calls made, by what they are of; the parts of a call by
    // where they are, which its own hold on them keeps.
    static KNOWN: std::cell::RefCell<HashMap<String, Rc<Term>>> = Default::default();
    static CALLS: std::cell::RefCell<HashMap<(Rc<str>, Vec<usize>), Rc<Term>>> = Default::default();
}
pub(crate) fn known_term(text: String) -> Rc<Term> {
    KNOWN.with(|k| k.borrow_mut().entry(text.clone()).or_insert_with(|| Rc::new(Term::Known(text))).clone())
}
pub(crate) fn call_term(op: &str, args: Vec<Rc<Term>>) -> Rc<Term> {
    let key = (Rc::<str>::from(op), args.iter().map(|a| Rc::as_ptr(a) as usize).collect());
    CALLS.with(|c| c.borrow_mut().entry(key).or_insert_with(|| Rc::new(Term::Call(op.into(), args))).clone())
}
// A check's terms are its own.
pub(crate) fn forget_terms() {
    KNOWN.with(|k| k.borrow_mut().clear());
    CALLS.with(|c| c.borrow_mut().clear());
}
static ATOMS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn fresh_term() -> Rc<Term> {
    Rc::new(Term::Atom(ATOMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)))
}

// Which value a term is, the same on every path of the check: its parts as
// written, each unknown the path made by when it did.
pub(super) fn site_of(t: &Rc<Term>) -> (usize, usize) {
    use std::hash::{Hash, Hasher};
    fn parts(t: &Term, depth: usize, h: &mut std::hash::DefaultHasher) {
        match t {
            Term::Atom(n) => {
                let start = PATH_ATOM.load(std::sync::atomic::Ordering::Relaxed);
                (*n < start, if *n < start { *n } else { n - start }).hash(h)
            }
            Term::Known(x) => x.hash(h),
            Term::Call(op, args) => {
                op.hash(h);
                for a in args.iter().filter(|_| depth > 0) {
                    parts(a, depth - 1, h);
                }
            }
        }
    }
    let mut h = std::hash::DefaultHasher::new();
    parts(t, 6, &mut h);
    let site = h.finish() as usize;
    (site, site)
}
// The first unknown a path makes.
static PATH_ATOM: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub(super) fn start_path() {
    PATH_ATOM.store(ATOMS.load(std::sync::atomic::Ordering::Relaxed), std::sync::atomic::Ordering::Relaxed);
}

// A symbol as a number: its term is its name's call, given nothing.
pub(super) fn symbol_number(name: &str) -> Error {
    let mut e = unknown_of(type_value("Number", vec![]));
    e.term = Some(call_term(name, vec![]));
    e
}
// Whether a term is over a symbol, which no run computes.
fn over_symbol(t: &Term) -> bool {
    matches!(t, Term::Call(_, parts) if parts.is_empty() || parts.iter().any(|p| over_symbol(p)))
}

// What a native needs of its arguments that their types do not say: the
// argument and the condition, which the path's facts must show.
const NEEDS: &[(&str, usize, &str)] = &[
    ("head", 0, "nonempty"), ("tail", 0, "nonempty"),
    ("intrinsics.div", 1, "nonzero"), ("intrinsics.mod", 1, "nonzero"),
    ("quotient", 1, "nonzero"), ("remainder", 1, "nonzero"), ("modulo", 1, "nonzero"),
];
// Natives whose number arguments meet as the numeric tower has them meet:
// two fixed widths do not mix (numbers::widths_mix).
const TOWER: &[&str] = &["intrinsics.add", "intrinsics.sub", "intrinsics.mul", "intrinsics.div", "intrinsics.mod", "intrinsics.pow"];
// Natives whose value, given an argument of a type, is that argument: a
// Bool's truth is the Bool.
const SAME: &[(&str, usize, &str)] = &[("intrinsics.truthy", 0, "Bool")];

// Natives whose value, given whole numbers, is one, and Ints an Int.
const CLOSED: &[&str] = &["abs", "min", "max"];

// A native's signature as typeOf shows it: its first case.
pub(crate) fn shown_signature(name: &str) -> Option<&'static str> {
    SIGNATURES.iter().find(|(n, ..)| *n == name).and_then(|(_, cases, _)| cases.first().copied())
}

// A type variable's number (?3 is 3).
pub(super) fn var_id(t: &V) -> Option<usize> {
    match &**t {
        Value::Type(u) if u.family.is_none() && u.arguments.is_empty() => u.name.strip_prefix('?').and_then(|n| n.parse().ok()),
        _ => None,
    }
}

impl Engine {
    // A type variable no use has decided yet.
    pub(super) fn fresh_var(&mut self) -> V {
        let Some(c) = &mut self.checking else { return type_named("_") };
        c.vars.push(None);
        Rc::new(Value::Type(Rc::new(TypeV { name: format!("?{}", c.vars.len() - 1).into(), arguments: vec![], family: None, choices: vec![], refine: None, counts: None, description: None, read: true })))
    }
    // Whether a type agrees with one of several a variable may be: one is
    // within the other, or both are numbers (which convert).
    fn compatible(&mut self, t: &V, allowed: &[V]) -> Result<bool> {
        let number = type_named("Number");
        for a in allowed {
            let a = self.decided_type(a);
            if var_id(&a).is_some() || self.within(t, &a)? || self.within(&a, t)? {
                return Ok(true);
            }
            let (x, y) = (self.base_type(t)?, self.base_type(&a)?);
            if self.within(&x, &number)? && self.within(&y, &number)? {
                return Ok(true);
            }
            if let (Some(i), Some(j)) = (self.item_type(t)?, self.item_type(&a)?) {
                if self.compatible(&i, &[j])? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    // Where the bindings of variables stand, to undo to.
    fn var_mark(&self) -> usize {
        self.checking.as_ref().map_or(0, |c| c.trail.len())
    }
    // The variables as they stood at a mark (those made since stay theirs,
    // undecided, so a later variable never takes another's number).
    fn var_undo(&mut self, mark: usize) {
        if let Some(c) = &mut self.checking {
            while c.trail.len() > mark {
                let (id, old) = c.trail.pop().unwrap();
                if let Some(slot) = c.vars.get_mut(id) {
                    *slot = old;
                }
            }
        }
    }
    // The bindings made since a mark, each variable with what it holds now.
    fn var_changes(&self, mark: usize) -> Vec<(usize, V)> {
        let Some(c) = &self.checking else { return vec![] };
        let mut out: Vec<(usize, V)> = vec![];
        for (id, _) in &c.trail[mark.min(c.trail.len())..] {
            if out.iter().any(|(i, _)| i == id) {
                continue;
            }
            if let Some(Some(v)) = c.vars.get(*id) {
                out.push((*id, v.clone()));
            }
        }
        out
    }

    // Whether a program's to instance converts a value of a type held to
    // another (to Int East = 1 makes East : Int 1, and says nothing of text):
    // its parameters take them.
    fn declares_conversion(&mut self, t: &V, held: &V, v: &V) -> Result<bool> {
        let joined = self.attachments.get(&FnKey::Native("to".into())).cloned().unwrap_or_default();
        for (g, _, _) in joined {
            if let Value::Clauses(cf, _) = &*g {
                for c in &cf.clauses {
                    let Some(p) = c.params.first() else { continue };
                    let mut binds = vec![];
                    if !self.matches(p, t, &cf.env, &mut binds).unwrap_or(true) {
                        continue;
                    }
                    let Some(q) = c.params.get(1) else { return Ok(true) };
                    let refused = self.typed_apart(q, v, &cf.env)? || match self.parameter_type(q, &cf.env)? {
                        Some((_, taken)) => !self.reaches(held, &taken, false)?,
                        None => false,
                    };
                    if !refused {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    // The types a one-of variable may be, while no use has decided it.
    fn allowed_types(&self, t: &V) -> Option<Vec<V>> {
        let id = var_id(&self.decided_type(t))?;
        self.checking.as_ref()?.allowed.get(&id).cloned()
    }

    // A type with its variables, where decided, as what they turned out to be.
    pub(super) fn decided_type(&self, t: &V) -> V {
        let mut t = t.clone();
        while let Some(id) = var_id(&t) {
            match self.checking.as_ref().and_then(|c| c.vars.get(id).cloned().flatten()) {
                Some(bound) => t = bound,
                None => break,
            }
        }
        t
    }
    fn bind_var(&mut self, id: usize, t: V) {
        // (_ takes any value: it decides nothing.)
        if var_id(&t) == Some(id) || is_named(&t, "_") {
            return;
        }
        if let Some(c) = &mut self.checking {
            if let Some(slot) = c.vars.get_mut(id) {
                let old = std::mem::replace(slot, Some(t));
                c.trail.push((id, old));
            }
        }
    }

    // The values a scope (up to stop) binds that nothing has read: each is
    // computed now, as typing reads all code, and a type it cannot have is
    // the program's error. What only its value fails at (head [], a budget
    // spent, what the run alone knows) is no error: a value nothing reads
    // never runs.
    pub(super) fn check_unforced(&mut self, scope: &Env, stop: &Env) -> Result<()> {
        if self.checking.is_none() {
            return Ok(());
        }
        // (Each is computed apart, the binding left as it was: what it reads
        // of a cell is read where the program reads it.)
        let mut waiting: Vec<(E, Env)> = vec![];
        let mut s = Some(scope.clone());
        while let Some(sc) = s {
            if Rc::ptr_eq(&sc, stop) {
                break;
            }
            for v in sc.vars.borrow().values() {
                if let Value::Thunk(cell, _) = &**v {
                    if let Thunk::Pending(e, env) = &*cell.borrow() {
                        // (Once a path: a block run again computes what it
                        // computed, of the same types.)
                        if self.checking.as_mut().is_some_and(|c| c.unforced.insert(Rc::as_ptr(e) as usize)) {
                            waiting.push((e.clone(), env.clone()));
                        }
                    }
                }
            }
            s = sc.parent.clone();
        }
        for (expr, env) in waiting {
            let was = self.checking.as_ref().is_some_and(|c| c.unknown);
            let budget = self.budget;
            let outer = self.checking.as_mut().map(|c| c.together.enter());
            let r = self.with_steps(UNFORCED_STEPS, |e| e.eval(&expr, &env).and_then(|v| e.force(&v)));
            if let Some(outer) = outer {
                self.left(outer, &expr, &env, None, r.as_ref());
            }
            if let (Some(b), Some(after)) = (budget, self.budget) {
                self.budget = Some(b.min(after));
            }
            let unknown = self.checking.as_ref().is_some_and(|c| c.unknown);
            if let Some(c) = &mut self.checking {
                c.unknown = was;
            }
            if let Err(e) = r {
                if e.kind == Kind::Runtime && !unknown && e.of_types() {
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    // What a probed function's parameter holds: a value of the type written
    // with it, or of a variable its uses decide; None for a pattern that
    // takes a value apart.
    pub(super) fn parameter_type(&mut self, p: &Pattern, env: &Env) -> Result<Option<(Rc<str>, V)>> {
        let written = match p {
            Pattern::Var(n) => {
                let t = self.fresh_var();
                return Ok(Some((n.clone(), t)));
            }
            Pattern::Schema { type_, value, .. } => match &**value {
                Pattern::Var(n) => match self.eval(type_, env).and_then(|t| Ok(self.function_type(&t)?.unwrap_or(t))) {
                    Ok(t) => Some((n.clone(), t)),
                    Err(_) => None,
                },
                _ => None,
            },
            Pattern::TypeBind { name, value } => match (&**value, env.get(name)) {
                (Pattern::Var(n), Some(t)) => Some((n.clone(), t)),
                _ => None,
            },
            // ((List Int) xs: the type's head given its written arguments.)
            Pattern::Constr { tag, args, typed: true, .. } => match args.split_last() {
                Some((Pattern::Var(n), types)) => match env.get(tag) {
                    Some(mut t) => {
                        for a in types {
                            let Some(arg) = self.type_argument(a, env)? else { return Ok(None) };
                            t = match self.apply_value(&t, arg) {
                                Ok(x) => x,
                                Err(_) => return Ok(None),
                            };
                        }
                        Some((n.clone(), t))
                    }
                    None => None,
                },
                _ => None,
            },
            _ => None,
        };
        let Some((n, t)) = written else { return Ok(None) };
        let Ok(t) = self.force(&t) else { return Ok(None) };
        let typed = matches!(&*t, Value::Type(_) | Value::Record(_) | Value::Cons(..)) && self.is_type_value(&t)?;
        Ok(typed.then_some((n, t)))
    }

    // A type written as an argument in a typed pattern: List Int in
    // ((Option (List Int)) x).
    fn type_argument(&mut self, p: &Pattern, env: &Env) -> Result<Option<V>> {
        Ok(match p {
            Pattern::Constr { tag, args, .. } => {
                let Some(mut t) = env.get(tag) else { return Ok(None) };
                for a in args {
                    let Some(a) = self.type_argument(a, env)? else { return Ok(None) };
                    t = match self.apply_value(&t, a) {
                        Ok(t) => t,
                        Err(_) => return Ok(None),
                    };
                }
                Some(t)
            }
            Pattern::Wildcard => Some(type_named("_")),
            // (A parameter before this one is itself, any other name a
            // variable.)
            Pattern::Var(v) => {
                let held = env.vars.borrow().get(v).cloned();
                Some(match held.map(|x| (self.force(&x), x)) {
                    Some((Ok(_), x)) => x,
                    Some((Err(e), x)) if e.term.is_some() => x,
                    _ => self.fresh_var(),
                })
            }
            Pattern::Int(k) => Some(num(Numeric::Int(k.clone()))),
            _ => None,
        })
    }

    // (Read once: a native's every call asks it.)
    // Whether a native takes a number as its argument at i.
    pub(super) fn takes_number(name: &str, i: usize) -> bool {
        Engine::signature(name).is_some_and(|cases| cases.iter().any(|c| matches!(parts(c).0.get(i), Some(Sig::Name(n, _)) if &**n == "Number")))
    }
    fn signature(name: &str) -> Option<Rc<Vec<Sig>>> {
        thread_local! {
            static READ: std::cell::RefCell<FastMap<Rc<str>, Option<Rc<Vec<Sig>>>>> = Default::default();
        }
        if let Some(known) = READ.with(|r| r.borrow().get(name).cloned()) {
            return known;
        }
        let read = SIGNATURES.iter().find(|(n, ..)| *n == name).and_then(|(_, cases, _)| {
            let parsed: Vec<Sig> = cases.iter().filter_map(|c| parse_sig(c)).collect();
            (parsed.len() == cases.len()).then(|| Rc::new(parsed))
        });
        READ.with(|r| r.borrow_mut().insert(name.into(), read.clone()));
        read
    }

    // What an effect gives a static run: a value of its result's type.
    pub(super) fn typed_effect(&mut self, name: &str) -> Result<IoStep> {
        if let Some(cases) = Engine::signature(name) {
            if let (params, Sig::Name(io, r)) = split(&cases[0]) {
                if params.is_empty() && &*io == "IO" && r.len() == 1 {
                    if let Some(t) = self.instantiate(&r[0], &[]) {
                        return Ok(IoStep::Done(of_type(t)));
                    }
                }
            }
        }
        Err(self.unknown())
    }

    // A native's call that met a value the static run does not know: the
    // value its signature gives, or the type error no case fitting is. An
    // argument of a union type is used as every type it may be: each member
    // gives a result, the call's is their union, and one no case takes is
    // the error.
    pub(super) fn typed_call(&mut self, name: &str, args: &[V], met: Error) -> Result<Step> {
        if let Some(v) = self.told_by_type(name, args)? {
            return Ok(Step::Val(v));
        }
        // (A call that fails, a budget spent midway too, decides no variable:
        // what it tried is undone.)
        let mark = self.var_mark();
        let r = self.typed_case(name, args, met);
        if r.is_err() {
            self.var_undo(mark);
        }
        r
    }
    fn typed_case(&mut self, name: &str, args: &[V], met: Error) -> Result<Step> {
        let Some(cases) = Engine::signature(name) else { return Err(untyped(met)) };
        // (A record written after one only the run knows: a name nothing
        // binds is that one's field, of a type its use decides.)
        let mut args = args.to_vec();
        if let Some((e, env)) = (name == "intrinsics.append").then(|| self.written_record(&args[1])).flatten() {
            let mut names = vec![];
            names_unbound(&e, &env, &mut names);
            let here = scope(Some(&env), false);
            for (n, _) in names {
                here.set(&n, of_term(self.fresh_var(), fresh_term()));
            }
            args[1] = thunk(&e, &here);
        }
        let args = &args[..];
        let cases: Vec<(Vec<Sig>, Sig)> = cases.iter().map(split).filter(|(p, _)| p.len() == args.len()).collect();
        // (The arguments some case reads: a function's parameter, or a
        // variable nothing else reads, takes any argument, unread.)
        let mut types: Vec<Option<V>> = vec![None; args.len()];
        for i in 0..args.len() {
            let read = cases.iter().any(|(params, result)| match &params[i] {
                Sig::Arrow(..) => false,
                Sig::Var(v) => params.iter().enumerate().any(|(j, q)| j != i && mentions(q, v)) || mentions(result, v),
                _ => true,
            });
            if read {
                let Some(t) = self.argument_type(&args[i])? else { return Err(untyped(met)) };
                types[i] = Some(t);
            }
        }
        // (A function's parameter takes a function, or what may be one.)
        let mut functional: Vec<bool> = vec![true; args.len()];
        for i in 0..args.len() {
            if cases.iter().any(|(params, _)| matches!(params[i], Sig::Arrow(..))) {
                functional[i] = match self.force(&args[i]) {
                    Ok(x) => matches!(&*x, Value::Closure { .. } | Value::Clauses(..) | Value::Native(..)) || self.through_dynamic(&args[i])?,
                    Err(e) if e.kind == Kind::Unknown => match e.0.typed.map(|t| self.decided_type(&t)) {
                        Some(t) => var_id(&t).is_some() || is_dynamic(&t) || matches!(&*t, Value::Type(u) if &*u.name == "->" || u.description.is_some()),
                        None => true,
                    },
                    Err(_) => true,
                };
            }
        }
        // (Numbers of two fixed widths do not mix, as the run has it.)
        if TOWER.contains(&name) {
            if let [Some(a), Some(b)] = types.as_slice() {
                let (a, b) = (self.decided_type(a), self.decided_type(b));
                if let (Value::Type(x), Value::Type(y)) = (&*a, &*b) {
                    if x.family.is_none() && y.family.is_none() && numbers::numeric_type_name(&x.name) && numbers::numeric_type_name(&y.name) {
                        numbers::widths_mix(Some(&x.name), Some(&y.name))?;
                    }
                }
            }
        }
        // (Each combination of members: a union's, every one of which must
        // be taken, and a one-of variable's, of which the call takes those it
        // can. The flag: whether the combination holds a one-of member.)
        let mut combinations: Vec<(Vec<Option<V>>, bool)> = vec![(vec![], false)];
        let mut open = false;
        for (i, t) in types.iter().enumerate() {
            let (members, one_of) = match t {
                Some(t) => match (&**t, self.allowed_types(t)) {
                    (_, Some(members)) => (members.into_iter().map(Some).collect(), true),
                    (Value::Type(u), None) if !u.choices.is_empty() && u.refine.is_none() && !cases.iter().all(|(p, _)| matches!(p[i], Sig::Var(_))) => (u.choices.iter().map(|c| Some(c.clone())).collect(), false),
                    _ => {
                        open |= var_id(t).is_some();
                        (vec![Some(t.clone())], false)
                    }
                },
                None => (vec![None], false),
            };
            combinations = combinations.into_iter().flat_map(|(c, o)| members.iter().map(move |m| {
                let mut c = c.clone();
                c.push(m.clone());
                (c, o || one_of)
            })).collect();
            if combinations.len() > COMBINATIONS {
                return Err(untyped(met));
            }
        }
        let mut results: Vec<(bool, V)> = vec![];
        // (Each case is tried on the type variables as they stand; the one
        // case that fits decides them, several leave them open.)
        let mark = self.var_mark();
        let mut decided: Vec<Vec<(usize, V)>> = vec![];
        let mut refused: Option<Error> = None;
        let mut chosen = false;
        for (combination, one_of) in combinations {
            open |= one_of;
            let found = results.len();
            let every = combination.iter().any(|t| t.as_ref().is_some_and(|t| is_dynamic(t) || var_id(&self.decided_type(t)).is_some()));
            let mut refuses = 0;
            let mut known: Vec<(Rc<str>, V)> = vec![];
            for (n, (params, result)) in cases.iter().enumerate() {
                // (Each case tried is work the check's budget counts.)
                self.tick()?;
                self.var_undo(mark);
                let mut binds: Vec<(Rc<str>, V)> = vec![];
                let mut fits = true;
                let mut at = 0;
                for (i, (p, t)) in params.iter().zip(&combination).enumerate() {
                    at = i;
                    if matches!(p, Sig::Arrow(..)) {
                        if !functional[i] {
                            fits = false;
                            break;
                        }
                        continue;
                    }
                    // (Type a takes a type, which a then is: to String x is a
                    // String.)
                    if let Sig::Name(n, given) = p {
                        if let ("Type", [Sig::Var(a)]) = (&**n, given.as_slice()) {
                            match self.force(&args[i]) {
                                Ok(x) if matches!(&*x, Value::Type(_)) && !self.refines(&x)? => binds.push((a.clone(), x)),
                                _ => return Err(untyped(met)),
                            }
                            continue;
                        }
                    }
                    let Some(t) = t else { continue };
                    // (A type that fails to be worked out, as an item nothing
                    // reads may, is no type the call is known by.)
                    let Ok(fit) = self.fits(t, p, &mut binds) else { return Err(untyped(met)) };
                    // (An Int the path shows not to be negative is a UInt.)
                    let shown = |e: &mut Engine| matches!(p, Sig::Name(n, _) if &**n == "UInt") && matches!(e.within(t, &type_named("Int")), Ok(true)) && e.number_shown(&type_named("UInt"), &args[i]);
                    if !fit && !shown(self) {
                        fits = false;
                        break;
                    }
                }
                if !fits {
                    if n == 0 {
                        refuses = at;
                        known = binds;
                    }
                    continue;
                }
                // (A function given, applied to values of the types its
                // parameter takes, gives the type it returns: map f xs of a
                // List Float is a list of what f gives a Float.)
                for (i, p) in params.iter().enumerate() {
                    if !matches!(p, Sig::Arrow(..)) {
                        continue;
                    }
                    let given = self.function_result(&args[i], p, &binds)?;
                    // (What is given back to the function grows as it goes:
                    // foldl's accumulator, its seed's type before the first.)
                    let (froms, to) = parts(p);
                    if let Sig::Var(v) = to {
                        if let Some(at) = binds.iter().position(|(n, _)| n == v).filter(|_| froms.iter().any(|f| mentions(f, v))) {
                            let seed = binds[at].1.clone();
                            binds[at].1 = self.grown(&seed, given.map(|(t, _)| t))?;
                            continue;
                        }
                    }
                    if let Some(given) = given {
                        let fit = match self.fits(&given.0, &given.1, &mut binds) {
                            Err(e) => self.decided_failure::<()>(e)?.is_some(),
                            Ok(fit) => fit,
                        };
                        if !fit {
                            refuses = if n == 0 { i } else { refuses };
                            fits = false;
                            break;
                        }
                    }
                }
                if !fits {
                    continue;
                }
                let io = matches!(result, Sig::Name(n, r) if &**n == "IO" && r.len() == 1);
                let made = match result {
                    Sig::Name(_, r) if io => self.instantiate(&r[0], &binds),
                    r => self.instantiate(r, &binds),
                };
                let Some(made) = made else { return Err(untyped(met)) };
                let made = self.decided_type(&made);
                results.push((io, made));
                decided.push(self.var_changes(mark));
                // (Given a Dynamic, or a variable no use has decided, every
                // case it may fit gives the result: the run, or the call,
                // takes one.)
                if !every {
                    break;
                }
            }
            if results.len() == found {
                self.var_undo(mark);
                // (No case takes these types: as the run's failure names them.)
                let mut shown = vec![];
                for (i, t) in combination.iter().enumerate() {
                    let t = match t {
                        Some(t) => t.clone(),
                        None => match self.argument_type(&args[i])? {
                            Some(t) => t,
                            None => return Err(untyped(met)),
                        },
                    };
                    shown.push(show::render(self, &t, false)?);
                }
                // (As the arguments before it decide it: HashMap String String.)
                let wanted = match cases.first().and_then(|(p, _)| p.get(refuses)) {
                    Some(p) => sig_text(&self.decided_sig(p, &known)?),
                    None => String::new(),
                };
                let type_of = |i: usize| shown.get(i).map_or("", |s| s.as_str());
                let wording = SIGNATURES.iter().find(|(n, ..)| *n == name).and_then(|(_, _, w)| *w);
                let e = match wording {
                    Some(w) => mistyped(w.replace("{0}", type_of(0)).replace("{1}", type_of(1))),
                    None => unfit(type_of(refuses), &wanted),
                };
                let e = self.refused(e, &args[..combination.len().min(args.len())]);
                // (A one-of member the call cannot take is one it does not
                // choose; a union's member it cannot take is the error.)
                if !one_of {
                    // (A symbol stands for a number: x + 1 and sin x are the
                    // terms they are.)
                    let mut numbers = args.to_vec();
                    let mut replaced = false;
                    let symbol_of = |t: &V| match &**t {
                        Value::Type(u) => u.family.clone().filter(|f| symbol(&f.def)),
                        _ => None,
                    };
                    for (i, t) in combination.iter().enumerate() {
                        if let Some(f) = t.as_ref().and_then(symbol_of).filter(|_| Engine::takes_number(name, i)) {
                            let name = f.name.clone();
                            numbers[i] = deferred(move |_| Err(symbol_number(&name)));
                            replaced = true;
                        }
                    }
                    if replaced {
                        if let Ok(made) = self.typed_case(name, &numbers, met) {
                            return Ok(made);
                        }
                    }
                    return Err(e);
                }
                refused.get_or_insert(e);
            } else {
                chosen = true;
            }
        }
        if !chosen {
            if let Some(e) = refused {
                return Err(e);
            }
        }
        self.var_undo(mark);
        match decided.len() {
            1 => {
                for (id, v) in decided.pop().unwrap() {
                    self.bind_var(id, v);
                }
            }
            _ => {
                // (Several cases take an open variable: it is one of the types
                // they took it as, x + 1 a number or a list, so a use taking
                // it as none of them is the error.)
                let mut narrowed: Vec<(usize, Vec<V>)> = vec![];
                if let Some(first) = decided.first() {
                    for (id, _) in first {
                        let taken: Vec<V> = decided.iter().filter_map(|d| d.iter().find(|(i, _)| i == id).map(|(_, v)| v.clone())).collect();
                        if taken.len() == decided.len() {
                            narrowed.push((*id, taken));
                        }
                    }
                }
                for (id, taken) in narrowed {
                    let kept = match self.checking.as_ref().and_then(|c| c.allowed.get(&id).cloned()) {
                        Some(old) => {
                            let mut kept = vec![];
                            for t in taken {
                                if self.compatible(&t, &old)? {
                                    kept.push(t);
                                }
                            }
                            kept
                        }
                        None => taken,
                    };
                    if let Some(c) = &mut self.checking {
                        c.allowed.insert(id, kept);
                    }
                }
            }
        }
        if results.is_empty() {
            return Err(untyped(met));
        }
        self.check_needs(name, args)?;
        // (The value is the native given these: null xs is a term of its own.)
        let same: Vec<(usize, &str)> = SAME.iter().filter(|(n, ..)| *n == name).map(|(_, i, t)| (*i, *t)).collect();
        let mut terms = vec![];
        for a in args {
            terms.push(self.argument_term(a));
        }
        let mut term = call_term(name, terms.clone());
        for (i, t) in same {
            if let Some(a) = args.get(i) {
                if self.argument_type(a)?.is_some_and(|a| is_named(&self.decided_type(&a), t)) {
                    term = terms[i].clone();
                }
            }
        }
        let io = results[0].0;
        let mut all: Vec<V> = results.into_iter().map(|(_, t)| t).collect();
        if CLOSED.contains(&name) {
            for t in ["Int", "Integer"].map(type_named) {
                let mut closed = true;
                for a in types.iter().flatten() {
                    let a = self.decided_type(a);
                    closed = closed && var_id(&a).is_none() && self.within(&a, &t)?;
                }
                if closed {
                    all = vec![t];
                    break;
                }
            }
        }
        // (Several results an open variable leaves to choose between are one
        // of them, which the call decides: each kept, an Int not lost in a
        // Number, as the value may be the Int.)
        let mut distinct: Vec<V> = vec![];
        for t in &all {
            let mut seen = false;
            for d in &distinct {
                if self.within(t, d)? && self.within(d, t)? {
                    seen = true;
                    break;
                }
            }
            if !seen {
                distinct.push(t.clone());
            }
        }
        let made = if open && distinct.len() > 1 {
            // (Past a few, the choices constrain too little to be worth
            // their combinations: any type then.)
            let v = self.fresh_var();
            if let (Some(id), Some(c), true) = (var_id(&v), &mut self.checking, distinct.len() <= ONE_OF) {
                c.allowed.insert(id, distinct);
            }
            v
        } else {
            self.union_of(all)?
        };
        Ok(if io { self.action(move |_| Ok(IoStep::Done(of_type(made.clone())))) } else { Step::Val(self.held(made, term)) })
    }

    // The term of a value: its own where only the run knows it, a scalar the
    // run knows as written, else a new one.
    fn argument_term(&mut self, a: &V) -> Rc<Term> {
        match self.force(a) {
            Err(e) if e.kind == Kind::Unknown => {
                let term = e.0.term.unwrap_or_else(fresh_term);
                if let Some(range) = e.0.typed.map(|t| self.decided_type(&t)).and_then(|t| whole_range(&t)) {
                    if let Some(c) = &mut self.checking {
                        c.whole.insert(Rc::as_ptr(&term) as usize, (term.clone(), range));
                    }
                }
                term
            }
            Ok(x) if matches!(&*x, Value::Num(..) | Value::Str(..) | Value::Char(_) | Value::Bool(_)) => match show::render(self, &x, false) {
                Ok(text) => known_term(text),
                Err(_) => fresh_term(),
            },
            // (What holds parts is what they are, so what is made of a
            // parameter's is known to be: a list of a length the run counts,
            // that long; any other, its first item and more.)
            Ok(x) if matches!(&*x, Value::Nil | Value::Cons(..) | Value::Record(_) | Value::Variant { .. }) => {
                let was = self.checking.as_ref().is_some_and(|c| c.unknown);
                let count = self.with_steps(300, |e| e.finite_length(&x)).ok().flatten();
                let t: Result<Rc<Term>> = self.with_steps(300, |e| {
                    let (name, mut terms, parts): (String, Vec<Rc<Term>>, Vec<V>) = match &*x {
                        Value::Nil | Value::Cons(..) => match (count, &*x) {
                            (Some(n), _) => ("$sized".into(), vec![known_term(n.to_string())], e.elements(&x)?),
                            (None, Value::Cons(h, _)) => ("$list".into(), vec![fresh_term()], vec![h.clone()]),
                            (None, _) => return Ok(fresh_term()),
                        },
                        Value::Record(fields) => (format!("$record {}", fields.iter().map(|(k, _)| &**k).collect::<Vec<_>>().join(" ")), vec![], fields.iter().map(|(_, v)| v.clone()).collect()),
                        Value::Variant { tag, fields, .. } => (format!("$made {tag}"), vec![], fields.clone()),
                        _ => return Ok(fresh_term()),
                    };
                    terms.extend(parts.iter().map(|p| e.argument_term(p)));
                    Ok(call_term(&name, terms))
                });
                if let Some(c) = &mut self.checking {
                    c.unknown = was;
                }
                t.unwrap_or_else(|_| fresh_term())
            }
            // (A function is its code where it was written: x -> x > 1 made
            // again in the same scope is the same function.)
            Ok(x) => match &*x {
                Value::Closure { body, env, .. } => known_term(format!("{:p}/{:p}", Rc::as_ptr(body), Rc::as_ptr(env))),
                Value::Clauses(cf, applied) if applied.is_empty() => known_term(format!("{:p}", Rc::as_ptr(cf))),
                _ => fresh_term(),
            },
            _ => fresh_term(),
        }
    }

    // A value only the run knows applied (a record's field, a function
    // parameter called): the term of the two, of a type its own, the same
    // each time (event.files read twice is one list).
    pub(super) fn typed_application(&mut self, met: &Error, arg: &V) -> Result<V> {
        // (One of a function type takes what the type does and gives what it
        // says, as a function given the type is held to it.)
        if let Some((from, to)) = met.typed.as_ref().and_then(|t| function_parts(&self.decided_type(t))) {
            let t = self.fresh_var();
            let target = of_term(t, met.term.clone().unwrap_or_else(fresh_term));
            let held = Rc::new(Value::Native(Native { kind: NativeKind::Contract { target, from, to }, arity: 1 }, vec![]));
            return self.apply_value(&held, arg.clone());
        }
        // (A String and a list take an index.)
        let mut result = None;
        if let Some(t) = met.typed.as_ref().map(|t| self.decided_type(t)) {
            if self.argument_type(arg)?.is_some_and(|a| is_named(&self.decided_type(&a), "Int")) {
                result = self.item_type(&t)?;
            }
        }
        let Some(f) = met.term.clone() else { return Ok(of_type(self.fresh_var())) };
        let term = call_term("$apply", vec![f, self.argument_term(arg)]);
        let known = self.checking.as_ref().and_then(|c| c.applied.iter().find(|(t, _)| **t == *term).map(|(_, v)| v.clone()));
        let t = match known {
            Some(t) => t,
            None => {
                let t = result.unwrap_or_else(|| self.fresh_var());
                if let Some(c) = &mut self.checking {
                    c.applied.push((term.clone(), t.clone()));
                }
                t
            }
        };
        Ok(of_term(t, term))
    }

    pub(super) fn is_bool_type(&self, t: &V) -> bool {
        is_named(&self.decided_type(t), "Bool")
    }

    // A call given values only the run knows. Made again with the same types
    // while that call is computing, it is a value of a type of its own:
    // recursion on what the run alone knows would never reach its base case.
    // (Made while an argument of that call is computed, it is no recursion:
    // its caller wrote it, larger a (larger b c).)
    // (What is known is of the same types then too: rev [] xs calls
    // rev [x] xs, whose accumulator is no longer empty.)
    // Made again with the same arguments after, it is the value that call
    // gave (mag v > 1 ? 1 / mag v : 0 divides by the Float it compared).
    // Otherwise it is entered, and recorded unless only looking.
    pub(super) fn repeated_call(&mut self, function: usize, args: &[V]) -> Result<Call> {
        if self.checking.is_none() {
            return Ok(Call::Plain);
        }
        let mut shapes = vec![];
        let mut unknown = false;
        let mut shown = vec![];
        for a in args {
            // (Looking, not deciding: an argument the function never reads
            // may fail or never finish, which is no failure here.)
            let was = self.checking.as_ref().is_some_and(|c| c.unknown);
            let budget = self.budget;
            let forced = self.with_steps(LOOK_STEPS, |e| e.look(a));
            if let (Some(b), Some(after)) = (budget, self.budget) {
                self.budget = Some(b.min(after));
            }
            if let Some(c) = &mut self.checking {
                c.unknown = was;
            }
            match forced {
                Err(e) if e.kind == Kind::Unknown && e.typed.is_some() => {
                    unknown = true;
                    let t = self.decided_type(&e.0.typed.unwrap());
                    // (A variable is one shape, _, whatever it may be: n and
                    // n - 1 of an open n repeat the call.)
                    shapes.push(show::render(self, &t, false)?);
                }
                Err(e) if e.kind == Kind::Unknown => {
                    unknown = true;
                    shapes.push("unknown".into());
                }
                other => {
                    shapes.push("=".into());
                    shown.extend(other);
                }
            }
        }
        if !unknown {
            return Ok(Call::Plain);
        }
        let same: Vec<Identity> = args.iter().map(|a| self.identity(a)).collect();
        let Some(c) = &mut self.checking else { return Ok(Call::Plain) };
        let looking = c.looking;
        let key = (function, shapes);
        let Calls { values, alike } = &mut c.entered;
        let calls = alike.entry(key.clone()).or_default();
        let state = |n: &usize| match &values[*n] {
            Some(v) => match &**v {
                Value::Thunk(cell, _) => match &*cell.borrow() {
                    Thunk::Busy => (true, false),
                    Thunk::Done(_) => (false, true),
                    _ => (false, false),
                },
                _ => (false, true),
            },
            None => (true, false),
        };
        let computing = |a: &V| matches!(&**a, Value::Thunk(cell, _) if matches!(&*cell.borrow(), Thunk::Busy));
        calls.open.retain(|(n, ..)| !state(n).1);
        let open = calls.open.iter().filter(|(n, ..)| state(n).0).map(|(_, shown, args)| (shown, args));
        let given = c.spine.iter().flatten().filter(|(k, ..)| *k == key).map(|(_, shown, args)| (shown, args));
        let busy: Vec<Vec<V>> = open.chain(given).filter(|(_, args)| !args.iter().any(computing)).map(|(shown, _)| shown.clone()).collect();
        if !busy.is_empty() && self.alike_types(&busy, &shown) {
            // (Still that function given these: what is asked of it is
            // asked of them.)
            let terms = args.iter().map(|a| self.argument_term(a)).collect();
            let t = self.fresh_var();
            return Ok(Call::Known(of_term(t, call_term(&format!("${function}"), terms))));
        }
        let Some(c) = &mut self.checking else { return Ok(Call::Plain) };
        let Calls { values, alike } = &mut c.entered;
        let calls = alike.entry(key.clone()).or_default();
        if let Some(v) = calls.given.get(&same).and_then(|n| values[*n].clone()) {
            return Ok(Call::Known(v));
        }
        if looking {
            return Ok(Call::Plain);
        }
        if let Some(spine) = &mut c.spine {
            spine.push((key, shown.clone(), args.to_vec()));
        }
        values.push(None);
        calls.open.push((values.len() - 1, shown, args.to_vec()));
        calls.given.insert(same, values.len() - 1);
        Ok(Call::Entered(values.len() - 1))
    }
    // A part of a list read through, forced: a call that gave an earlier part,
    // made again for this one with arguments of the same types, is still
    // that call (zw (x :: xs) = x :: zw xs over a list only the run knows
    // would be read for ever).
    pub(super) fn force_spine(&mut self, v: &V, spine: &mut Vec<Made>) -> Result<V> {
        let was = self.checking.as_mut().map(|c| c.spine.replace(std::mem::take(spine)));
        let r = self.force(v);
        if let (Some(c), Some(was)) = (&mut self.checking, was) {
            *spine = std::mem::replace(&mut c.spine, was).unwrap_or_default();
        }
        r
    }
    // Whether values are of the types of those one of these calls was given.
    fn alike_types(&mut self, calls: &[Vec<V>], shown: &[V]) -> bool {
        let shapes = |e: &mut Engine, vs: &[V]| -> Vec<String> { vs.iter().map(|v| {
            let t = e.argument_type(v).ok().flatten();
            t.map_or("_".into(), |t| e.type_shape(&t, 0))
        }).collect() };
        if shown.is_empty() {
            return true;
        }
        let given = shapes(self, shown);
        calls.iter().any(|c| shapes(self, c) == given)
    }
    // A type, whatever the length of the lists in it. (Within a few levels: a
    // recursion may nest its accumulator without end, f [acc].)
    fn type_shape(&mut self, t: &V, depth: usize) -> String {
        let t = self.decided_type(t);
        if depth == 3 {
            return "_".into();
        }
        let mut parts = std::collections::BTreeSet::new();
        let mut at = t.clone();
        for _ in 0..300 {
            let Value::Cons(h, rest) = &*at.clone() else { break };
            let item = self.part_known(h).unwrap_or_else(|_| h.clone());
            parts.insert(self.type_shape(&item, depth + 1));
            match self.force(rest) {
                Ok(rest) => at = rest,
                Err(_) => break,
            }
        }
        match parts.is_empty() {
            true => show::render(self, &t, false).unwrap_or("_".into()),
            false => format!("List {parts:?}"),
        }
    }
    // What a function argument gives values of the types a signature's
    // function parameter takes, where they are decided: its result's type,
    // with the signature's result to fit it to. None where they are open or
    // what it gives is not known; a type error it makes is the call's.
    fn function_result(&mut self, f: &V, p: &Sig, binds: &[(Rc<str>, V)]) -> Result<Option<(V, Sig)>> {
        // (Once, not inside another's: a function given calls that apply
        // functions in turn.)
        if self.checking.as_ref().is_none_or(|c| c.applying) || !matches!(self.force(f).as_deref(), Ok(Value::Closure { .. } | Value::Clauses(..) | Value::Native(..))) {
            return Ok(None);
        }
        if let Some(c) = &mut self.checking {
            c.applying = true;
        }
        let r = self.with_steps(APPLY_STEPS, |e| e.function_result_now(f, p, binds));
        if let Some(c) = &mut self.checking {
            c.applying = false;
        }
        r
    }
    fn function_result_now(&mut self, f: &V, p: &Sig, binds: &[(Rc<str>, V)]) -> Result<Option<(V, Sig)>> {
        let (froms, to) = parts(p);
        let mut v = f.clone();
        for from in froms {
            let Some(t) = self.instantiate(from, binds) else { return Ok(None) };
            let t = self.decided_type(&t);
            if var_id(&t).is_some() || is_open(&t) || is_dynamic(&t) {
                return Ok(None);
            }
            let given = self.held(t, fresh_term());
            v = match self.apply_value(&v, given) {
                Ok(x) => x,
                Err(e) => return self.decided_failure(e),
            };
        }
        match self.argument_type(&v) {
            Ok(Some(t)) if var_id(&self.decided_type(&t)).is_none() => Ok(Some((t, to.clone()))),
            Ok(_) => Ok(None),
            Err(e) => self.decided_failure(e),
        }
    }
    // A list's type item by item, one ending in a list only the run knows a
    // list of the types of its items and that one's: x :: xs.
    fn whole_list(&mut self, t: V) -> Result<V> {
        let mut heads = vec![];
        let mut at = t.clone();
        while let Value::Cons(h, rest) = &*at.clone() {
            heads.push(h.clone());
            at = match self.force(rest) {
                Err(Error(e)) if e.kind == Kind::Unknown && e.typed.is_some() => {
                    let rest = e.typed.unwrap();
                    let rest = self.decided_type(&rest);
                    let mut types = vec![];
                    for h in &heads {
                        types.push(self.part_known(h)?);
                    }
                    if !matches!(&*rest, Value::Nil) {
                        types.push(self.item_type(&rest)?.unwrap_or_else(|| self.fresh_var()));
                    }
                    let open = types.iter().any(|t| var_id(t).is_some() || is_open(t));
                    let item = if open { self.fresh_var() } else { self.union_of(types)? };
                    return Ok(type_value("List", vec![item]));
                }
                Ok(rest) if heads.len() < 300 => rest,
                _ => return Ok(t),
            };
        }
        Ok(t)
    }
    // The type of what starts as one type and a function makes another of: []
    // and then [1] a list of Ints, 0 and then 1.5 a number of either type.
    fn grown(&mut self, seed: &V, next: Option<V>) -> Result<V> {
        let seed = self.decided_type(seed);
        let next = next.map(|t| self.decided_type(&t));
        let list = |item: V| type_value("List", vec![item]);
        match (&*seed, next.as_deref()) {
            (Value::Nil, None | Some(Value::Nil)) => Ok(list(self.fresh_var())),
            (Value::Nil, Some(_)) => {
                let next = next.unwrap();
                match self.item_type(&next)? {
                    Some(item) if matches!(&*next, Value::Cons(..)) => Ok(list(item)),
                    None if matches!(&*next, Value::Cons(..)) => Ok(list(self.fresh_var())),
                    _ => Ok(next),
                }
            }
            (Value::Cons(..), None | Some(Value::Cons(..))) => {
                let length = |e: &mut Engine, t: &V| e.with_steps(300, |e| e.finite_length(t)).ok().flatten();
                let n = length(self, &seed);
                if n.is_none() || next.as_ref().is_some_and(|t| length(self, t) != n) {
                    let item = self.fresh_var();
                    return Ok(list(item));
                }
                let mut rest = match &next {
                    Some(t) => self.elements(t)?.into_iter().map(Some).collect(),
                    None => vec![],
                }.into_iter();
                let mut items = vec![];
                for t in self.elements(&seed)? {
                    let t = self.part_known(&t)?;
                    let after = match rest.next().flatten() {
                        Some(t) => Some(self.part_known(&t)?),
                        None => None,
                    };
                    items.push(self.grown(&t, after)?);
                }
                Ok(list_of(items))
            }
            (_, None) => Ok(seed),
            (_, Some(_)) => self.union_of(vec![seed, next.unwrap()]),
        }
    }
    // A failure met working out a type: the type error it is, if the check
    // decides it, else nothing known.
    fn decided_failure<T>(&mut self, e: Error) -> Result<Option<T>> {
        if e.kind == Kind::Runtime && e.of_types() {
            return Err(e);
        }
        Ok(None)
    }

    // The value an entered call gives, recorded for the same call again.
    pub(super) fn gives(&mut self, entered: usize, body: &E, env: &Env) -> V {
        let v = thunk(body, env);
        if let Some(value) = self.checking.as_mut().and_then(|c| c.entered.values.get_mut(entered)) {
            *value = Some(v.clone());
        }
        v
    }

    // What an argument is, through the names that pass it on: x given as
    // v, and v given again, is one argument.
    fn identity(&self, a: &V) -> Identity {
        let mut v = a.clone();
        for _ in 0..64 {
            let next = match &*v {
                Value::Thunk(_, Some(w)) => match &*w.expr {
                    Expr::Var(n) => w.env().and_then(|env| env.get(n)),
                    _ => None,
                },
                _ => None,
            };
            match next {
                Some(x) => v = x,
                None => break,
            }
        }
        match &*v {
            Value::Num(n, width) => Identity::Shown(format!("{n:?} {width:?}")),
            Value::Str(text, at) => Identity::Shown(format!("{text:?} {at}")),
            Value::Char(c) => Identity::Shown(format!("{c:?}")),
            Value::Bool(b) => Identity::Shown(b.to_string()),
            _ => Identity::Held(v),
        }
    }

    // A value as forcing it would give, storing nothing: one not computed
    // yet is computed apart, so what it reads of a cell is still read where
    // the program reads it (p (c + 0) c, then set c 3 in p).
    pub(super) fn look(&mut self, a: &V) -> Result<V> {
        let pending = match &**a {
            Value::Thunk(cell, _) => match &*cell.borrow() {
                Thunk::Pending(e, env) => Some((e.clone(), env.clone())),
                Thunk::Done(x) => return self.look(&x.clone()),
                _ => None,
            },
            _ => return Ok(a.clone()),
        };
        match pending {
            Some((e, env)) => {
                let was = self.checking.as_mut().map(|c| std::mem::replace(&mut c.looking, true));
                let v = self.eval(&e, &env).and_then(|v| self.look(&v));
                if let (Some(c), Some(was)) = (&mut self.checking, was) {
                    c.looking = was;
                }
                v
            }
            None => self.force(a),
        }
    }

    // A value marked Dynamic, not computed: of type Dynamic, with the
    // computation real that [..] runs for its names.
    pub(super) fn skipped(&mut self, real: V) -> V {
        let id = ATOMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(c) = &mut self.checking {
            c.skipped.insert(id, real);
        }
        of_term(type_named("Dynamic"), Rc::new(Term::Atom(id)))
    }
    // The computation of the skipped value a failure is forcing, if it is one.
    pub(super) fn skipped_real(&self, met: &Error) -> Option<V> {
        let Some(Term::Atom(id)) = met.term.as_deref() else { return None };
        self.checking.as_ref()?.skipped.get(id).cloned()
    }
    // A value as forced where names are read of it: a skipped one computed.
    pub(super) fn force_names(&mut self, v: &V) -> Result<V> {
        match self.force(v) {
            Err(e) if e.kind == Kind::Unknown => match self.skipped_real(&e) {
                Some(real) => self.force_names(&real),
                None => Err(e),
            },
            r => r,
        }
    }

    // Whether a value began computing with most of its statement's budget
    // left: one that spent it spent most of it, so it is the one that did.
    pub(super) fn took_most(&self, started: Option<u64>) -> bool {
        let (Some(c), Some(started)) = (&self.checking, started) else { return false };
        started.saturating_mul(2) >= c.statement_budget
    }

    // A probed function's parameter: a value of the type, whose term the
    // probe leaves to the calls.
    pub(super) fn of_parameter(&mut self, t: V) -> V {
        let term = fresh_term();
        let open = var_id(&t).is_some() || self.has_variable(&t);
        if let Some(c) = &mut self.checking {
            c.parameters.push(term.clone());
            if open {
                c.open.push(term.clone());
            }
        }
        self.held(t, term)
    }
    // A value only the run knows applied to what one of its type never takes:
    // a function, a type and what is indexed (a list, a record, a map) take
    // an argument, any other value only a record of handlers.
    pub(super) fn untakable(&mut self, met: &Error, arg: &V) -> Result<Option<Error>> {
        let Some(t) = met.typed.as_ref().map(|t| self.decided_type(t)) else { return Ok(None) };
        if !matches!(&*t, Value::Type(u) if u.choices.is_empty() && u.family.as_ref().is_none_or(|f| f.base.is_none())) {
            return Ok(None);
        }
        if self.allowed_types(&t).is_some() || self.kind_of(&t)?.is_none_or(|k| matches!(&*k, "function" | "type" | "list" | "record" | "map")) {
            return Ok(None);
        }
        let given = match self.argument_type(arg)? {
            Some(a) => self.kind_of(&a)?,
            None => None,
        };
        if given.is_none_or(|k| k == "record") {
            return Ok(None);
        }
        Ok(Some(unfit(&show::render(self, &t, false)?, "a -> b")))
    }
    // A value only the run knows, of a type: one of a record type is a record
    // of its fields ((q : Quote) has Quote's).
    fn held(&mut self, t: V, term: Rc<Term>) -> V {
        let slots = match self.force(&t).as_deref() {
            Ok(Value::Record(slots)) => slots.clone(),
            // (One of [Int,String] is a list of an Int and a String; of an
            // endless type, [Int..], a list only the run knows.)
            Ok(Value::Cons(..)) => {
                let items = match self.with_steps(300, |e| e.finite_length(&t)) {
                    Ok(Some(_)) => self.elements(&t),
                    _ => return of_term(t, term),
                };
                let Ok(items) = items else { return of_term(t, term) };
                let made = list_of(items.into_iter().enumerate().map(|(i, t)| {
                    let part = call_term("$item", vec![term.clone(), known_term(i.to_string())]);
                    match self.part_known(&t) {
                        Ok(t) => self.held(t, part),
                        Err(_) => of_term(t, part),
                    }
                }).collect());
                self.remember_type(&made, t);
                return made;
            }
            // (One of IO a is an action yielding an a.)
            Ok(Value::Type(u)) if &*u.name == "IO" && u.family.is_none() && u.arguments.len() == 1 => {
                let made = self.held(u.arguments[0].clone(), call_term("$yield", vec![term]));
                let Step::Val(v) = self.action(move |_| Ok(IoStep::Done(made.clone()))) else { unreachable!() };
                self.remember_type(&v, t.clone());
                return v;
            }
            _ => return of_term(t, term),
        };
        let fields = slots.iter().map(|(k, slot)| {
            let part = call_term("$field", vec![term.clone(), known_term(k.to_string())]);
            let v = match self.force(slot) {
                Ok(t) if matches!(&*t, Value::Type(_)) => self.held(t, part),
                // (A slot of a function's type, written as a lambda.)
                Ok(f) if matches!(&*f, Value::Closure { .. } | Value::Clauses(..)) => match self.function_type(&f) {
                    Ok(Some(t)) => self.held(t, part),
                    _ => f,
                },
                _ => deferred(|_| Err(Error::new(Kind::Unknown, "not known before the run", None))),
            };
            (k.clone(), v)
        }).collect();
        let made = Rc::new(Value::Record(fields));
        self.remember_type(&made, t);
        made
    }
    // A value of a declared type only the run knows, met by a constructor's
    // pattern: each of its type's constructors in turn, the fields of their
    // declared types, one value the same on all of a path. (None: no such
    // value, or no way left to take.)
    pub(super) fn constructed(&mut self, met: &Error) -> Option<V> {
        let term = met.term.clone()?;
        let Some(c) = &self.checking else { return None };
        if let Some((_, v, choice)) = c.constructed.iter().find(|(t, ..)| **t == *term).cloned() {
            self.relies(choice);
            return Some(v);
        }
        let t = self.decided_type(met.typed.as_ref()?);
        let Value::Type(ty) = &*t else { return None };
        let family = ty.family.clone().filter(|f| f.base.is_none())?;
        // (A constructor of an indexed family says which of its types it is
        // in, which this one's indices may refuse.)
        if family.def.variants.is_empty() || family.def.variants.iter().any(|v| v.result.is_some()) {
            return None;
        }
        let k = self.decide(family.def.variants.len(), site_of(&term), Some(&term))?;
        let v = self.variant_of(&family, k, &ty.arguments, &term);
        if let Some(c) = &mut self.checking {
            c.constructed.push((term, v.clone(), c.path.len().checked_sub(1)));
        }
        Some(v)
    }
    // A value only the run knows of a union: its members, and its term.
    fn members_of(&mut self, v: &V) -> Option<(Vec<V>, Rc<Term>)> {
        let Err(e) = self.force(v) else { return None };
        let (Some(t), Some(term), Kind::Unknown) = (&e.typed, &e.term, e.kind) else { return None };
        let t = self.decided_type(t);
        match &*t {
            Value::Type(u) if is_union(&t) => Some((u.choices.clone(), term.clone())),
            _ => None,
        }
    }
    pub(super) fn of_union(&mut self, v: &V) -> bool {
        self.members_of(v).is_some()
    }
    // Such a value on this path: one of its members, wherever it is read
    // (see force). Whether it is one from here on.
    fn as_member(&mut self, v: &V) -> bool {
        let Some((members, term)) = self.members_of(v) else { return false };
        let Some(k) = self.decide(members.len(), site_of(&term), Some(&term)) else { return false };
        let one = self.held(members[k].clone(), term.clone());
        if let Some(c) = &mut self.checking {
            c.members.push((term, one, c.path.len().checked_sub(1)));
        }
        true
    }
    // Such a value met by what takes some of its members and not others.
    fn member_met(&mut self, v: &V, takes: &mut dyn FnMut(&mut Engine, &V) -> Result<bool>) -> Result<bool> {
        let Some((members, _)) = self.members_of(v) else { return Ok(false) };
        let mut taken = 0;
        for m in &members {
            taken += takes(self, &of_type(m.clone()))? as usize;
        }
        Ok(taken > 0 && taken < members.len() && self.as_member(v))
    }
    // What the natives that read a value's type give for one only the run
    // knows, where its type tells: isType, of a type that takes all its
    // values or none; typeOf, of a type that is its values' own (Bool, not
    // Number nor List a, which hold values of others).
    fn told_by_type(&mut self, name: &str, args: &[V]) -> Result<Option<V>> {
        let held = |e: &mut Engine, v: &V| match e.force(v) {
            Err(x) if x.kind == Kind::Unknown => x.0.typed.map(|t| e.decided_type(&t)).filter(|t| !is_dynamic(t)),
            _ => None,
        };
        Ok(match (name, args) {
            ("isType", [t, v]) if held(self, v).is_some() => {
                let t = self.force(t)?;
                if let Some(taken) = self.typed_member(&t, v)? {
                    return Ok(Some(boolean(taken.is_some())));
                }
                // (One its value decides is of the type where the path takes
                // it to be.)
                let Err(e) = self.force(v) else { return Ok(None) };
                let (Some(term), Value::Type(_)) = (e.term.clone(), &*t) else { return Ok(None) };
                let mut asked = unknown_of(type_named("Bool"));
                asked.term = Some(call_term("isType", vec![known_term(show::render(self, &t, false)?), term.clone()]));
                self.decide_truth(&asked, None).map(|truth| {
                    if let (true, Some(c)) = (truth, &mut self.checking) {
                        c.members.push((term.clone(), of_term(t.clone(), term), c.path.len().checked_sub(1)));
                    }
                    boolean(truth)
                })
            }
            ("typeOf", [v]) => {
                self.as_member(v);
                held(self, v).filter(own_type)
            }
            _ => None,
        })
    }
    // The nth constructor of a type applied to fields only the run knows,
    // each a part of the value the term is of.
    fn variant_of(&mut self, family: &Rc<Family>, n: usize, arguments: &[V], term: &Rc<Term>) -> V {
        let tag = family.def.variants[n].tag.clone();
        let fields = self.variant_types(family, n, arguments).into_iter().enumerate()
            .map(|(i, t)| self.held(t, call_term("$part", vec![term.clone(), known_term(format!("{tag}.{i}"))]))).collect();
        Rc::new(Value::Variant { tag, fields, family: Some(family.clone()) })
    }
    // The types of its fields, given the type's arguments.
    pub(super) fn variant_types(&mut self, family: &Rc<Family>, n: usize, arguments: &[V]) -> Vec<V> {
        family.def.variants[n].fields.iter().map(|f| self.field_type(family, f, arguments)).collect()
    }
    pub(super) fn field_type(&mut self, family: &Rc<Family>, field: &E, arguments: &[V]) -> V {
        let env = scope(Some(&family.env), false);
        for (i, p) in family.def.parameters.iter().enumerate() {
            // (Computed: a tree's parts would each hold the scope of the type
            // of the one above.)
            let t = match arguments.get(i) {
                Some(t) => self.force(t).unwrap_or_else(|_| t.clone()),
                None => self.fresh_var(),
            };
            env.set(p, t);
        }
        let written = self.eval(&parser::bare_type(field), &env).and_then(|t| match self.function_type(&t)? {
            Some(f) => Ok(f),
            None => self.force(&t),
        });
        // (Box x = _ holds any value: its parameter is the field's.)
        match written {
            Ok(t) if self.is_type_value(&t).unwrap_or(false) => t,
            _ => self.fresh_var(),
        }
    }
    fn mentions_parameter(&self, t: &Term) -> bool {
        self.checking.as_ref().is_some_and(|c| c.probing && Engine::mentions(t, &c.parameters))
    }
    // Whether a value is made of a parameter no type is written for, whose
    // calls show what it must be: that of one written (f : Int -> UInt) is
    // any its type holds.
    fn mentions_open(&self, t: &Term) -> bool {
        self.checking.as_ref().is_some_and(|c| c.probing && Engine::mentions(t, &c.open))
    }
    fn mentions(t: &Term, of: &[Rc<Term>]) -> bool {
        fn walk(t: &Term, ps: &[Rc<Term>]) -> bool {
            ps.iter().any(|p| **p == *t) || matches!(t, Term::Call(_, args) if args.iter().any(|a| walk(a, ps)))
        }
        walk(t, of)
    }
    // What a whole number's term is between; None for a term of a number that
    // may not be whole.
    fn range_of(&self, t: &Rc<Term>) -> Option<Range> {
        self.is_whole(t).then(|| self.bounds_of(t))
    }
    fn is_whole(&self, t: &Rc<Term>) -> bool {
        let Some(c) = &self.checking else { return false };
        let made = match &**t {
            Term::Known(text) => text.parse::<i128>().is_ok(),
            Term::Atom(_) => false,
            Term::Call(op, args) => match (&**op, args.as_slice()) {
                ("length" | "round" | "floor" | "ceiling" | "truncate" | "intrinsics.mod" | "remainder" | "modulo", _) => true,
                ("abs" | "min" | "max" | "intrinsics.add" | "intrinsics.sub" | "intrinsics.mul" | "intrinsics.negate", args) => args.iter().all(|a| self.is_whole(a)),
                // (n / 2 is whole where n % 2 == 0.)
                ("intrinsics.div", [a, b]) => {
                    let zero = known_term("0".into());
                    ["intrinsics.mod", "remainder", "modulo"].iter().any(|m| self.holds(&call_term("intrinsics.eq", vec![call_term(m, vec![a.clone(), b.clone()]), zero.clone()]), true))
                        || matches!(&**b, Term::Known(k) if k == "2") && self.holds(&call_term("isEven", vec![a.clone()]), true)
                }
                // (A whole number to a power that is not negative is whole.)
                ("intrinsics.pow" | "expt", [a, b]) => self.is_whole(a) && self.is_whole(b) && self.not_negative(b, t),
                _ => false,
            },
        };
        made || c.whole.contains_key(&(Rc::as_ptr(t) as usize)) || self.holds(&call_term("isInteger", vec![t.clone()]), true)
    }
    // Whether a part of a term is shown not to be negative, by its range or by
    // what the path knows apart from the term.
    fn not_negative(&self, part: &Rc<Term>, of: &Rc<Term>) -> bool {
        fn holds(t: &Term, part: &Term) -> bool {
            t == part || matches!(t, Term::Call(_, args) if args.iter().any(|a| holds(a, part)))
        }
        self.bounds_of(part).0.is_some_and(|n| n >= 0) || self.checking.as_ref().is_some_and(|c| {
            let facts: Vec<_> = c.facts.iter().filter(|(f, _)| !holds(f, of)).cloned().collect();
            self.proves(&facts, &super::solve::Goal::Is(call_term("intrinsics.ge", vec![part.clone(), known_term("0".into())]), true))
        })
    }
    // Whole numbers a number's term is between, by its type and what makes it.
    fn bounds_of(&self, t: &Rc<Term>) -> Range {
        let typed = self.checking.as_ref().and_then(|c| c.whole.get(&(Rc::as_ptr(t) as usize))).map_or((None, None), |(_, r)| *r);
        let made: Range = match &**t {
            Term::Known(text) => super::solve::around(text),
            Term::Atom(_) => (None, None),
            Term::Call(op, args) => match (&**op, args.as_slice()) {
                ("length", _) => (Some(0), None),
                ("round" | "floor" | "ceiling" | "truncate", [a]) => self.bounds_of(a),
                ("abs", _) => (Some(0), None),
                ("max", [a, b]) => {
                    let (a, b) = (self.bounds_of(a), self.bounds_of(b));
                    (a.0.max(b.0), a.1.zip(b.1).map(|(x, y)| x.max(y)))
                }
                ("min", [a, b]) => {
                    let (a, b) = (self.bounds_of(a), self.bounds_of(b));
                    (a.0.zip(b.0).map(|(x, y)| x.min(y)), a.1.into_iter().chain(b.1).min())
                }
                // (A remainder is of the sign of the number divided, a modulo
                // of the divisor's.)
                ("intrinsics.mod" | "remainder" | "modulo", [a, b]) => match self.bounds_of(b) {
                    (Some(k), Some(top)) if k > 0 => {
                        let below = &**op != "modulo" && self.bounds_of(a).0.is_none_or(|n| n < 0);
                        (Some(if below { 1 - top } else { 0 }), Some(top - 1))
                    }
                    _ => (None, None),
                },
                // (An even power is not negative, nor one of what is not; one
                // of a positive number grows with either.)
                ("intrinsics.pow" | "expt", [a, b]) => {
                    let ((a, top), (low, high)) = (self.bounds_of(a), self.bounds_of(b));
                    let even = matches!(&**b, Term::Known(k) if k.parse::<i128>().is_ok_and(|k| k % 2 == 0));
                    let power = |a: i128, k: Option<i128>| u32::try_from(k?).ok().and_then(|k| a.checked_pow(k));
                    match a {
                        Some(a) if a > 0 && low.is_some_and(|n| n >= 0) => (power(a, low).or(Some(1)), top.and_then(|t| power(t, high))),
                        Some(a) if a >= 0 => (Some(0), top.filter(|_| low.is_some_and(|n| n >= 0)).and_then(|t| power(t.max(1), high))),
                        _ => (even.then_some(0), None),
                    }
                }
                _ => (None, None),
            },
        };
        (typed.0.max(made.0), typed.1.into_iter().chain(made.1).min())
    }
    // Whether a type takes a value only the run knows where the value decides
    // it, a number's conversion or a refinement's condition: as the path
    // shows, else each way in turn. (None: its type decides.)
    pub(super) fn taken_by_value(&mut self, t: &V, v: &V) -> Result<Option<Option<V>>> {
        let t = self.force(t)?;
        let Err(e) = self.force(v) else { return Ok(None) };
        let (Some(term), Value::Type(_), Kind::Unknown) = (e.term.clone(), &*t, e.kind) else { return Ok(None) };
        let Some(held) = e.0.typed.map(|t| self.decided_type(&t)) else { return Ok(None) };
        let base = self.base_type(&t)?;
        let number = type_named("Number");
        let numbers = var_id(&held).is_none() && self.within(&held, &number)? && self.within(&base, &number)?;
        if !numbers && Rc::ptr_eq(&base, &t) {
            return Ok(None);
        }
        let made = match self.typed_member(&base, v)? {
            Some(Some(x)) => x,
            Some(None) => return Ok(Some(None)),
            None if numbers => {
                if !self.number_shown(&base, v) {
                    let mut asked = unknown_of(type_named("Bool"));
                    asked.term = Some(call_term("$takes", vec![known_term(show::render(self, &base, false)?), term]));
                    match self.decide_truth(&asked, None) {
                        Some(true) => {}
                        Some(false) => return Ok(Some(None)),
                        None => return Ok(None),
                    }
                }
                self.made_unknown(&base, v)
            }
            None => return Ok(None),
        };
        if Rc::ptr_eq(&base, &t) {
            return Ok(Some(Some(made)));
        }
        let made = of_term(t, self.argument_term(&made));
        Ok(Some(self.in_refinement(&made, true).then_some(made)))
    }
    // Whether the path takes the condition of a value's refinement to hold,
    // the value one only the run knows: assumed, of a value given as one of
    // it, or chosen, each way in turn.
    pub(super) fn in_refinement(&mut self, v: &V, choose: bool) -> bool {
        let Err(e) = self.force(v) else { return true };
        let (Some(mut t), Some(term), Kind::Unknown) = (e.typed.clone(), e.term.clone(), e.kind) else { return true };
        loop {
            t = self.decided_type(&t);
            let (cond, base) = match &*t {
                Value::Type(u) => match (&u.refine, u.choices.as_slice(), u.family.as_ref().and_then(|f| f.base.clone())) {
                    (Some(cond), [base], _) => (cond.clone(), base.clone()),
                    (_, _, Some(base)) => {
                        t = base;
                        continue;
                    }
                    _ => return true,
                },
                _ => return true,
            };
            let holds = self.apply_value(&cond, of_term(base.clone(), term.clone())).and_then(|ok| self.truthy(&ok));
            match holds {
                Ok(false) => return false,
                Err(e) if e.kind == Kind::Unknown => {
                    if !choose {
                        self.learn(&e, true);
                    } else if self.decide_truth(&e, None) == Some(false) {
                        return false;
                    }
                }
                _ => {}
            }
            t = base;
        }
    }
    // Whether each value of one number type is one of another, or converts
    // to it whatever its value is: every Integer to an Int, no Number.
    fn numbers_fit(&mut self, a: &V, b: &V) -> Result<bool> {
        if self.within(a, b)? {
            return Ok(true);
        }
        Ok(match whole_range(b) {
            Some(b) => whole_range(a).is_some_and(|a| b.0.is_none_or(|n| a.0.is_some_and(|m| m >= n)) && b.1.is_none_or(|n| a.1.is_some_and(|m| m <= n))),
            None => !matches!(&**b, Value::Type(u) if matches!(&*u.name, "Exact" | "Inexact")),
        })
    }
    // Whether the path shows a number only the run knows to be of a type of
    // whole numbers.
    fn number_shown(&mut self, t: &V, v: &V) -> bool {
        let term = self.argument_term(v);
        let (Some(wanted), Some(range)) = (whole_range(t), self.range_of(&term)) else { return false };
        [(wanted.0, "intrinsics.ge", range.0.zip(wanted.0).is_some_and(|(m, n)| m >= n)), (wanted.1, "intrinsics.le", range.1.zip(wanted.1).is_some_and(|(m, n)| m <= n))].iter()
            .all(|(bound, op, ranged)| bound.is_none_or(|n| *ranged || self.shown(&call_term(op, vec![term.clone(), known_term(n.to_string())])) == Some(true)))
    }

    // A condition only the run knows, as this path takes it: as its facts
    // show it, else each way in turn, the way taken learned (None: no way
    // left to take).
    pub(super) fn decide_truth(&mut self, met: &Error, code: Option<(usize, usize)>) -> Option<bool> {
        if super::spent(met) {
            return None;
        }
        if let Some(t) = met.term.clone() {
            if let Some(truth) = self.shown(&t) {
                return Some(truth);
            }
        }
        let k = self.decide(2, code.or_else(|| met.term.as_ref().map(site_of)).unwrap_or_default(), met.term.as_ref())?;
        self.learn(met, k == 0);
        Some(k == 0)
    }
    // Whether a list only the run knows is empty, as this path takes it.
    pub(super) fn decide_empty(&mut self, met: &Error, code: (usize, usize)) -> Option<bool> {
        if super::spent(met) {
            return None;
        }
        let asked = met.term.clone().map(|t| call_term("null", vec![t]));
        if let Some(empty) = asked.as_ref().and_then(|t| self.shown(t)) {
            return Some(empty);
        }
        let k = self.decide(2, code, asked.as_ref())?;
        self.learn_empty(met, k == 0);
        Some(k == 0)
    }
    // What the path's facts show of a condition: true, false, or neither.
    fn shown(&mut self, t: &Rc<Term>) -> Option<bool> {
        let facts = self.checking.as_ref()?.facts.clone();
        if let Some(i) = facts.iter().position(|(u, _)| **u == **t) {
            self.relies_on_fact(i);
            return Some(facts[i].1);
        }
        for truth in [true, false] {
            let goal = super::solve::Goal::Is(t.clone(), truth);
            if self.proves(&facts, &goal) {
                // (By one of them, or by more together.)
                match (0..facts.len()).find(|i| self.proves(&facts[*i..=*i], &goal)) {
                    Some(i) => self.relies_on_fact(i),
                    None => (0..facts.len()).for_each(|i| self.relies_on_fact(i)),
                }
                return Some(truth);
            }
        }
        None
    }
    // What is computed depends on the choice that taught the path a fact.
    fn relies_on_fact(&mut self, i: usize) {
        let choice = self.checking.as_ref().and_then(|c| c.path.iter().rposition(|c| c.facts <= i));
        self.relies(choice);
    }

    // A fact this path learns: a condition only the run knows taken one way.
    pub(super) fn learn(&mut self, met: &Error, truth: bool) {
        if let (Some(t), Some(c)) = (&met.term, self.checking.as_mut().filter(|c| !c.looking)) {
            c.facts.push((t.clone(), truth));
        }
    }
    // That a list only the run knows is empty, or is not.
    pub(super) fn learn_empty(&mut self, met: &Error, empty: bool) {
        if let (Some(t), Some(c)) = (&met.term, self.checking.as_mut().filter(|c| !c.looking)) {
            c.facts.push((call_term("null", vec![t.clone()]), empty));
        }
    }
    fn proves(&self, facts: &[(Rc<Term>, bool)], goal: &super::solve::Goal) -> bool {
        super::solve::proves(facts, goal, &|t| self.range_of(t))
    }
    fn holds(&self, term: &Term, truth: bool) -> bool {
        self.checking.as_ref().is_some_and(|c| c.facts.iter().any(|(t, b)| **t == *term && *b == truth))
    }

    // Whether a refinement's condition holds of a value only the run knows:
    // as the path's facts show it; one no type is written for, a probed
    // function's parameter's, as its calls show; else what nothing shows is
    // the error.
    pub(super) fn refinement_shown(&mut self, met: &Error, name: &str) -> Result<bool> {
        let Some(t) = met.term.clone() else { return Err(met.clone()) };
        match self.shown(&t) {
            Some(truth) => Ok(truth),
            None if self.mentions_open(&t) => Ok(true),
            None => Err(unshown_in(name)),
        }
    }
    // Why a value a refinement's condition does not hold of on this path is
    // not in it, where only the run knows it and no call shows it.
    pub(super) fn refused_by_condition(&mut self, v: &V, name: &str) -> Option<Error> {
        let Err(e) = self.force(v) else { return None };
        e.term.as_ref().filter(|t| e.kind == Kind::Unknown && !self.mentions_open(t)).map(|_| unshown_in(name))
    }

    // What a native needs of an argument only the run knows (head a list
    // that is not empty), shown by the path's facts, or the error. One the
    // program marked Dynamic is the run's to check.
    fn check_needs(&mut self, name: &str, args: &[V]) -> Result<()> {
        for (_, i, need) in NEEDS.iter().filter(|(n, ..)| *n == name) {
            let Some(a) = args.get(*i) else { continue };
            let Err(e) = self.force(a) else { continue };
            if e.kind != Kind::Unknown || e.typed.as_ref().is_some_and(is_dynamic) {
                continue;
            }
            let Some(t) = e.term.clone() else { continue };
            // (What a probed function needs of its parameters each call
            // shows with its own values; 1 / x with x a symbol divides
            // nothing.)
            if self.mentions_parameter(&t) || over_symbol(&t) {
                continue;
            }
            let facts = self.checking.as_ref().map(|c| c.facts.clone()).unwrap_or_default();
            match *need {
                "nonempty" => {
                    if !self.holds(&call_term("null", vec![t.clone()]), false) && !self.proves(&facts, &super::solve::Goal::NotEmpty(t)) {
                        return Err(unshown(format!("cannot show the list given to {name} is not empty"))
                            .hint(format!("take it apart (x :: rest), test it first (null xs ? ... : {name} xs), or mark it Dynamic")));
                    }
                }
                // (A divisor that may be exact may fail at zero: a Float's
                // is IEEE division, while a Number may be an Int.)
                _ => {
                    let inexact_type = self.lookup("Inexact", &self.prelude.clone())?;
                    let inexact = match e.typed.as_ref().map(|t| self.decided_type(t)) {
                        Some(ty) => self.within(&ty, &inexact_type)?,
                        None => false,
                    };
                    if !inexact && !self.proves(&facts, &super::solve::Goal::NotZero(t)) {
                        return Err(unshown("cannot show the divisor is not zero")
                            .hint("test it first (d == 0 ? ... : x / d), or mark it Dynamic"));
                    }
                }
            }
        }
        Ok(())
    }

    // A value only the run knows that a native's signature reads, before the
    // native runs: a parameter of a named type is one the native forces.
    pub(super) fn typed_argument(&mut self, name: &str, args: &[V]) -> Result<Option<Error>> {
        let Some(cases) = Engine::signature(name) else { return Ok(None) };
        for (i, a) in args.iter().enumerate() {
            if cases.iter().any(|c| parameter(c, i, args.len()).is_some_and(|p| matches!(p, Sig::Name(..) | Sig::Items(..)))) {
                if let Err(e) = self.force(a) {
                    if e.kind == Kind::Unknown && e.typed.is_some() {
                        return Ok(Some(e));
                    }
                    return Err(e);
                }
                // (A Dynamic is checked where it is first used: the call
                // has its native's result type.)
                if self.through_dynamic(a)? {
                    return Ok(Some(Error::new(Kind::Unknown, "not known before the run", None)));
                }
            }
        }
        Ok(None)
    }

    // A value only the run knows, of a list type, as a head and a tail of
    // its item type and its own.
    pub(super) fn typed_cons(&mut self, v: &V) -> Result<Option<(V, V)>> {
        let held = match self.force(v) {
            Err(e) if e.kind == Kind::Unknown && e.typed.is_some() => self.decided_type(&e.0.typed.unwrap()),
            _ => return Ok(None),
        };
        if var_id(&held).is_some() {
            return Ok(None);
        }
        // (A Dynamic taken apart is two: what the run finds is its to check.)
        let (item, list) = if is_dynamic(&held) {
            (held.clone(), held.clone())
        } else {
            let Some(item) = self.item_type(&held)? else { return Ok(None) };
            let item = if is_open(&item) { self.fresh_var() } else { item };
            (item.clone(), type_value("List", vec![item]))
        };
        if let Err(e) = self.force(v) {
            self.learn_empty(&e, false);
        }
        Ok(Some((of_type(item), of_type(list))))
    }

    // Whether a pattern takes only values of a type apart from that of a value
    // only the run knows: Some x, or 1, given a String. (A variable no use has
    // decided, or a Dynamic, may be any.)
    pub(super) fn typed_apart(&mut self, p: &Pattern, v: &V, env: &Env) -> Result<bool> {
        let takes = match p {
            Pattern::Int(_) | Pattern::Float(_) | Pattern::Range { .. } => type_named("Number"),
            Pattern::Bool(_) => type_named("Bool"),
            Pattern::Char(_) => type_named("Char"),
            Pattern::Str(_) => type_named("String"),
            Pattern::Constr { tag, typed: false, .. } => {
                let Some(made) = env.get(tag) else { return Ok(false) };
                match self.force(&made).as_deref() {
                    // (One of no fields is its value.)
                    Ok(Value::Native(Native { kind: NativeKind::Constructor { family: Some(f), .. }, .. }, _) | Value::Variant { family: Some(f), .. }) => {
                        family_type(f)
                    }
                    _ => return Ok(false),
                }
            }
            _ => return Ok(false),
        };
        self.member_met(v, &mut |e, m| Ok(!e.typed_apart(p, m, env)?))?;
        match self.force(v) {
            Err(e) if e.kind == Kind::Unknown && e.typed.is_some() => {
                let held = self.decided_type(&e.0.typed.unwrap());
                Ok(self.allowed_types(&held).is_none() && !is_open(&held) && !self.reaches(&held, &takes, false)?)
            }
            _ => Ok(false),
        }
    }

    // A typed pattern given a value only the run knows, decided by its type:
    // it takes a value of a type within its own, and none of a type apart
    // from it. (None: no such value, or one it may or may not take.)
    pub(super) fn typed_member(&mut self, t: &V, v: &V) -> Result<Option<Option<V>>> {
        if self.checking.is_none() {
            return Ok(None);
        }
        let held = match self.force(v) {
            Err(e) if e.kind == Kind::Unknown && e.typed.is_some() => self.decided_type(&e.0.typed.unwrap()),
            _ => return Ok(None),
        };
        let t = &self.function_read(t)?;
        // (A Dynamic is checked where it is first used, by the run: given a
        // type, it is a value of that type.)
        if is_dynamic(&held) {
            return Ok(Some(Some(of_type(t.clone()))));
        }
        // (A variable no use has decided may be what any clause takes: the
        // pattern cannot tell; one of several types is taken if one may be.)
        if let Some(members) = self.allowed_types(&held) {
            for m in members {
                let x = of_type(m);
                if !matches!(self.typed_member(t, &x)?, Some(None)) {
                    return Ok(None);
                }
            }
            return Ok(Some(None));
        }
        if let Some(id) = var_id(&held) {
            if self.checking.as_ref().is_some_and(|c| c.constraining) {
                self.bind_var(id, t.clone());
                return Ok(Some(Some(v.clone())));
            }
            return Ok(None);
        }
        // (A refinement takes what its condition holds of, which its type
        // alone does not show: its own check decides.)
        if self.refines(t)? {
            return Ok(None);
        }
        if self.within(&held, t)? {
            return Ok(Some(Some(v.clone())));
        }
        if self.member_met(v, &mut |e, m| Ok(!matches!(e.typed_member(t, m)?, Some(None))))? {
            return self.typed_member(t, v);
        }
        // (A type refuses by type alone what shares no value with it and no
        // conversion reaches: numbers convert among themselves by value, a
        // program's to instance converts to its type.)
        if self.reaches(&held, t, false)? || self.declares_conversion(t, &held, v)? {
            return Ok(None);
        }
        Ok(Some(None))
    }

    // Whether two types may share a value, one's converting to the other's.
    fn overlaps(&mut self, a: &V, b: &V) -> Result<bool> {
        Ok(self.reaches(a, b, false)? || self.reaches(b, a, false)?)
    }
    // Whether a value of a type may be one of another, or convert to it
    // (numbers): within one kind of value, as far as their parts go; across
    // kinds, where the language makes one the other's (a list of Chars is a
    // String, a list of pairs a HashMap, a positional list a record). every:
    // whether each member of a union it is of may, not one.
    fn reaches(&mut self, a: &V, b: &V, every: bool) -> Result<bool> {
        let (a, b) = (self.decided_type(a), self.decided_type(b));
        if [&a, &b].iter().any(|t| var_id(t).is_some() || is_dynamic(t) || is_named(t, "_")) {
            return Ok(true);
        }
        for (t, held) in [(&a, true), (&b, false)] {
            if let Value::Type(u) = &**t {
                if !u.choices.is_empty() && u.refine.is_none() {
                    let all = held && every;
                    for c in u.choices.clone() {
                        if all != if held { self.reaches(&c, &b, every)? } else { self.reaches(&a, &c, every)? } {
                            return Ok(!all);
                        }
                    }
                    return Ok(all);
                }
            }
        }
        let (a, b) = (self.base_type(&a)?, self.base_type(&b)?);
        if self.within(&a, &b)? || !every && self.within(&b, &a)? {
            return Ok(true);
        }
        let number = type_named("Number");
        if every && self.within(&a, &number)? && self.within(&b, &number)? {
            return self.numbers_fit(&a, &b);
        }
        // (One type given parts, Option Int and Option String, by its parts.)
        if let (Value::Type(x), Value::Type(y)) = (&*a, &*b) {
            if x.name == y.name && x.counts.is_none() && x.arguments.len() == y.arguments.len() && !x.arguments.is_empty() {
                for (p, q) in x.arguments.clone().iter().zip(y.arguments.clone()) {
                    if self.is_type_value(p)? && self.is_type_value(&q)? && !self.reaches(p, &q, every)? {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
        }
        // (Two written item by item, by each: [Int, Int] and [String, Int].
        // Of two lengths, they are lists of what they hold.)
        if let (Some(x), Some(y)) = (self.each_type(&a)?, self.each_type(&b)?) {
            if x.len() == y.len() {
                for (p, q) in x.iter().zip(&y) {
                    if !self.reaches(p, q, every)? {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
        }
        let (ka, kb) = (self.kind_of(&a)?, self.kind_of(&b)?);
        let (Some(ka), Some(kb)) = (ka, kb) else { return Ok(true) };
        // (A list of pairs is a HashMap of their parts.)
        for (list, map, held) in [(&a, &b, true), (&b, &a, false)] {
            if let (Value::Type(m), Some(pair)) = (&**map, self.item_type(list)?) {
                if &*m.name == "HashMap" && m.family.is_none() && m.arguments.len() == 2 {
                    let parts = list_of(m.arguments.clone());
                    return if held { self.reaches(&pair, &parts, every) } else { self.reaches(&parts, &pair, every) };
                }
            }
        }
        // (A record is its fields in order to a type written item by item,
        // the list of its pairs to any other list's.)
        if let ("record", "list") = (ka.as_str(), kb.as_str()) {
            let given = match (&*a, &*b) {
                (Value::Record(fields), Value::Cons(..)) => Some(list_of(fields.iter().map(|(_, f)| f.clone()).collect())),
                _ => self.pairs_type(&a)?,
            };
            return given.map_or(Ok(true), |g| self.reaches(&g, &b, every));
        }
        Ok(match (ka.as_str(), kb.as_str()) {
            ("list", "list") => match (self.item_type(&a)?, self.item_type(&b)?) {
                // (A String is made of Chars as they are, of no numbers.)
                (Some(x), Some(y)) if is_named(&b, "String") && self.within(&x, &type_named("Number"))? => self.within(&x, &y)? || self.within(&y, &x)?,
                (Some(x), Some(y)) => self.reaches(&x, &y, every)?,
                _ => true,
            },
            ("list", "map") | ("map", "list") | ("list", "record") => true,
            (x, y) => x == y,
        })
    }

    // A list type's items, where it is one written item by item.
    pub(super) fn each_type(&mut self, t: &V) -> Result<Option<Vec<V>>> {
        if !matches!(&**t, Value::Cons(..)) || self.with_steps(300, |e| e.finite_length(t)).ok().flatten().is_none() {
            return Ok(None);
        }
        let mut types = vec![];
        for x in self.elements(t)? {
            types.push(self.part_known(&x)?);
        }
        Ok(Some(types))
    }
    // An operator whose signature gives both operands one type (a -> a ->
    // Bool, ==) given two that share no value, by what is written: 1 == "a".
    // A name a function takes may be of either (lists mix types, so contains
    // meets 1 with "a"), and so may what only the run knows.
    pub(super) fn one_type(&mut self, op: &str, l: &E, r: &E, env: &Env) -> Result<()> {
        let site = (Rc::as_ptr(l) as *const u8 as usize, Rc::as_ptr(r) as *const u8 as usize);
        if self.checking.as_ref().is_none_or(|c| c.agreeing.contains(&site)) {
            return Ok(());
        }
        let Some(f) = env.get(op) else { return Ok(()) };
        let f = self.force(&f)?;
        let Value::Native(Native { kind: NativeKind::Named(name), .. }, applied) = &*f else { return Ok(()) };
        let one = applied.is_empty() && Engine::signature(name).is_some_and(|cases| matches!(cases.as_slice(), [case] if matches!(parts(case).0.as_slice(), [Sig::Var(a), Sig::Var(b)] if a == b)));
        if one {
            let types = [self.written_as(l, env), self.written_as(r, env)];
            if let [Some(a), Some(b)] = &types {
                if !self.overlaps(a, b)? {
                    let (Some(a), Some(b)) = (self.operand_type(l, a, env)?, self.operand_type(r, b, env)?) else { return Ok(()) };
                    if self.overlaps(&a, &b)? {
                        return Ok(());
                    }
                    let (a, b) = (show::render(self, &a, false)?, show::render(self, &b, false)?);
                    let given = [self.argument(l, env)?, self.argument(r, env)?];
                    return Err(self.refused(mistyped(ONE_TYPE.replace("{0}", &a).replace("{1}", &b)), &given));
                }
            }
        }
        if let Some(c) = &mut self.checking {
            c.agreeing.insert(site);
        }
        Ok(())
    }
    // The type an operand has, given the one it is written to have: the union
    // its value was ascribed, where it was, and none for a cell, which an
    // operator reads what it holds of.
    fn operand_type(&mut self, e: &E, written: &V, env: &Env) -> Result<Option<V>> {
        let v = self.argument(e, env)?;
        match self.reference(&v) {
            Ok(v) if matches!(&*v, Value::Mutable(..)) => Ok(None),
            Ok(v) => {
                let at = Rc::as_ptr(&v) as *const u8 as usize;
                let union = self.checking.as_ref().and_then(|c| c.unions.get(&at)).filter(|(of, _)| of.upgrade().is_some_and(|of| Rc::ptr_eq(&of, &v)));
                Ok(Some(union.map_or_else(|| written.clone(), |(_, t)| t.clone())))
            }
            Err(e) if e.kind == Kind::Unknown => Ok(Some(written.clone())),
            Err(e) => Err(e),
        }
    }
    // The type an expression is written to have, evaluating nothing, where
    // that is one named type.
    fn written_as(&mut self, e: &E, env: &Env) -> Option<V> {
        let head = crate::describe::written_head(self, e, env)?;
        match env.get(&head).map(|t| self.force(&t)) {
            Some(Ok(t)) if matches!(&*t, Value::Type(_)) => Some(t),
            // (A constructor's own type: Box 1 is a Box.)
            Some(Ok(t)) => match &*t {
                Value::Native(Native { kind: NativeKind::Constructor { family: Some(f), .. }, .. }, _) => Some(family_type(f)),
                _ => Some(type_named(&head)),
            },
            _ => Some(type_named(&head)),
        }
    }

    // The kind of value a type holds (see KINDS), a declared type's its own
    // name; None for one whose kind the checker does not know.
    fn kind_of(&mut self, t: &V) -> Result<Option<String>> {
        let t = self.force(t)?;
        if self.within(&t, &type_named("Number"))? {
            return Ok(Some("number".into()));
        }
        if self.item_type(&t)?.is_some() {
            return Ok(Some("list".into()));
        }
        Ok(match &*t {
            Value::Record(_) => Some("record".into()),
            // (One of several types, [String, Int].)
            Value::Cons(..) => Some("list".into()),
            Value::Type(u) if &*u.name == "->" || u.description.is_some() => Some("function".into()),
            Value::Type(u) => match (KINDS.iter().find(|(n, _)| **n == *u.name), &u.family) {
                (Some((_, k)), _) => Some(k.to_string()),
                (None, Some(f)) => Some(f.name.to_string()),
                (None, None) => None,
            },
            _ => None,
        })
    }

    // What a type makes of a value, known only by its type and what it is of.
    pub(super) fn made_unknown(&mut self, t: &V, v: &V) -> V {
        let to = show::render(self, t, false).map_or_else(|_| fresh_term(), known_term);
        let given = self.argument_term(v);
        // (A whole number converted to a type of them is the number it was.)
        if whole_range(t).is_some() && self.range_of(&given).is_some() {
            return of_term(t.clone(), given);
        }
        let term = call_term("$to", vec![to, given]);
        of_term(t.clone(), term)
    }
    // An ascription of a value only the run knows: the value, of a type
    // within the one ascribed; an error, of a type apart from it.
    pub(super) fn typed_ascription(&mut self, t: &V, v: &V) -> Result<Option<V>> {
        if !matches!(&**t, Value::Type(_)) {
            return Ok(None);
        }
        if let Some(x) = self.counted_ascription(t, v)? {
            return Ok(Some(x));
        }
        // (An ascription is no choice between clauses: it decides a variable.)
        if let Err(e) = self.force(v) {
            if let Some(id) = e.typed.as_ref().map(|t| self.decided_type(t)).as_ref().and_then(var_id) {
                // (A type variable, or one given arguments, f a, says nothing.)
                if !matches!(&**t, Value::Type(u) if is_variable(u)) {
                    self.bind_var(id, t.clone());
                }
                return Ok(Some(v.clone()));
            }
        }
        match self.typed_member(t, v)? {
            Some(Some(x)) => Ok(Some(x)),
            taken => {
                if let Some(refused) = self.typed_refusal(t, v)? {
                    return Err(refused);
                }
                if taken.is_some() || self.checking.is_none() {
                    return Ok(None);
                }
                // (One its type may convert, (round x : Int): a value of the type
                // ascribed, whether this one converts being its value's to show.
                // A refinement's condition is its own to show.)
                match self.force(v) {
                    Err(e) if e.kind == Kind::Unknown && e.typed.is_some() && !self.refines(t)? => Ok(Some(self.made_unknown(t, v))),
                    _ => Ok(None),
                }
            }
        }
    }

    // A list only the run knows ascribed a Vect of a length written: of
    // that many items where the path's facts show it (length xs == 3), a
    // probed function's parameter's as its calls show, else the error.
    fn counted_ascription(&mut self, t: &V, v: &V) -> Result<Option<V>> {
        let Value::Type(u) = &**t else { return Ok(None) };
        let (Some(step), [n, item]) = (u.counts, u.arguments.as_slice()) else { return Ok(None) };
        let Err(e) = self.force(v) else { return Ok(None) };
        let (Some(held), Some(term)) = (e.typed.clone().map(|h| self.decided_type(&h)), e.term.clone()) else { return Ok(None) };
        let Some(items) = self.item_type(&held)? else { return Ok(None) };
        if !self.reaches(&items, item, false)? {
            let (shown, wanted) = (show::render(self, &held, false)?, show::render(self, t, false)?);
            return Err(unfit(&shown, &wanted));
        }
        let count = match &*self.force(n)? {
            Value::Num(Numeric::Int(k), _) => k.to_string(),
            _ => return Ok(None),
        };
        let wanted: i128 = match count.parse::<i128>() {
            Ok(k) => k * step as i128,
            Err(_) => return Ok(None),
        };
        let length = call_term("length", vec![term.clone()]);
        let goal = call_term("intrinsics.eq", vec![length, known_term(wanted.to_string())]);
        let facts = self.checking.as_ref().map(|c| c.facts.clone()).unwrap_or_default();
        let shown = self.holds(&goal, true) || self.proves(&facts, &super::solve::Goal::Is(goal, true));
        if !shown && !self.mentions_parameter(&term) {
            return Err(unshown(format!("cannot show the list has {wanted} items"))
                .hint(format!("test its length first (length xs == {wanted} ? ... : ...), or mark it Dynamic")));
        }
        Ok(Some(of_term(t.clone(), term)))
    }

    // The name a probed parameter's type gives its length, n for (xs : Vect n
    // a), bound to that length; one bound already, by a parameter before it,
    // is as much: the condition that says so.
    pub(super) fn length_named(&mut self, p: &Pattern, new: &[Rc<str>], here: &Env) -> Result<Option<Rc<Term>>> {
        let Some((family, arguments, value)) = super::proofs::typed_pattern(p) else { return Ok(None) };
        let (Some(name), Some(t)) = (arguments.first().and_then(super::proofs::lower), here.get(&family)) else { return Ok(None) };
        if !matches!(self.force(&t).as_deref(), Ok(Value::Type(u)) if u.counts == Some(1)) {
            return Ok(None);
        }
        let Some(length) = self.pattern_length(&value, here) else { return Ok(None) };
        if new.contains(&name) {
            here.set(&name, of_term(type_named("Int"), length));
            return Ok(None);
        }
        let Some(n) = here.get(&name) else { return Ok(None) };
        let n = self.argument_term(&n);
        Ok(Some(call_term("intrinsics.eq", vec![n, length])))
    }
    // The length of the lists a pattern takes, whose names are bound here.
    fn pattern_length(&mut self, p: &Pattern, here: &Env) -> Option<Rc<Term>> {
        match p {
            Pattern::List(items) => Some(known_term(items.len().to_string())),
            Pattern::Cons { tail, op: None, .. } => {
                let rest = self.pattern_length(tail, here)?;
                Some(call_term("intrinsics.add", vec![rest, known_term("1".into())]))
            }
            Pattern::As { left, right } => self.pattern_length(right, here).or_else(|| self.pattern_length(left, here)),
            Pattern::Guarded { value, .. } => self.pattern_length(value, here),
            Pattern::Var(n) => {
                let v = here.get(n)?;
                Some(call_term("length", vec![self.argument_term(&v)]))
            }
            _ => None,
        }
    }

    // A list the check knows ascribed a Vect of a length it does not (one the
    // run computes, or past the budget): of as many items where the path's
    // facts show it, else the error, as nothing looks when it runs.
    pub(super) fn known_length(&mut self, n: &V, v: &V, step: usize) -> Result<()> {
        if self.checking.is_none() || self.force(v).is_err() {
            return Ok(());
        }
        let Err(e) = self.force(n) else { return Ok(()) };
        // (A budget spent leaves a failure of the check's own: Engine::unknown;
        // calls too deep, the run's.)
        if e.kind != Kind::Unknown && !e.run && e.fault != Fault::Unknown {
            return Ok(());
        }
        let term = e.0.term.unwrap_or_else(fresh_term);
        // (Counted within steps of its own: the length may have spent the check's.)
        let left = self.budget.replace(UNFORCED_STEPS);
        let items = self.finite_length(v);
        self.budget = left;
        let Ok(Some(items)) = items else { return Ok(()) };
        let goal = call_term("intrinsics.eq", vec![term.clone(), known_term((items / step).to_string())]);
        let mut facts = self.checking.as_ref().map(|c| c.facts.clone()).unwrap_or_default();
        // (A length is not negative, or its type is none.)
        facts.push((call_term("intrinsics.ge", vec![term.clone(), known_term("0".into())]), true));
        let shown = items % step == 0 && (self.holds(&goal, true) || self.proves(&facts, &super::solve::Goal::Is(goal, true)));
        if shown {
            return Ok(());
        }
        // (That is the program's error, whatever else was not known.)
        if let Some(c) = &mut self.checking {
            c.unknown = false;
        }
        Err(unshown(format!("cannot show the length its type gives is {items}, the list's"))
            .hint(format!("test the length first (n == {items} ? ... : ...), or mark it Dynamic")))
    }

    // Whether a type takes any value as it is: a variable, _, or, when the
    // program runs, one read off a value (a check compares it: one_variable).
    pub(super) fn takes_any(&self, u: &TypeV) -> bool {
        u.read && (self.checking.is_none() || u.name.starts_with('?')) || u.family.is_none() && (lower(&u.name) || matches!(&*u.name, "_" | "$any"))
    }
    // A type a variable stands for since an earlier argument (the a of List a
    // -> List a), which a run takes any value for: in a check, each later use
    // is of it.
    pub(super) fn one_variable(&mut self, t: &V, x: &V) -> Result<()> {
        if self.checking.is_none() {
            return Ok(());
        }
        let t = self.force(t)?;
        let (Value::Type(u), Some(held)) = (&*t, self.argument_type(x)?) else { return Ok(()) };
        let held = self.decided_type(&held);
        // (Two functions' types are told apart by what they take, not here.)
        let function = |t: &V| matches!(&**t, Value::Type(u) if &*u.name == "->" || u.description.is_some());
        if !u.read || is_open(&t) || is_open(&held) || function(&t) || function(&held) {
            return Ok(());
        }
        let wanted: V = Rc::new(Value::Type(Rc::new(TypeV { read: false, ..clone_type(u) })));
        if self.within(&held, &wanted)? {
            return Ok(());
        }
        let (held, wanted) = (show::render(self, &held, false)?, show::render(self, &wanted, false)?);
        Err(unfit(&held, &wanted))
    }

    // Why a type refuses a value only the run knows: its type is apart.
    pub(super) fn typed_refusal(&mut self, t: &V, v: &V) -> Result<Option<Error>> {
        if !matches!(&**t, Value::Type(_)) {
            return Ok(None);
        }
        let taken = self.typed_member(t, v)?;
        let Err(e) = self.force(v) else { return Ok(None) };
        let Some(held) = e.0.typed.map(|t| self.decided_type(&t)) else { return Ok(None) };
        // (One whose parts are of a union, List (Int | Bool), where some of
        // its members are not the type's: List Int.)
        let apart = match taken {
            Some(None) => true,
            Some(Some(_)) => false,
            None => var_id(&held).is_none() && !is_union(&held) && !self.refines(t)? && !self.reaches(&held, t, true)? && !self.declares_conversion(t, &held, v)?,
        };
        if !apart {
            return Ok(None);
        }
        // (What its value alone decides, a number's conversion, the path may
        // show, or a parameter's calls.)
        let valued = taken.is_none() && self.reaches(&held, t, false)?;
        if valued && (self.number_shown(t, v) || e.0.term.as_ref().is_some_and(|t| self.mentions_open(t))) {
            return Ok(None);
        }
        let number = valued && whole_range(t).is_some();
        let hint = if whole_range(&held).is_some() { "test it first (x >= 0 ? f x : ...), or mark it Dynamic" } else { "round it (round x), divide with quotient, raise to a UInt power, test it first (isInteger x ? f x : ...), or mark it Dynamic" };
        let (held, wanted) = (show::render(self, &held, false)?, show::render(self, t, false)?);
        let refused = unfit(&held, &wanted);
        Ok(Some(if number { refused.hint(hint) } else { refused }))
    }

    // Why a type refuses a value the run knows, of parts it may not: the
    // value's own type, as far as it is known, is apart from it.
    pub(super) fn apart(&mut self, t: &V, v: &V) -> Result<Option<Error>> {
        let Some(held) = self.argument_type(v)? else { return Ok(None) };
        if self.reaches(&held, t, false)? {
            return Ok(None);
        }
        let (held, wanted) = (show::render(self, &held, false)?, show::render(self, t, false)?);
        Ok(Some(unfit(&held, &wanted)))
    }

    // An argument's type: a value's own (within a few steps: an endless list
    // has none to find), or the type of a value only the run knows.
    fn argument_type(&mut self, a: &V) -> Result<Option<V>> {
        match self.force(a) {
            Ok(_) if self.through_dynamic(a)? => Ok(Some(type_named("Dynamic"))),
            Ok(_) => {
                let was = self.checking.as_mut().map(|c| (c.unknown, std::mem::replace(&mut c.typing, true)));
                let t = self.with_steps(300, |e| e.type_of(a).and_then(|t| e.whole_list(t)));
                if let (Some(c), Some((unknown, typing))) = (&mut self.checking, was) {
                    c.unknown = unknown;
                    c.typing = typing;
                }
                match t {
                    // (A value no context has decided yet may be any its
                    // context takes.)
                    Ok(t) if matches!(&*t, Value::Type(u) if u.description.is_some()) && matches!(self.force(a).as_deref(), Ok(Value::Pending(_))) => Ok(Some(self.fresh_var())),
                    Ok(t) => Ok(Some(t)),
                    Err(e) if e.kind == Kind::Unknown => Ok(e.0.typed),
                    // (What a call that makes a part must be shown is the
                    // call's, where the program reads it.)
                    Err(e) if e.fault == Fault::Unshown => Ok(None),
                    Err(e) => self.decided_failure(e),
                }
            }
            Err(e) if e.kind == Kind::Unknown => Ok(e.0.typed.map(|t| self.decided_type(&t))),
            Err(e) => Err(e),
        }
    }

    // Whether a type fits a signature's, binding its variables.
    fn fits(&mut self, t: &V, s: &Sig, binds: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        // (A type variable as a type is written, HashMap a b's parts or _,
        // is what a use decides.)
        let t = &if is_open(t) { self.fresh_var() } else { self.decided_type(t) };
        if is_dynamic(t) && !matches!(s, Sig::Var(_)) {
            return Ok(true);
        }
        // (A type variable takes the type a parameter has: upper x makes x a
        // String.)
        if let (Some(id), false) = (var_id(t), matches!(s, Sig::Var(_))) {
            let Some(wanted) = self.instantiate(s, binds) else { return Ok(true) };
            if let Some(allowed) = self.checking.as_ref().and_then(|c| c.allowed.get(&id).cloned()) {
                if !self.compatible(&wanted, &allowed)? {
                    return Ok(false);
                }
            }
            self.bind_var(id, wanted);
            return Ok(true);
        }
        match s {
            Sig::Var(v) => {
                if let Some((_, bound)) = binds.iter().find(|(n, _)| n == v).cloned() {
                    let bound = self.decided_type(&bound);
                    if let Some(id) = var_id(&bound) {
                        self.bind_var(id, t.clone());
                        return Ok(true);
                    }
                    if let Some(id) = var_id(t) {
                        self.bind_var(id, bound);
                        return Ok(true);
                    }
                    return self.overlaps(t, &bound);
                }
                binds.push((v.clone(), t.clone()));
                Ok(true)
            }
            Sig::Arrow(..) => Ok(true),
            Sig::Items(items) => {
                let mut rest = self.force(t)?;
                if matches!(&*rest, Value::Nil | Value::Cons(..)) {
                    for s in items {
                        let Value::Cons(h, tail) = &*rest.clone() else { return Ok(false) };
                        let h = self.part_known(h)?;
                        if !self.fits(&h, s, binds)? {
                            return Ok(false);
                        }
                        rest = self.force(tail)?;
                    }
                    return Ok(matches!(&*rest, Value::Nil));
                }
                // (A list of any length may have as many.)
                let Some(item) = self.item_type(t)? else { return Ok(false) };
                for s in items {
                    if !self.fits(&item, s, binds)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Sig::Name(n, args) if &**n == "String" && args.is_empty() => Ok(match self.item_type(t)? {
                Some(item) => matches!(&*self.force(&item)?, Value::Type(u) if &*u.name == "Char" && u.family.is_none()),
                None => false,
            }),
            // (A String is a list of Chars to what takes any list, not to what
            // takes a list of numbers: "ab" + 1 fails.)
            Sig::Name(n, args) if &**n == "List" && args.len() == 1 => match self.item_type(t)? {
                Some(_) if is_named(t, "String") && !matches!(&args[0], Sig::Var(_)) && !matches!(&args[0], Sig::Name(c, _) if &**c == "Char") => Ok(false),
                Some(item) => self.fits(&item, &args[0], binds),
                // (A record is the list of its pairs.)
                None if self.pairs_type(t)?.is_some() => {
                    let pairs = self.pairs_type(t)?.unwrap();
                    self.fits(&pairs, s, binds)
                }
                // (A list of several types: each fits alone, as a variable may
                // be any of theirs.)
                None if matches!(&*self.force(t)?, Value::Cons(..)) => {
                    for item in self.positions(t)? {
                        if !self.fits(&item, &args[0], &mut binds.clone())? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                None => Ok(false),
            },
            Sig::Name(n, args) if args.is_empty() => {
                let named = type_named(n);
                let base = self.base_type(t)?;
                Ok(self.within(t, &named)? || self.within(&base, &named)?)
            }
            // (A named type given types, HashMap k v: the same type, each
            // part fitting.)
            Sig::Name(n, args) => match &*self.force(t)? {
                Value::Type(u) if u.name == *n && u.arguments.len() == args.len() => {
                    let parts = u.arguments.clone();
                    for (x, a) in parts.iter().zip(args) {
                        if !self.fits(x, a, binds)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                // (A HashMap's type as typeOf gives one of no parts.)
                Value::Type(u) if u.name == *n && u.arguments.is_empty() => Ok(true),
                _ => Ok(false),
            },
            // (f a: a type given its last part, f the rest: List Int is List
            // given Int, a String a List of Chars.)
            Sig::App(f, args) if args.len() == 1 => {
                let pairs = self.pairs_type(t)?;
                let t = pairs.as_ref().unwrap_or(t);
                let (head, last) = match self.item_type(t)? {
                    Some(item) if !matches!(&*self.force(t)?, Value::Type(u) if u.counts.is_some()) => (type_named("List"), item),
                    _ => match &*self.force(t)? {
                        Value::Type(u) if !u.arguments.is_empty() => {
                            let mut rest = u.arguments.clone();
                            let last = rest.pop().unwrap();
                            (Rc::new(Value::Type(Rc::new(TypeV { name: u.name.clone(), arguments: rest, family: u.family.clone(), choices: vec![], refine: None, counts: None, description: None, read: false }))), last)
                        }
                        _ => return Ok(false),
                    },
                };
                // (One type's head is another's when they are of one name:
                // List's is List's, whatever each holds.)
                let bound = binds.iter().find(|(n, _)| n == f).map(|(_, b)| self.decided_type(b));
                let one = match (&*head, bound.as_deref()) {
                    (Value::Type(a), Some(Value::Type(b))) if !is_variable(a) && !is_variable(b) => {
                        let mut one = a.name == b.name && a.arguments.len() == b.arguments.len();
                        for (x, y) in a.arguments.iter().zip(&b.arguments) {
                            one = one && self.overlaps(x, y)?;
                        }
                        one
                    }
                    _ => self.fits(&head, &Sig::Var(f.clone()), binds)?,
                };
                if !one {
                    return Ok(false);
                }
                self.fits(&last, &args[0], binds)
            }
            Sig::App(..) => Ok(false),
        }
    }

    // Whether a type is a refinement, or names one (Positive).
    pub(super) fn refines(&mut self, t: &V) -> Result<bool> {
        let base = self.base_type(t)?;
        Ok(!Rc::ptr_eq(&base, &self.force(t)?))
    }

    // The type a refinement refines (Positive's Int), as far as it goes; any
    // other type itself.
    fn base_type(&mut self, t: &V) -> Result<V> {
        let mut t = self.force(t)?;
        loop {
            let next = match &*t {
                Value::Type(u) if u.refine.is_some() && u.choices.len() == 1 => u.choices[0].clone(),
                Value::Type(u) => match u.family.as_ref().and_then(|f| f.base.clone()) {
                    Some(b) => b,
                    None => return Ok(t),
                },
                _ => return Ok(t),
            };
            t = self.force(&next)?;
        }
    }

    // A type's part, one only the run knows as the type it is known by.
    fn part_known(&mut self, t: &V) -> Result<V> {
        match self.force(t) {
            Err(Error(e)) if e.kind == Kind::Unknown && e.typed.is_some() => Ok(self.decided_type(&e.typed.unwrap())),
            r => r,
        }
    }
    // A signature's type as it reads with the variables that are decided.
    fn decided_sig(&mut self, s: &Sig, binds: &[(Rc<str>, V)]) -> Result<Sig> {
        let mut each = |args: &[Sig]| args.iter().map(|a| self.decided_sig(a, binds)).collect::<Result<Vec<Sig>>>();
        Ok(match s {
            Sig::Name(n, args) => Sig::Name(n.clone(), each(args)?),
            Sig::Items(items) => Sig::Items(each(items)?),
            Sig::Var(v) => match binds.iter().find(|(n, _)| n == v).map(|(_, t)| self.decided_type(t)) {
                Some(t) if var_id(&t).is_none() && !is_open(&t) => Sig::Name(show::render(self, &t, false)?.into(), vec![]),
                _ => s.clone(),
            },
            _ => s.clone(),
        })
    }
    // Whether a native takes arguments the run knows, by the types its
    // signature relates: insert's entries are of its map's types. (A static
    // run's: the native itself takes a map of any.)
    pub(super) fn takes(&mut self, name: &str, args: &[V]) -> Result<()> {
        let Some(cases) = Engine::signature(name) else { return Ok(()) };
        let [case] = cases.as_slice() else { return Ok(()) };
        let mark = self.var_mark();
        let mut binds = vec![];
        let mut refused = None;
        for (p, a) in parts(case).0.into_iter().zip(args) {
            let Some(t) = self.argument_type(a)? else { continue };
            if matches!(self.fits(&t, p, &mut binds), Ok(false)) {
                let wanted = sig_text(&self.decided_sig(p, &binds)?);
                let given = show::render(self, &t, false)?;
                refused = Some(self.refused(unfit(&given, &wanted), &[a.clone()]));
                break;
            }
        }
        self.var_undo(mark);
        refused.map_or(Ok(()), Err)
    }
    // A list type's item type: List a's a, String's Char, a positional list
    // of one type's that type; None for what is no list type.
    pub(super) fn item_type(&mut self, t: &V) -> Result<Option<V>> {
        let t = self.force(t)?;
        match &*t {
            Value::Type(u) if u.family.is_none() && &*u.name == "List" && u.arguments.len() == 1 => Ok(Some(u.arguments[0].clone())),
            Value::Type(u) if u.family.is_none() && &*u.name == "String" => Ok(Some(type_named("Char"))),
            Value::Type(u) if u.counts.is_some() && u.arguments.len() == 2 => Ok(Some(u.arguments[1].clone())),
            Value::Nil => Ok(Some(type_named("_"))),
            Value::Cons(..) => {
                let mut item: Option<V> = None;
                for h in self.positions(&t)? {
                    item = Some(match item {
                        None => h,
                        Some(i) if var_id(&h).is_some() => i,
                        Some(i) if var_id(&i).is_some() => h,
                        Some(i) if self.within(&h, &i)? => i,
                        Some(i) if self.within(&i, &h)? => h,
                        Some(_) => return Ok(None),
                    });
                }
                Ok(item)
            }
            _ => Ok(None),
        }
    }
    // A positional list type's items, up to where an endless one repeats.
    fn positions(&mut self, t: &V) -> Result<Vec<V>> {
        let mut seen: Vec<*const Value> = vec![];
        let mut items = vec![];
        let mut at = self.force(t)?;
        while let Value::Cons(h, rest) = &*at.clone() {
            if seen.contains(&Rc::as_ptr(&at)) || seen.len() > 1000 {
                break;
            }
            seen.push(Rc::as_ptr(&at));
            items.push(self.part_known(h)?);
            at = self.force(rest)?;
        }
        Ok(items)
    }
    // The type of a record as the list of its pairs, which what takes a list
    // takes; None for what is no record type.
    fn pairs_type(&mut self, t: &V) -> Result<Option<V>> {
        let pair = |v: V| list_of(vec![type_named("String"), v]);
        Ok(match &*self.force(t)? {
            Value::Record(fields) => Some(list_of(fields.iter().map(|(_, f)| pair(f.clone())).collect())),
            Value::Type(_) if is_named(t, "Record") => Some(type_value("List", vec![pair(type_named("_"))])),
            _ => None,
        })
    }

    // One type for several: each that another holds is left out, and more
    // than one left is their union (Int and Number make Number).
    fn union_of(&mut self, types: Vec<V>) -> Result<V> {
        let mut kept: Vec<V> = vec![];
        for t in types {
            let mut held = false;
            for k in &kept {
                if self.within(&t, k)? {
                    held = true;
                    break;
                }
            }
            if held {
                continue;
            }
            let mut rest = vec![];
            for k in kept {
                if !self.within(&k, &t)? {
                    rest.push(k);
                }
            }
            rest.push(t);
            kept = rest;
        }
        if kept.len() == 1 {
            return Ok(kept.pop().unwrap());
        }
        let mut names = vec![];
        for k in &kept {
            names.push(show::render(self, k, false)?);
        }
        Ok(Rc::new(Value::Type(Rc::new(TypeV { name: names.join(" | ").into(), arguments: vec![], family: None, choices: kept, refine: None, counts: None, description: None, read: false }))))
    }

    // A signature's type with its variables bound; None where one is not.
    fn instantiate(&mut self, s: &Sig, binds: &[(Rc<str>, V)]) -> Option<V> {
        match s {
            Sig::Var(v) => match binds.iter().find(|(n, _)| n == v) {
                Some((_, t)) => Some(t.clone()),
                // (One the arguments leave open is a variable of its own.)
                None if self.checking.is_some() => Some(self.fresh_var()),
                None => None,
            },
            Sig::Items(items) => Some(list_of(items.iter().map(|a| self.instantiate(a, binds)).collect::<Option<Vec<V>>>()?)),
            Sig::Name(n, args) => {
                let args: Option<Vec<V>> = args.iter().map(|a| self.instantiate(a, binds)).collect();
                let args = args?;
                Some(if args.is_empty() { type_named(n) } else { type_value(n, args) })
            }
            Sig::App(f, args) => {
                let head = binds.iter().find(|(n, _)| n == f).map(|(_, t)| t.clone())?;
                let mut parts: Vec<V> = match &*head {
                    Value::Type(u) => u.arguments.clone(),
                    _ => return None,
                };
                for a in args {
                    parts.push(self.instantiate(a, binds)?);
                }
                let Value::Type(u) = &*head else { return None };
                Some(Rc::new(Value::Type(Rc::new(TypeV { name: u.name.clone(), arguments: parts, family: u.family.clone(), choices: vec![], refine: None, counts: None, description: None, read: false }))))
            }
            Sig::Arrow(..) => None,
        }
    }
}

fn is_named(t: &V, name: &str) -> bool {
    matches!(&**t, Value::Type(u) if &*u.name == name && u.family.is_none() && u.arguments.is_empty())
}
// The type a family's values are of, its arguments open.
pub(super) fn family_type(f: &Rc<Family>) -> V {
    Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments: vec![], family: Some(f.clone()), choices: vec![], refine: None, counts: None, description: None, read: false })))
}
// A type variable as a type value writes it: _, or a lowercase name nothing
// binds (List a as typeOf gives it).
fn is_open(t: &V) -> bool {
    matches!(&**t, Value::Type(u) if u.family.is_none() && u.arguments.is_empty() && (&*u.name == "_" || u.name.starts_with(char::is_lowercase)))
}
fn is_dynamic(t: &V) -> bool {
    is_named(t, "Dynamic")
}

fn sig_text(s: &Sig) -> String {
    match s {
        Sig::Var(v) => v.to_string(),
        Sig::Items(items) => format!("[{}]", items.iter().map(sig_text).collect::<Vec<_>>().join(",")),
        Sig::Name(n, args) if args.is_empty() => n.to_string(),
        Sig::Name(n, args) => format!("{n} {}", args.iter().map(|a| match a {
            Sig::Name(n, b) if !b.is_empty() || n.contains(' ') && !n.starts_with('[') => format!("({})", sig_text(a)),
            Sig::Arrow(..) => format!("({})", sig_text(a)),
            _ => sig_text(a),
        }).collect::<Vec<_>>().join(" ")),
        Sig::App(f, args) => sig_text(&Sig::Name(f.clone(), args.clone())),
        Sig::Arrow(p, r) => format!("{} -> {}", sig_text(p), sig_text(r)),
    }
}
