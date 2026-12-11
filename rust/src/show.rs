// How values are shown: print, the REPL and the corpus render a value as
// `Interpreter.render` in src/interp.ts does.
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

fn compound(e: &mut Engine, v: &V) -> Result<bool> {
    let v = e.force(v)?;
    Ok(match &*v {
        Value::Variant { family: Some(f), fields, .. } if f.base.is_some() && fields.len() == 1 => {
            let inner = fields[0].clone();
            compound(e, &inner)?
        }
        Value::Variant { fields, .. } => !fields.is_empty(),
        Value::Io(_) | Value::Closure { .. } | Value::Clauses(..) => true,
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
    let v = e.force(v)?;
    let key = Rc::as_ptr(&v) as usize;
    if ancestors.contains(&key) {
        return Err(runtime("cannot display a cyclic nested value"));
    }
    ancestors.push(key);
    let r = render_value(e, &v, raw, ancestors);
    ancestors.pop();
    r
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
        Value::Nil | Value::Cons(..) | Value::Range(..) => {
            let mut items: Vec<String> = vec![];
            let mut separator: Option<&str> = None;
            let mut kinds: Vec<&'static str> = vec![];
            let mut out = String::from("[");
            let mut cur = v.clone();
            let mut count = 0;
            while let Some((h, t)) = e.cell(&cur)? {
                // (A list shows what its code yields: an x <- m item yields nothing.)
                if matches!(e.written(&h).as_ref().map(|(x, _)| &**x), Some(crate::ast::Expr::PatDef { eager: true, .. })) {
                    cur = t;
                    continue;
                }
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
                let field = e.force(&x)?;
                let slot = matches!(&*field, Value::Type(_));
                parts.push(format!("{}{}{}", key_source(&k), if slot { " : " } else { " = " }, render_in(e, &field, false, ancestors)?));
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
            let inner = cell.borrow().clone();
            render_in(e, &inner, raw, ancestors)?
        }
        Value::Thunk(..) => "...".into(),
        Value::Map(pairs) => {
            let items = list_of(pairs.iter().map(|(k, x)| list_of(vec![k.clone(), x.clone()])).collect());
            render_in(e, &items, false, ancestors)?
        }
        // (An undecided value shows as written: return 1 >>= f.)
        Value::Pending(p) => match &**p {
            crate::value::Pending::Return(x) => format!("return {}", argument_text(e, x)?),
            crate::value::Pending::Throw(x) => format!("throw {}", argument_text(e, x)?),
            crate::value::Pending::Bind(m, f) => format!("{} >>= {}", render_in(e, m, false, ancestors)?, function_text(e, f)?),
        },
    })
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

fn function_text(e: &mut Engine, v: &V) -> Result<String> {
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
            format!("(({}) ({}))", render(e, &t, false)?, render(e, &target, false)?)
        }
        Value::Clauses(f, _) => f.clauses.iter().map(|c| if args.is_empty() { clause_source(c) } else { format!("({}){}", clause_source(c), args) }).collect::<Vec<_>>().join("\n"),
        _ => "<function>".into(),
    })
}

pub fn rc_str(s: &str) -> Rc<str> {
    s.into()
}
