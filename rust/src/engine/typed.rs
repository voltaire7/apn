// What a static run holds where it cannot compute a value: the value's type.
// `line <- readStdin` makes line a String whose text only the run reads; a
// native given such a value gives a value of its signature's result type
// (length line is an Int), and one whose arguments no signature fits is the
// program's type error, found before anything runs.
use super::*;

// The natives' signatures, in APN's type syntax: a native with several lists
// each case, tried in order, the first that fits giving the result. Then how
// the run words arguments no case fits, {0} and {1} their types, {p} the
// first case's first parameter.
const USE: &str = "cannot use {0} where {p} is required";
const SIGNATURES: &[(&str, &[&str], &str)] = &[
    ("readStdin", &["IO String"], USE),
    ("getArgs", &["IO (List String)"], USE),
    ("currentTime", &["IO Int"], USE),
    ("zoneOffset", &["IO Int"], USE),
    ("entropy", &["IO Int"], USE),
    ("readFile", &["String -> IO String"], USE),
    ("print", &["a -> IO []"], USE),
    ("debug", &["a -> IO []"], USE),
    ("emit", &["a -> IO []"], USE),
    ("upper", &["String -> String"], USE),
    ("lower", &["String -> String"], USE),
    ("chars", &["String -> List Char"], USE),
    ("fromChars", &["List Char -> String"], USE),
    ("toString", &["a -> String"], USE),
    ("intToString", &["Int -> String"], USE),
    ("length", &["List a -> Int"], USE),
    ("null", &["List a -> Bool"], USE),
    ("head", &["List a -> a"], USE),
    ("tail", &["List a -> List a"], USE),
    ("take", &["Int -> List a -> List a"], USE),
    ("drop", &["Int -> List a -> List a"], USE),
    ("intrinsics.truthy", &["a -> Bool"], USE),
    ("intrinsics.eq", &["a -> b -> Bool"], USE),
    ("intrinsics.ne", &["a -> b -> Bool"], USE),
    ("intrinsics.negate", &["Int -> Int", "Number -> Number", "List Int -> List Int", "List Number -> List Number"], USE),
    ("intrinsics.add", &["Int -> Int -> Int", "Char -> Int -> Char", "Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], "operator '+' cannot combine {0} and {1}"),
    ("intrinsics.sub", &["Int -> Int -> Int", "Char -> Int -> Char", "Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], "operator '-' cannot combine {0} and {1}"),
    ("intrinsics.mul", &["Int -> Int -> Int", "Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], "operator '*' cannot combine {0} and {1}"),
    ("intrinsics.div", &["Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], "operator '/' cannot combine {0} and {1}"),
    ("intrinsics.mod", &["Int -> Int -> Int", "Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], "operator '%' cannot combine {0} and {1}"),
    ("intrinsics.pow", &["Int -> Int -> Int", "Number -> Number -> Number", "List Int -> Int -> List Int", "Int -> List Int -> List Int", "List Int -> List Int -> List Int", "List Number -> Number -> List Number", "Number -> List Number -> List Number", "List Number -> List Number -> List Number"], "operator '^' cannot combine {0} and {1}"),
    ("intrinsics.lt", &["Number -> Number -> Bool", "String -> String -> Bool", "Char -> Char -> Bool"], "cannot compare {0} and {1}"),
    ("intrinsics.gt", &["Number -> Number -> Bool", "String -> String -> Bool", "Char -> Char -> Bool"], "cannot compare {0} and {1}"),
    ("intrinsics.le", &["Number -> Number -> Bool", "String -> String -> Bool", "Char -> Char -> Bool"], "cannot compare {0} and {1}"),
    ("intrinsics.ge", &["Number -> Number -> Bool", "String -> String -> Bool", "Char -> Char -> Bool"], "cannot compare {0} and {1}"),
    ("intrinsics.append", &["String -> String -> String", "List a -> List a -> List a"], "cannot append {0} and {1}"),
];

// A signature's type: a variable, a named type given types, a function, or
// the unit [].
#[derive(Clone)]
enum Sig {
    Var(Rc<str>),
    Name(Rc<str>, Vec<Sig>),
    Arrow(Box<Sig>, Box<Sig>),
    Unit,
}

fn parse_sig(text: &str) -> Sig {
    let words: Vec<String> = text.replace('(', " ( ").replace(')', " ) ").split_whitespace().map(str::to_string).collect();
    let mut at = 0;
    let s = arrow(&words, &mut at);
    debug_assert!(at == words.len(), "signature {text}");
    s
}
fn arrow(w: &[String], at: &mut usize) -> Sig {
    let left = applied(w, at);
    if w.get(*at).is_some_and(|x| x == "->") {
        *at += 1;
        return Sig::Arrow(Box::new(left), Box::new(arrow(w, at)));
    }
    left
}
fn applied(w: &[String], at: &mut usize) -> Sig {
    let head = atom(w, at);
    match head {
        Sig::Name(n, mut args) if args.is_empty() => {
            while w.get(*at).is_some_and(|x| x != "->" && x != ")") {
                args.push(atom(w, at));
            }
            Sig::Name(n, args)
        }
        other => other,
    }
}
fn atom(w: &[String], at: &mut usize) -> Sig {
    let word = w[*at].clone();
    *at += 1;
    match word.as_str() {
        "(" => {
            let s = arrow(w, at);
            *at += 1;
            s
        }
        "[]" => Sig::Unit,
        _ if word.starts_with(char::is_lowercase) => Sig::Var(word.into()),
        _ => Sig::Name(word.into(), vec![]),
    }
}
// A signature's parameters and its result.
fn split(s: &Sig) -> (Vec<Sig>, Sig) {
    let mut params = vec![];
    let mut s = s.clone();
    while let Sig::Arrow(p, r) = s {
        params.push(*p);
        s = *r;
    }
    (params, s)
}
fn mentions(s: &Sig, v: &str) -> bool {
    match s {
        Sig::Var(n) => &**n == v,
        Sig::Name(_, args) => args.iter().any(|a| mentions(a, v)),
        Sig::Arrow(p, r) => mentions(p, v) || mentions(r, v),
        Sig::Unit => false,
    }
}

fn type_value(name: &str, arguments: Vec<V>) -> V {
    Rc::new(Value::Type(Rc::new(TypeV { name: name.into(), arguments, family: None, choices: vec![], refine: None, counts: None, description: None, read: false })))
}

// A value of a type the static run knows and a value it does not: forcing it
// fails as what only the run knows, carrying the type.
pub(super) fn of_type(t: V) -> V {
    deferred(move |_| {
        let mut e = Error::new(Kind::Unknown, "not known before the run", None);
        e.typed = Some(t);
        Err(e)
    })
}

impl Engine {
    fn signature(name: &str) -> Option<Vec<Sig>> {
        SIGNATURES.iter().find(|(n, ..)| *n == name).map(|(_, cases, _)| cases.iter().map(|c| parse_sig(c)).collect())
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
        let Some(cases) = Engine::signature(name) else { return Err(untyped(met)) };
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
        let mut combinations: Vec<Vec<Option<V>>> = vec![vec![]];
        for t in &types {
            let members = match t {
                Some(t) => match &**t {
                    Value::Type(u) if !u.choices.is_empty() && u.refine.is_none() => u.choices.iter().map(|c| Some(c.clone())).collect(),
                    _ => vec![Some(t.clone())],
                },
                None => vec![None],
            };
            combinations = combinations.into_iter().flat_map(|c| members.iter().map(move |m| {
                let mut c = c.clone();
                c.push(m.clone());
                c
            })).collect();
            if combinations.len() > 64 {
                return Err(untyped(met));
            }
        }
        let mut results: Vec<(bool, V)> = vec![];
        for combination in combinations {
            let found = results.len();
            for (params, result) in &cases {
                let mut binds: Vec<(Rc<str>, V)> = vec![];
                let mut fits = true;
                for (p, t) in params.iter().zip(&combination) {
                    let Some(t) = t else { continue };
                    if matches!(p, Sig::Arrow(..)) {
                        continue;
                    }
                    // (A type that fails to be worked out, as an item nothing
                    // reads may, is no type the call is known by.)
                    let Ok(fit) = self.fits(t, p, &mut binds) else { return Err(untyped(met)) };
                    if !fit {
                        fits = false;
                        break;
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
                results.push((io, made));
                // (Given a Dynamic, every case it may fit gives the result: it
                // is checked against the one it takes when the call runs.)
                if !combination.iter().any(|t| t.as_ref().is_some_and(is_dynamic)) {
                    break;
                }
            }
            if results.len() == found {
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
                let wanted = cases.first().and_then(|(p, _)| p.first()).map(sig_text).unwrap_or_default();
                let wording = SIGNATURES.iter().find(|(n, ..)| *n == name).map_or(USE, |(_, _, w)| *w);
                return err(wording.replace("{0}", shown.first().map_or("", |s| s.as_str())).replace("{1}", shown.get(1).map_or("", |s| s.as_str())).replace("{p}", &wanted));
            }
        }
        if results.is_empty() {
            return Err(untyped(met));
        }
        let io = results[0].0;
        let made = self.union_of(results.into_iter().map(|(_, t)| t).collect())?;
        Ok(if io { self.action(move |_| Ok(IoStep::Done(of_type(made.clone())))) } else { Step::Val(of_type(made)) })
    }

    // A value only the run knows that a native's signature reads, before the
    // native runs: a parameter of a named type is one the native forces.
    pub(super) fn typed_argument(&mut self, name: &str, args: &[V]) -> Result<Option<Error>> {
        let Some(cases) = Engine::signature(name) else { return Ok(None) };
        let (params, _) = split(&cases[0]);
        for (p, a) in params.iter().zip(args) {
            if matches!(p, Sig::Name(..) | Sig::Unit) {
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

    // A typed pattern given a value only the run knows, decided by its type:
    // it takes a value of a type within its own, and none of a type apart
    // from it. (None: no such value, or one it may or may not take.)
    pub(super) fn typed_member(&mut self, t: &V, v: &V) -> Result<Option<Option<V>>> {
        if self.checking.is_none() {
            return Ok(None);
        }
        let held = match self.force(v) {
            Err(e) if e.kind == Kind::Unknown && e.typed.is_some() => e.typed.unwrap(),
            _ => return Ok(None),
        };
        if self.within(&held, t)? {
            return Ok(Some(Some(v.clone())));
        }
        if !self.within(t, &held)? {
            return Ok(Some(None));
        }
        Ok(None)
    }

    // An ascription of a value only the run knows: the value, of a type
    // within the one ascribed; an error, of a type apart from it.
    pub(super) fn typed_ascription(&mut self, t: &V, v: &V) -> Result<Option<V>> {
        if !matches!(&**t, Value::Type(_)) {
            return Ok(None);
        }
        match self.typed_member(t, v)? {
            Some(Some(x)) => Ok(Some(x)),
            Some(None) => match self.typed_refusal(t, v)? {
                Some(reason) => err(reason),
                None => Ok(None),
            },
            None => Ok(None),
        }
    }

    // Why a type refuses a value only the run knows: its type is apart.
    pub(super) fn typed_refusal(&mut self, t: &V, v: &V) -> Result<Option<String>> {
        if !matches!(&**t, Value::Type(_)) || !matches!(self.typed_member(t, v)?, Some(None)) {
            return Ok(None);
        }
        let Err(e) = self.force(v) else { return Ok(None) };
        let Some(held) = e.typed else { return Ok(None) };
        let (held, wanted) = (show::render(self, &held, false)?, show::render(self, t, false)?);
        Ok(Some(format!("cannot use {held} where {wanted} is required")))
    }


    // An argument's type: a value's own (within a few steps: an endless list
    // has none to find), or the type of a value only the run knows.
    fn argument_type(&mut self, a: &V) -> Result<Option<V>> {
        match self.force(a) {
            Ok(_) if self.through_dynamic(a)? => Ok(Some(type_named("Dynamic"))),
            Ok(_) => {
                let was = self.checking.as_ref().is_some_and(|c| c.unknown);
                let t = self.with_steps(300, |e| e.type_of(a));
                if let Some(c) = &mut self.checking {
                    c.unknown = was;
                }
                match t {
                    Ok(t) => Ok(Some(t)),
                    Err(e) if e.kind == Kind::Unknown => Ok(e.typed),
                    Err(_) => Ok(None),
                }
            }
            Err(e) if e.kind == Kind::Unknown => Ok(e.typed),
            Err(e) => Err(e),
        }
    }

    // Whether a type fits a signature's, binding its variables.
    fn fits(&mut self, t: &V, s: &Sig, binds: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        if is_dynamic(t) && !matches!(s, Sig::Var(_)) {
            return Ok(true);
        }
        match s {
            Sig::Var(v) => {
                if let Some((_, bound)) = binds.iter().find(|(n, _)| n == v).cloned() {
                    return Ok(self.within(t, &bound)? || self.within(&bound, t)?);
                }
                binds.push((v.clone(), t.clone()));
                Ok(true)
            }
            Sig::Arrow(..) => Ok(true),
            Sig::Unit => Ok(matches!(&*self.force(t)?, Value::Nil)),
            Sig::Name(n, args) if &**n == "String" && args.is_empty() => Ok(match self.item_type(t)? {
                Some(item) => matches!(&*self.force(&item)?, Value::Type(u) if &*u.name == "Char" && u.family.is_none()),
                None => false,
            }),
            // (A String is a list of Chars to what takes any list, not to what
            // takes a list of numbers: "ab" + 1 fails.)
            Sig::Name(n, args) if &**n == "List" && args.len() == 1 => match self.item_type(t)? {
                Some(_) if is_named(t, "String") && !matches!(&args[0], Sig::Var(_)) && !matches!(&args[0], Sig::Name(c, _) if &**c == "Char") => Ok(false),
                Some(item) => self.fits(&item, &args[0], binds),
                None => Ok(false),
            },
            Sig::Name(n, args) if args.is_empty() => {
                let named = type_named(n);
                self.within(t, &named)
            }
            Sig::Name(..) => Ok(false),
        }
    }

    // A list type's item type: List a's a, String's Char, a positional list
    // of one type's that type; None for what is no list type.
    fn item_type(&mut self, t: &V) -> Result<Option<V>> {
        let t = self.force(t)?;
        match &*t {
            Value::Type(u) if u.family.is_none() && &*u.name == "List" && u.arguments.len() == 1 => Ok(Some(u.arguments[0].clone())),
            Value::Type(u) if u.family.is_none() && &*u.name == "String" => Ok(Some(type_named("Char"))),
            Value::Type(u) if u.counts.is_some() && u.arguments.len() == 2 => Ok(Some(u.arguments[1].clone())),
            Value::Nil => Ok(Some(type_named("_"))),
            Value::Cons(..) => {
                // (A positional list's items, up to where an endless one repeats.)
                let mut seen: Vec<*const Value> = vec![];
                let mut item: Option<V> = None;
                let mut at = t.clone();
                while let Value::Cons(h, rest) = &*at {
                    if seen.contains(&Rc::as_ptr(&at)) || seen.len() > 1000 {
                        break;
                    }
                    seen.push(Rc::as_ptr(&at));
                    let h = self.force(h)?;
                    item = Some(match item {
                        None => h,
                        Some(i) if self.within(&h, &i)? => i,
                        Some(i) if self.within(&i, &h)? => h,
                        Some(_) => return Ok(None),
                    });
                    let next = self.force(rest)?;
                    at = next;
                }
                Ok(item)
            }
            _ => Ok(None),
        }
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
            Sig::Var(v) => binds.iter().find(|(n, _)| n == v).map(|(_, t)| t.clone()),
            Sig::Unit => Some(nil()),
            Sig::Name(n, args) => {
                let args: Option<Vec<V>> = args.iter().map(|a| self.instantiate(a, binds)).collect();
                let args = args?;
                Some(if args.is_empty() { type_named(n) } else { type_value(n, args) })
            }
            Sig::Arrow(..) => None,
        }
    }
}

fn is_named(t: &V, name: &str) -> bool {
    matches!(&**t, Value::Type(u) if &*u.name == name && u.family.is_none() && u.arguments.is_empty())
}
fn is_dynamic(t: &V) -> bool {
    is_named(t, "Dynamic")
}

fn sig_text(s: &Sig) -> String {
    match s {
        Sig::Var(v) => v.to_string(),
        Sig::Unit => "[]".into(),
        Sig::Name(n, args) if args.is_empty() => n.to_string(),
        Sig::Name(n, args) => format!("{n} {}", args.iter().map(|a| match a {
            Sig::Name(_, b) if !b.is_empty() => format!("({})", sig_text(a)),
            Sig::Arrow(..) => format!("({})", sig_text(a)),
            _ => sig_text(a),
        }).collect::<Vec<_>>().join(" ")),
        Sig::Arrow(p, r) => format!("{} -> {}", sig_text(p), sig_text(r)),
    }
}
