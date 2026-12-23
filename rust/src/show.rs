use std::collections::HashMap;
// How values are shown: print, the REPL and the corpus render a value.
use crate::engine::Engine;
use crate::error::{runtime, Result};
use crate::numbers::number_text;
use crate::value::*;
use std::rc::Rc;

pub fn kind_name(v: &Value) -> &'static str {
    match v {
        Value::Num(crate::numbers::Numeric::Int(_), _) => "int",
        Value::Num(crate::numbers::Numeric::Float(_), _) => "float",
        Value::Num(crate::numbers::Numeric::Rat(..), _) => "rational",
        Value::Num(_, _) => "complex",
        Value::Bool(_) => "bool",
        Value::Str(..) => "string",
        Value::Char(_) => "char",
        Value::Nil | Value::Cons(..) => "list",
        Value::Record(_) => "record",
        Value::Variant { .. } => "variant",
        Value::Closure { .. } => "closure",
        Value::Clauses(..) => "clauseFn",
        Value::Native(..) => "native",
        Value::Type(_) => "type",
        Value::Io(_) => "io",
        Value::Thunk(..) => "thunk",
        Value::Mutable(_) => "mutable",
        Value::Map(_) => "hashmap",
        Value::Pending(_) => "pending",
        Value::Pointer(_) => "pointer",
        Value::Range(..) => "range",
    }
}

pub fn string_literal(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            '\0' => out.push_str("\\0"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
pub fn char_literal(c: char) -> String {
    let inner = match c {
        '\\' => "\\\\".to_string(),
        '\n' => "\\n".into(),
        '\t' => "\\t".into(),
        '\r' => "\\r".into(),
        '\x0b' => "\\v".into(),
        '\x0c' => "\\f".into(),
        '\0' => "\\0".into(),
        '\'' => "\\'".into(),
        c => c.to_string(),
    };
    format!("'{}'", inner)
}
pub fn key_source(key: &str) -> String {
    let name = key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'');
    if name { key.into() } else { format!("`{}`", key) }
}

// Whether an item's text has a space outside its string and char literals.
pub fn spaced_item(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != c {
                j += if chars[j] == '\\' { 2 } else { 1 };
            }
            if j < chars.len() {
                i = j + 1;
                continue;
            }
        }
        if c.is_whitespace() {
            return true;
        }
        i += 1;
    }
    false
}
fn number_part(s: &[char]) -> Option<usize> {
    // \.?[0-9][0-9A-Za-z._]*
    let mut i = 0;
    if s.first() == Some(&'.') {
        i += 1;
    }
    if !s.get(i).is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    i += 1;
    while s.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_') {
        i += 1;
    }
    Some(i)
}
pub fn literal_kind(text: &str) -> Option<&'static str> {
    let s: Vec<char> = text.chars().collect();
    let body = if s.first() == Some(&'-') { &s[1..] } else { &s[..] };
    if let Some(n) = number_part(body) {
        let rest = &body[n..];
        if rest.is_empty() || (matches!(rest[0], '/' | '+' | '-') && number_part(&rest[1..]) == Some(rest.len() - 1)) {
            return Some("number");
        }
    }
    let quoted = |q: char| -> bool {
        if s.len() < 2 || s[0] != q || s[s.len() - 1] != q {
            return false;
        }
        let mut i = 1;
        while i < s.len() - 1 {
            if s[i] == '\\' {
                i += 2;
                continue;
            }
            if s[i] == q {
                return false;
            }
            i += 1;
        }
        i == s.len() - 1
    };
    if quoted('"') {
        return Some("string");
    }
    if quoted('\'') && s.len() > 2 {
        return Some("char");
    }
    if text == "True" || text == "False" {
        return Some("Bool");
    }
    if text.starts_with('[') && text.ends_with(']') {
        return Some("list");
    }
    None
}
pub fn items_text(items: &[String]) -> String {
    let mut kinds: Vec<&str> = items.iter().filter_map(|t| literal_kind(t)).collect();
    kinds.sort();
    kinds.dedup();
    let spaced = items.iter().any(|t| spaced_item(t)) || kinds.len() > 1;
    items.join(if spaced { ", " } else { "," })
}

// A value a name with no rule leaves unfinished, as the term it is.
pub fn term_text(e: &mut Engine, v: &V, error: crate::error::Error) -> Result<String> {
    match e.finished(v, &error)? {
        Some(term) => Ok(crate::printer::item_source(&term)),
        None => Err(error),
    }
}

fn compound(e: &mut Engine, v: &V) -> Result<bool> {
    let v = match e.force(v) {
        Err(error) => return Ok(term_text(e, v, error)?.contains(char::is_whitespace)),
        Ok(v) => v,
    };
    Ok(match &*v {
        Value::Variant { family: Some(f), fields, .. } if f.base.is_some() && fields.len() == 1 => {
            let inner = fields[0].clone();
            compound(e, &inner)?
        }
        Value::Variant { fields, .. } => !fields.is_empty(),
        // (A section's parentheses are its own.)
        Value::Closure { params, body, applied, .. } => !applied.is_empty() || crate::printer::section(params, body).is_none(),
        Value::Io(_) | Value::Clauses(..) => true,
        // (A function under its type's contract shows in its own parentheses.)
        Value::Native(Native { kind: NativeKind::Contract { .. }, .. }, _) => false,
        Value::Native(_, applied) => !applied.is_empty(),
        Value::Num(_, _) | Value::Type(_) => render(e, &v, false)?.contains(char::is_whitespace),
        _ => false,
    })
}

pub fn render(e: &mut Engine, v: &V, raw: bool) -> Result<String> {
    render_in(e, v, raw, &mut vec![])
}

// Nested values (not successive cells of a list, which may stream) are
// tracked: a value holding itself has no first element to show.
fn render_in(e: &mut Engine, v: &V, raw: bool, ancestors: &mut Vec<usize>) -> Result<String> {
    let written = v;
    let v = match e.force(v) {
        Err(error) => return term_text(e, v, error),
        Ok(v) => v,
    };
    let key = Rc::as_ptr(&v) as usize;
    if ancestors.contains(&key) {
        return Err(runtime("cannot display a cyclic nested value"));
    }
    ancestors.push(key);
    let r = e.nested(|e| render_value(e, &v, raw, ancestors));
    ancestors.pop();
    // (A part with no code of its own, an item of [1,x] * 2, leaves the whole
    // the term.)
    r.or_else(|error| term_text(e, written, error))
}

fn render_value(e: &mut Engine, v: &V, raw: bool, ancestors: &mut Vec<usize>) -> Result<String> {
    // (A value a program says how to write, to String (Frac n d) = ..., shows
    // as that text wherever it is: print, the REPL, inside a list.)
    if let Some(text) = e.own_text(v)? {
        return Ok(text);
    }
    // (A type as written shows so: Pairs 2 Int, Point.)
    if let Some((name, args, _)) = e.written_type(v) {
        let mut out = name.to_string();
        for a in args {
            let text = render_in(e, &a, false, ancestors)?;
            if compound(e, &a)? {
                out.push_str(&format!(" ({})", text));
            } else {
                out.push(' ');
                out.push_str(&text);
            }
        }
        return Ok(out);
    }
    Ok(match &**v {
        Value::Num(n, name) => number_text(n, name.as_deref() == Some("Float32")),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        Value::Str(s, at) => if raw { s[*at..].to_string() } else { string_literal(&s[*at..]) },
        // (A Char shows as its literal, printed too: print 'h' is 'h'.)
        Value::Char(c) => char_literal(*c),
        Value::Cons(..) if e.repeated_type(v)?.is_some() => {
            let t = e.repeated_type(v)?.unwrap();
            format!("[{}..]", render_in(e, &t, false, ancestors)?)
        }
        // (A list a String's type named is a String, shown as it is read.)
        // (One whose items are not all Chars after all is the list it is.)
        Value::Cons(..) if e.is_named_string(v) && e.whole_text(v)?.is_some() => {
            let text = e.whole_text(v)?.unwrap();
            if raw { text } else { string_literal(&text) }
        }
        Value::Nil | Value::Cons(..) | Value::Range(..) => {
            let mut items: Vec<String> = vec![];
            let mut separator: Option<&str> = None;
            let mut kinds: Vec<&'static str> = vec![];
            let mut out = String::from("[");
            let mut cur;
            let mut count = 0;
            // (A list shows what its code yields: see Engine::code_yields.)
            cur = e.code_yields(v.clone(), vec![]);
            while let Some((h, t)) = e.cell(&cur)? {
                let text = render_in(e, &h, false, ancestors)?;
                count += 1;
                match separator {
                    Some(sep) => {
                        out.push_str(sep);
                        out.push_str(&text);
                    }
                    None => {
                        if let Some(k) = literal_kind(&text) {
                            if !kinds.contains(&k) {
                                kinds.push(k);
                            }
                        }
                        let spaced = spaced_item(&text) || kinds.len() > 1;
                        items.push(text);
                        if spaced || count >= 16 {
                            let sep = if spaced { ", " } else { "," };
                            separator = Some(sep);
                            out.push_str(&items.join(sep));
                        }
                    }
                }
                cur = t;
            }
            if separator.is_none() {
                out.push_str(&items.join(","));
            }
            out.push(']');
            out
        }
        Value::Record(fields) => {
            let mut parts = vec![];
            for (k, x) in fields.clone() {
                let text = render_in(e, &x, false, ancestors)?;
                let slot = match e.force(&x) {
                    Ok(field) => e.slot_field(v, &k, &field, 0)?,
                    Err(_) => false,
                };
                parts.push(format!("{}{}{}", key_source(&k), if slot { " : " } else { " = " }, text));
            }
            format!("[{}]", parts.join(", "))
        }
        // (A named subtype's value is its base's: (5 : Count) shows 5.)
        Value::Variant { family: Some(f), fields, .. } if f.base.is_some() && fields.len() == 1 => render_in(e, &fields[0], raw, ancestors)?,
        Value::Variant { tag, fields, .. } => {
            let mut out = tag.to_string();
            for f in fields.clone() {
                let text = render_in(e, &f, false, ancestors)?;
                if compound(e, &f)? {
                    out.push_str(&format!(" ({})", text));
                } else {
                    out.push(' ');
                    out.push_str(&text);
                }
            }
            out
        }
        Value::Type(t) if &*t.name == "->" && t.family.is_none() && t.arguments.len() == 2 => {
            let (from, to) = (t.arguments[0].clone(), t.arguments[1].clone());
            let fun = matches!(&*e.force(&from)?, Value::Type(u) if &*u.name == "->");
            let left = render_in(e, &from, false, ancestors)?;
            format!("{} -> {}", if fun { format!("({})", left) } else { left }, render_in(e, &to, false, ancestors)?)
        }
        Value::Type(t) if t.description.is_some() => t.description.as_deref().unwrap_or_default().to_string(),
        // (A type the check has not decided is any type: _.)
        Value::Type(t) if t.read && t.name.starts_with('?') => "_".to_string(),
        Value::Type(t) => {
            let mut out = if &*t.name == "$any" || &*t.name == "_" { "_".to_string() } else { t.name.to_string() };
            for a in t.arguments.clone() {
                let text = render_in(e, &a, false, ancestors)?;
                if compound(e, &a)? {
                    out.push_str(&format!(" ({})", text));
                } else {
                    out.push(' ');
                    out.push_str(&text);
                }
            }
            out
        }
        Value::Io(_) => {
            return Err(runtime("an action has no value to show until it runs").hint("run it, then show what it gives: x <- readFile \"f\", then print x"))
        }
        Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) => function_text(e, v)?,
        Value::Mutable(cell) => {
            let inner = e.cell_value(cell);
            render_in(e, &inner, raw, ancestors)?
        }
        Value::Thunk(..) => "...".into(),
        Value::Pointer(p) => format!("Pointer 0x{:x}", p.address),
        Value::Map(pairs) => {
            let items = list_of(pairs.iter().map(|(k, x)| list_of(vec![k.clone(), x.clone()])).collect());
            render_in(e, &items, false, ancestors)?
        }
        // (An undecided value shows as written: return 1 >>= f.)
        // (Inside another value it shows as its source, return "a"; alone,
        // as the list's value, then each instance's.)
        Value::Pending(_) => undecided_text(e, v, ancestors.len() > 1)?,
    })
}

// An undecided value as written: m >>= f, m >> k (f ignoring its argument
// and giving k), return x; alone, return x is each monad's value it may be.
fn undecided_text(e: &mut Engine, v: &V, nested: bool) -> Result<String> {
    let Value::Pending(p) = &**v else { return render(e, v, false) };
    match &**p {
        crate::value::Pending::Bind(m, f) => {
            let (m, f) = (e.reference(m)?, e.force(f)?);
            let left = if matches!(&*m, Value::Pending(_)) { undecided_text(e, &m, true)? } else { render(e, &m, false)? };
            // (The right operand ends the text unless this is nested on the
            // left of another.)
            let right = |e: &mut Engine, x: &V| -> Result<String> {
                let one = matches!(&**x, Value::Closure { .. }) || matches!(&**x, Value::Clauses(cf, _) if cf.clauses.len() == 1);
                if one && !nested {
                    return function_text(e, x);
                }
                let text = function_text(e, x)?;
                Ok(if matches!(&**x, Value::Closure { .. } | Value::Clauses(..)) { format!("({})", text) } else { text })
            };
            let ignored = match &*f {
                Value::Clauses(cf, a) if a.is_empty() && cf.clauses.len() == 1 => {
                    let c = &cf.clauses[0];
                    match (&c.params[..], &*c.body, &c.guard) {
                        ([crate::ast::Pattern::Wildcard], crate::ast::Expr::Var(n), None) => cf.env.get(n),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some(k) = ignored {
                let k = e.reference(&k)?;
                let r = if matches!(&*k, Value::Pending(_)) { undecided_text(e, &k, true)? } else { right(e, &k)? };
                return Ok(format!("{} >> {}", left, r));
            }
            let r = right(e, &f)?;
            Ok(format!("{} >>= {}", left, r))
        }
        // (Each overload it could become, one per line, as source writes it.)
        crate::value::Pending::Call(cf, args, choices) => {
            let mut lines = vec![];
            for &i in choices {
                let Some(head) = e.clause_head(cf, &cf.clauses[i]) else { continue };
                let made = e.chosen_overload(cf, args, choices, &head)?;
                lines.push(render(e, &made, false)?);
            }
            Ok(lines.join("\n"))
        }
        crate::value::Pending::Return(x) | crate::value::Pending::Throw(x) => {
            let (op, throw) = match &**p {
                crate::value::Pending::Return(_) => ("return", false),
                _ => ("throw", true),
            };
            if nested {
                return Ok(format!("{} {}", op, argument_text(e, x)?));
            }
            // (The list's value first, lists being built in, then each
            // instance's, as its source given the value.)
            let list = if throw { nil() } else { list_of(vec![x.clone()]) };
            let mut lines = vec![render(e, &list, false)?];
            for f in e.instances_of(op) {
                let f = e.force(&f)?;
                let text = match &*f {
                    Value::Clauses(cf, applied) => {
                        let mut given = applied.clone();
                        given.push(x.clone());
                        let partial = Rc::new(Value::Clauses(cf.clone(), given));
                        match residual_text(e, &partial)? {
                            Some(t) => t,
                            None => {
                                let made = e.apply_value(&f, x.clone())?;
                                render(e, &made, false)?
                            }
                        }
                    }
                    Value::Native(..) => {
                        let made = e.apply_value(&f, x.clone())?;
                        render(e, &made, false)?
                    }
                    _ => format!("{} {}", render(e, &f, false)?, argument_text(e, x)?),
                };
                if !lines.contains(&text) {
                    lines.push(text);
                }
            }
            Ok(lines.join("\n"))
        }
    }
}

// The operators the prelude binds to intrinsics, shown as the operator.
const OPERATORS: &[(&str, &str)] = &[
    ("intrinsics.apply", "$"), ("intrinsics.or", "||"), ("intrinsics.and", "&&"), ("intrinsics.eq", "=="), ("intrinsics.ne", "!="),
    ("intrinsics.lt", "<"), ("intrinsics.gt", ">"), ("intrinsics.le", "<="), ("intrinsics.ge", ">="), ("intrinsics.cons", "::"),
    ("intrinsics.add", "+"), ("intrinsics.sub", "-"), ("intrinsics.append", "++"), ("intrinsics.mul", "*"), ("intrinsics.div", "/"),
    ("intrinsics.mod", "%"), ("intrinsics.pow", "^"), ("intrinsics.compose", "\\"),
];

// An argument a function was given, as source writes it.
fn argument_text(e: &mut Engine, v: &V) -> Result<String> {
    if let Value::Thunk(_, Some(w)) = &**v {
        return Ok(crate::printer::argument_source(&w.expr));
    }
    if let Value::Thunk(cell, None) = &**v {
        if !matches!(&*cell.borrow(), Thunk::Done(_)) {
            return Ok("...".into());
        }
    }
    let text = render(e, v, false)?;
    Ok(if compound(e, v)? { format!("({})", text) } else { text })
}

fn clause_source(c: &crate::ast::Clause) -> String {
    let params = c.params.iter().map(crate::printer::whole_pattern_source).collect::<Vec<_>>().join(", ");
    let guard = c.guard.as_ref().map(|g| format!(" | {}", crate::printer::guard_source(g))).unwrap_or_default();
    format!("{}{} -> {}", params, guard, crate::printer::source(&c.body))
}

// A partly applied function as what is left of it: the clauses its
// arguments match, without those parameters, the names they bound shown as
// the arguments (g (Int x) y = 1 applied to 1 is y -> 1).
fn residual_text(e: &mut Engine, v: &V) -> Result<Option<String>> {
    use crate::ast::{Clause, Pattern};
    match &**v {
        Value::Closure { params, at, body, applied, .. } if !applied.is_empty() && !params[0].starts_with('$') => {
            let mut values = HashMap::new();
            for (n, x) in params[..*at].iter().zip(applied) {
                values.insert(n.clone(), argument_text(e, x)?);
            }
            let rest: Vec<Pattern> = params[*at..].iter().map(|n| Pattern::Var(n.clone())).collect();
            Ok(Some(residual_source(&rest, body, None, &values)))
        }
        Value::Clauses(cf, applied) if !applied.is_empty() => {
            let k = applied.len();
            let places = if cf.clauses.len() > 1 { e.clause_places(&cf.clauses, &cf.env)? } else { vec![0] };
            let mut matched: Vec<(i32, usize, &Clause, Vec<(Rc<str>, V)>)> = vec![];
            for (n, c) in cf.clauses.iter().enumerate() {
                let mut binds = vec![];
                let mut fits = true;
                let mut score = 0;
                for (p, x) in c.params.iter().zip(applied) {
                    if !e.matches(p, x, &cf.env, &mut binds)? {
                        fits = false;
                        break;
                    }
                    score += e.pattern_score(p, x, &cf.env)?;
                }
                if fits {
                    matched.push((score, places[n], c, binds));
                }
            }
            matched.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let mut lines = vec![];
            let mut catch_all: Vec<(i32, usize)> = vec![];
            for (score, place, c, binds) in &matched {
                let rest = &c.params[k..];
                // (The most the rest can add: 1 for each literal or type.)
                let best = score + rest.iter().filter(|p| matches!(p, Pattern::Int(_) | Pattern::Float(_) | Pattern::Bool(_) | Pattern::Str(_) | Pattern::Char(_) | Pattern::Constr { .. })).count() as i32;
                if catch_all.iter().any(|(s, p)| *s > best || *s == best && p < place) {
                    continue;
                }
                let mut values = HashMap::new();
                for (n, x) in binds {
                    values.insert(n.clone(), argument_text(e, x)?);
                }
                lines.push(residual_source(rest, &c.body, c.guard.as_ref(), &values));
                if c.guard.is_none() && rest.iter().all(|p| matches!(p, Pattern::Var(_) | Pattern::Wildcard)) {
                    catch_all.push((*score, *place));
                }
            }
            Ok(if lines.is_empty() { None } else { Some(lines.join("\n")) })
        }
        _ => Ok(None),
    }
}

fn residual_source(rest: &[crate::ast::Pattern], body: &crate::ast::E, guard: Option<&crate::ast::E>, values: &HashMap<Rc<str>, String>) -> String {
    let body = substitute(body, values);
    if rest.is_empty() {
        return crate::printer::source(&body);
    }
    clause_source(&crate::ast::Clause { params: rest.to_vec(), body, guard: guard.map(|g| substitute(g, values)) })
}

// A copy of e with the free uses of these names replaced by their values' text.
fn substitute(e: &crate::ast::E, values: &HashMap<Rc<str>, String>) -> crate::ast::E {
    use crate::ast::{pattern_names, Expr};
    if values.is_empty() {
        return e.clone();
    }
    let without = |names: Vec<Rc<str>>| -> HashMap<Rc<str>, String> {
        let mut inner = values.clone();
        for n in names {
            inner.remove(&n);
        }
        inner
    };
    match &**e {
        Expr::Var(n) => match values.get(n) {
            Some(t) => Rc::new(Expr::Var(t.as_str().into())),
            None => e.clone(),
        },
        Expr::Lambda { params, body } => {
            let inner = without(params.iter().cloned().collect());
            Rc::new(Expr::Lambda { params: params.clone(), body: substitute(body, &inner) })
        }
        Expr::PatternLambda { params, body, guard } => {
            let inner = without(params.iter().flat_map(pattern_names).collect());
            Rc::new(Expr::PatternLambda { params: params.clone(), body: substitute(body, &inner), guard: guard.as_ref().map(|g| substitute(g, &inner)) })
        }
        Expr::Block { stmts, style } => {
            let names: Vec<Rc<str>> = stmts.iter().flat_map(|s| match &**s {
                Expr::StmDef { name, .. } => vec![name.clone()],
                Expr::PatDef { pattern, .. } => pattern_names(pattern),
                _ => vec![],
            }).collect();
            let inner = without(names);
            Rc::new(Expr::Block { stmts: stmts.iter().map(|s| substitute(s, &inner)).collect(), style: *style })
        }
        Expr::StmDef { name, clauses, declared } => Rc::new(Expr::StmDef {
            name: name.clone(),
            clauses: clauses.iter().map(|c| {
                let inner = without(std::iter::once(name.clone()).chain(c.params.iter().flat_map(pattern_names)).collect());
                crate::ast::Clause { params: c.params.clone(), body: substitute(&c.body, &inner), guard: c.guard.as_ref().map(|g| substitute(g, &inner)) }
            }).collect(),
            declared: *declared,
        }),
        _ => crate::ast::map_children(e, &mut |x| substitute(x, values)),
    }
}

fn function_text(e: &mut Engine, v: &V) -> Result<String> {
    if let Some(text) = residual_text(e, v)? {
        return Ok(text);
    }
    let mut args = String::new();
    let applied = match &**v {
        Value::Closure { applied, .. } | Value::Clauses(_, applied) | Value::Native(_, applied) => applied.clone(),
        _ => vec![],
    };
    for a in &applied {
        args.push(' ');
        args.push_str(&argument_text(e, a)?);
    }
    Ok(match &**v {
        Value::Closure { params, body, .. } => {
            if applied.is_empty() {
                if let Some(section) = crate::printer::section(params, body) {
                    return Ok(section);
                }
            }
            let text = format!("{} -> {}", params.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", "), crate::printer::source(body));
            if applied.is_empty() { text } else { format!("({}){}", text, args) }
        }
        // (A method shows as an overloaded function: its builtin, then each
        // instance, one per line.)
        Value::Native(Native { kind: NativeKind::Named(n), .. }, _) if applied.is_empty() && crate::engine::METHODS.iter().any(|(m, _)| *m == &**n) => {
            let method = crate::engine::METHODS.iter().find(|(m, _)| *m == &**n).map(|(_, m)| *m).unwrap_or_default();
            let mut lines = vec![if method.chars().all(char::is_alphanumeric) { method.to_string() } else { format!("({method})") }];
            for f in e.instances_of(method) {
                let f = e.force(&f)?;
                lines.push(render(e, &f, false)?);
            }
            lines.join("\n")
        }
        Value::Native(Native { kind: NativeKind::Named(n), .. }, _) => {
            let op = OPERATORS.iter().find(|(name, _)| name == &&**n).map(|(_, o)| *o);
            if let (Some(o), 1) = (op, applied.len()) {
                return Ok(format!("({} {})", argument_text(e, &applied[0])?, o));
            }
            let name = match op {
                Some(o) => format!("({})", o),
                None => n.to_string(),
            };
            name + &args
        }
        Value::Native(Native { kind: NativeKind::Constructor { tag, .. }, .. }, _) => tag.to_string() + &args,
        Value::Native(Native { kind: NativeKind::Contract { target, from, to }, .. }, _) => {
            let (target, from, to) = (target.clone(), from.clone(), to.clone());
            let t = Rc::new(Value::Type(Rc::new(TypeV { name: "->".into(), arguments: vec![from, to], family: None, choices: vec![], refine: None, counts: None, description: None, read: false })));
            format!("({} : {})", argument_text(e, &target)?, render(e, &t, false)?)
        }
        Value::Clauses(f, _) => f.clauses.iter().map(|c| if args.is_empty() { clause_source(c) } else { format!("({}){}", clause_source(c), args) }).collect::<Vec<_>>().join("\n"),
        _ => "<function>".into(),
    })
}

pub fn rc_str(s: &str) -> Rc<str> {
    s.into()
}
