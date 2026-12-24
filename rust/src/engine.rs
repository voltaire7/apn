// The evaluator: lazy graph reduction over the
// parsed program. A value is computed only when something needs it (a
// thunk, shared once computed); an application in tail position continues
// the evaluation loop instead of nesting, so loops run in constant stack.
use crate::ast::*;
use crate::bigint::BigInt;
use crate::error::{mistyped, misvalued, runtime, unfit, unshown, Error, Fault, Kind, Result};
use crate::numbers::{self, Numeric};
use crate::parser::{self, Fixities, Fixity};
use crate::show;
use crate::value::*;
use std::hash::Hasher;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(crate) mod typed;
mod proofs;
mod solve;
mod together;

const DO_SOURCE: &str = include_str!("../../lib/std/do.apn");
const STACK_LIMIT: usize = 20_000;
// How many steps of S and K reduce a tree's argument before it is asked for.
const REDUCTIONS: usize = 1_000;

// The natives: name and arity. Those the prelude also defines (MODELED)
// run as themselves; their definitions are what they mean.
pub const NATIVES: &[(&str, usize)] = &[
    ("exit", 1), ("repl", 0),
    ("intrinsics.match", 2), ("$intersection", 2), ("$returned", 2), ("$mapped", 2), ("$in_monad", 3), ("insert", 2), ("lookup", 2), ("has", 2), ("remove", 2), ("keys", 1), ("values", 1), ("print", 1), ("emit", 1), ("debug", 1), ("compile", 2), ("typeOf", 1), ("isType", 2), ("head", 1),
    ("tail", 1), ("length", 1), ("null", 1), ("iterate", 2), ("enumerate", 1), ("map", 2), ("filter", 2), ("foldl", 3),
    ("foldr", 3), ("take", 2), ("drop", 2), ("zipWith", 3), ("fail", 1),
    ("set", 2), ("while", 2), ("for", 2), ("intrinsics.seq", 2), ("intrinsics.bind", 2),
    ("intrinsics.negate", 1), ("intrinsics.range", 3), ("intrinsics.record", 1), ("intrinsics.ap", 2),
    ("intrinsics.return", 1), ("intrinsics.throw", 1), ("intrinsics.isFunction", 1), ("intrinsics.successor", 1),
    ("intrinsics.tag", 3), ("intrinsics.get", 2), ("intrinsics.with", 3), ("intrinsics.union", 1),
    ("intrinsics.intersection", 1), ("intrinsics.truthy", 1), ("intrinsics.refine", 2), ("intrinsics.apply", 2),
    ("intrinsics.or", 2), ("intrinsics.and", 2), ("intrinsics.eq", 2), ("intrinsics.ne", 2), ("intrinsics.lt", 2),
    ("intrinsics.gt", 2), ("intrinsics.le", 2), ("intrinsics.ge", 2), ("intrinsics.cons", 2), ("intrinsics.add", 2),
    ("intrinsics.sub", 2), ("intrinsics.append", 2), ("intrinsics.mul", 2), ("intrinsics.div", 2),
    ("intrinsics.mod", 2), ("intrinsics.pow", 2), ("intrinsics.compose", 2), ("intrinsics.import", 1),
    ("intrinsics.runFile", 1), ("intrinsics.readFileFrom", 1), ("intrinsics.syntax", 1), ("intrinsics.written", 1), ("intrinsics.eval", 1),
    ("intrinsics.lambda", 2), ("intrinsics.yields", 1), ("intrinsics.runs", 1), ("intrinsics.binding", 1),
    ("intrinsics.bound", 2), ("to", 2), ("from", 2), ("format", 2), ("pairs", 1), ("parse", 1), ("intrinsics.with", 3),
    ("intrinsics.parse", 1), ("intrinsics.fixity", 1), ("step", 2),
];
const MODELED: &[(&str, &str)] = &[
    ("head", "head"), ("tail", "tail"), ("null", "null"), ("drop", "drop"), ("filter", "filter"), ("iterate", "iterate"),
    ("take", "take"), ("foldl", "foldl"), ("foldr", "foldr"), ("length", "length"), ("enumerate", "enumerate"), ("zipWith", "zipWith"),
    ("keys", "keys"), ("values", "values"), ("has", "has"), ("lookup", "lookup"), ("remove", "remove"), ("insert", "insert"),
    ("$", "intrinsics.apply"), ("\\", "intrinsics.compose"), ("&&", "intrinsics.and"), ("||", "intrinsics.or"),
];
// The natives a module sees beside the prelude.
pub const STANDARD_NATIVES: &[(&str, usize)] = &[
    ("readFile", 1), ("bracket", 3), ("withFile", 2), ("readStdin", 0), ("readLine", 0), ("getArgs", 0), ("chars", 1), ("fromChars", 1), ("upper", 1), ("lower", 1),
    ("entropy", 0), ("currentTime", 0), ("zoneOffset", 0), ("toJson", 1), ("prettyJson", 1), ("fromJson", 1),
    ("sendRequest", 5), ("p5Object", 2), ("p5SketchType", 0), ("withLibrary", 3), ("allocate", 2), ("peek", 2), ("poke", 3), ("offset", 2), ("nullPointer", 1),
];

// The intrinsics that are methods, by the name each is bound to: a type's
// instances of one are found by the type (its value's, or the one a context
// expects for return and throw). (to and from join as other functions do.)
pub const METHODS: &[(&str, &str)] = &[("map", "map"), ("intrinsics.return", "return"), ("intrinsics.throw", "throw"), ("intrinsics.bind", ">>="), ("intrinsics.ap", "<*>")];

// The built-in types, less the prelude's.
pub const TYPE_NAMES: &[&str] = &[
    "Int", "UInt", "Int8", "UInt8", "Int16", "UInt16", "Int32", "UInt32", "Int64", "UInt64", "Int128", "UInt128", "Char", "Float",
    "Float32", "Float64", "Fraction", "Complex", "ComplexExact", "Number", "Real", "Integer", "Exact", "Inexact", "Dynamic",
    "Mutable", "Pointer", "HashMap", "Bool", "String", "Record", "Function", "Type", "Variant", "IO",
];

// What a function is known by, across its partial applications.
#[derive(Clone, PartialEq, Eq, Hash)]
enum FnKey {
    Clauses(usize),
    Native(Rc<str>),
    Constructor(Rc<str>),
}

pub enum Step {
    Val(V),
    Tail(E, Env),
}

pub struct Engine {
    pub checked: bool,
    // Whether functions run as their trees of S and K (apn --sk, sk.rs).
    pub sk: bool,
    // Whether membership is being decided without casting (isType: 1.0 is
    // no Int), which the program's own code, forced meanwhile, does not see.
    exact: bool,
    // The source of each program run that succeeded, in order: what compile
    // replays (compile.rs).
    pub sources: Vec<String>,
    // Each function's tree, by its code (held, so its address stays its own).
    translations: FastMap<(usize, String), (E, Option<Rc<crate::sk::Tree>>)>,
    pub stdout: String,
    // What native actions yield, as types (see yields).
    io_types: FastMap<usize, (std::rc::Weak<Value>, V)>,
    // (Swept of the actions gone once it has doubled.)
    io_types_kept: usize,
    // Whether a conversion is implicit (a pattern's, a slot's): exact only.
    implicit: bool,
    // While a checked program is run statically before its run (see check):
    // the cells it set, and whether it met what it cannot know.
    checking: Option<Checking>,
    // Whether printing writes out at once (a program run from the command line).
    pub echo: bool,
    pub program: Env,
    fixities: Fixities,
    depth: usize,
    // Expansions made once per expression (a do-block's, an update's), each
    // held with its expression, which a freed one's address may come to name.
    do_blocks: FastMap<*const Expr, (std::rc::Weak<Expr>, E)>,
    // Steps left before a run stops (the corpus runner's bound), if any.
    pub budget: Option<u64>,
    // The prelude's names, the scope a module runs in (never its importer's).
    prelude: Env,
    // Modules imported so far, by file or folder, and those being imported.
    modules: FastMap<String, V>,
    importing: FastSet<String>,
    // The folder of the file running (imports and loads resolve from it).
    pub source_dir: std::path::PathBuf,
    // The running program's folder: imports search up to it.
    pub program_dir: std::path::PathBuf,
    // Clauses joined to a function by types declared elsewhere (map f (Some
    // x) = ... beside Option), by the function they join, oldest first, each
    // with the scope it was written in.
    attachments: FastMap<FnKey, Vec<(V, usize, Rc<str>)>>,
    // Conversions under way (a to instance ascribing again stops).
    converting: usize,
    // The prelude's definition of each native it models (see MODELED), by
    // the native's name: what typeOf describes the native as.
    modeled: FastMap<Rc<str>, V>,
    // Whether the call running is one written where a type goes (see union).
    type_operands: bool,
    // What each function's clauses extend (see extends), by the function.
    extensions: FastMap<usize, (std::rc::Weak<Value>, V)>,
    // The pairs of functions being compared (a function naming itself).
    comparing: Vec<(usize, usize)>,
    // Clause functions a program defines for the methods (see METHODS), by
    // method, newest last: tried newest first.
    instances: FastMap<&'static str, Vec<V>>,
    // The code a record was written as ([x = 1] keeps x = 1), by the
    // record, which ++ reads: [x = 1] ++ [x + 1] is the code [x = 1, x + 1].
    record_code: crate::collect::Records,
    record_code_kept: usize,
    // The values that failed since an action or a statement last ran.
    failed: FastMap<usize, (V, Error)>,
    // The heads of types inferred, by the code, with what its names held.
    heads: FastMap<usize, (E, Vec<(Rc<str>, Option<V>)>, Option<Rc<str>>)>,
    // The natives' signatures, parsed, by their text.
    pub signatures: FastMap<&'static str, Option<E>>,
    // The type a value was made as by ascription, which typeOf gives
    // (([1,2] : Vect 2 Int) is a Vect 2 Int), by the value.
    declared: FastMap<usize, (std::rc::Weak<Value>, V)>,
    declared_kept: usize,
    // The fields of a record bound to their value (x = Float) rather than
    // declared with a type, a slot (x : Float), by the record's address.
    bound_fields: FastMap<usize, (std::rc::Weak<Value>, Rc<Vec<Rc<str>>>)>,
    bound_fields_kept: usize,
    // The places of a match's alternatives (see clause_places), by their code.
    // (Each entry holds what its key's addresses name, which so stay theirs.)
    match_places: FastMap<Vec<usize>, (Vec<E>, Vec<V>, Vec<usize>)>,
    // The list cells a String's type named: a list of Chars that is a
    // String, shown and typed as one (String = List Char).
    strings: FastMap<usize, std::rc::Weak<Value>>,
    // The item types of empty lists made from lists that had items
    // (tail ["a"] holds Strings, none of them).
    empty_items: FastMap<usize, (std::rc::Weak<Value>, V)>,
    // The Char types type variables read off text (see text_char).
    // Text's Chars as type variables read them, each with the name its text had.
    text_chars: Vec<(std::rc::Weak<Value>, Option<V>)>,
    // The names code's x <- m items bind before it runs (see code_item).
    running: Vec<std::rc::Weak<Value>>,
    // The literals a list or record was written as (see literal).
    literals: FastMap<usize, (std::rc::Weak<Value>, E)>,
    // Each union of list types given its arguments, made once (Pairs Int).
    shape_cache: FastMap<String, V>,
    // The unions of list types unfolding makes, by their members.
    unions_made: FastMap<Vec<usize>, V>,
    // The cells a List T conversion made, with T: a tail already converted
    // to the type is kept as it is, so a list made by recursion converts once.
    converted: FastMap<usize, (std::rc::Weak<Value>, V)>,
    // A type a capitalized definition gives, as written (Pairs 2 Int, Point):
    // the name, its arguments and the type it makes, by the named copy.
    as_written: FastMap<usize, (std::rc::Weak<Value>, Rc<str>, Vec<V>, V)>,
    converted_kept: usize,
    describing: FastSet<Rc<str>>,
    // The standard natives a module sees beside the prelude.
    standard: Env,
    // The input readStdin reads, all of it, once read (or given: the corpus);
    // a terminal's is not kept, as each read takes what is typed next.
    pub stdin: Option<String>,
    // How much of it the run has read: readStdin gives the rest.
    stdin_read: usize,
    // What getArgs gives: the command line's arguments after the program.
    pub args: Vec<String>,
    // Whether a run follows the check: only then is its input (arguments,
    // stdin) the program's, read through the snapshot that run uses.
    run_follows: bool,
    // Where files are read: the disk, or a browser's bundle.
    pub files: crate::files::Files,
    // Whether the program is a file run once, not a REPL's entries.
    pub file: bool,
    // The REPL session repl opens, where the command line gives one.
    pub interactive: Option<fn(&mut Engine)>,
    // Whether the last statement run was an action (the REPL does not echo
    // an action's empty result, as GHCi does not echo ()).
    pub ran_action: bool,
}

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(runtime(message))
}

impl Engine {
    pub fn new(checked: bool) -> Result<Engine> {
        Engine::with_prelude(checked, true)
    }
    // An engine with the prelude, or (apn --no-prelude) only the intrinsics.
    pub fn with_prelude(checked: bool, use_prelude: bool) -> Result<Engine> {
        let globals = scope(None, false);
        for t in TYPE_NAMES {
            globals.set(t, type_named(t));
        }
        let mut intrinsics = vec![];
        for (name, arity) in NATIVES.iter().chain(numbers::NUMBER_NATIVES) {
            let v = Rc::new(Value::Native(Native { kind: NativeKind::Named((*name).into()), arity: *arity }, vec![]));
            match name.strip_prefix("intrinsics.") {
                Some(field) => intrinsics.push((Rc::<str>::from(field), v)),
                None => globals.set(name, v),
            }
        }
        globals.set("intrinsics", Rc::new(Value::Record(intrinsics)));
        let prelude_scope = scope(Some(&globals), false);
        let mut engine = Engine { checked, sk: false, exact: false, sources: vec![], translations: Default::default(), io_types: Default::default(), io_types_kept: 64, implicit: false, checking: None, stdout: String::new(), echo: false, program: prelude_scope.clone(), fixities: Default::default(), depth: 0, do_blocks: Default::default(), budget: None, prelude: prelude_scope.clone(), modules: Default::default(), importing: Default::default(), source_dir: std::path::PathBuf::from("."), program_dir: std::path::PathBuf::from("."), attachments: FastMap::default(), converting: 0, modeled: Default::default(), comparing: vec![], type_operands: false, extensions: Default::default(), instances: Default::default(), record_code: Default::default(), record_code_kept: 64, failed: Default::default(), heads: Default::default(), signatures: Default::default(), declared: Default::default(), declared_kept: 64, bound_fields: Default::default(), bound_fields_kept: 64, match_places: Default::default(), strings: Default::default(), empty_items: Default::default(), text_chars: vec![], running: vec![], literals: Default::default(), shape_cache: Default::default(), unions_made: Default::default(), converted: Default::default(), converted_kept: 64, as_written: Default::default(), describing: Default::default(), standard: prelude_scope.clone(), stdin: None, stdin_read: 0, args: vec![], run_follows: true, files: Default::default(), file: false, ran_action: false, interactive: None };
        // (A native of no arguments is an action: repl.)
        for (name, _) in NATIVES.iter().filter(|(_, arity)| *arity == 0) {
            let v = match engine.call_native(name, vec![nil()])? {
                Step::Val(v) => v,
                Step::Tail(..) => nil(),
            };
            globals.set(name, v);
        }
        let source = |text: &str| if use_prelude { text.to_string() } else { String::new() };
        let prelude = crate::ast::RECORDING.with(|r| {
            r.set(false);
            let p = parser::parse(&source(parser::PRELUDE_SOURCE));
            r.set(true);
            p
        })?;
        let modeled: HashSet<&str> = MODELED.iter().map(|(n, _)| *n).collect();
        let (definitions, statements): (Vec<TopLevel>, Vec<TopLevel>) = prelude.statements.into_iter().partition(|s| matches!(s, TopLevel::Def { name, .. } if modeled.contains(&**name)));
        let mut env = engine.program.clone();
        engine.run_in(&statements, &prelude.fixities, &mut env)?;
        engine.program = env;
        for (name, native) in MODELED {
            let clauses: Vec<Clause> = definitions.iter().filter_map(|s| match s {
                TopLevel::Def { name: n, clauses } if &**n == *name => Some(clauses.clone()),
                _ => None,
            }).flatten().collect();
            let Some(first) = clauses.first() else { continue };
            let here = scope(Some(&engine.program), false);
            let arity = first.params.len();
            let definition = Rc::new(Value::Clauses(Rc::new(ClauseFn { name: (*name).into(), clauses, arity, env: here.clone(), fallback: None, shape: Default::default() }), vec![]));
            here.set(name, definition.clone());
            engine.modeled.insert((*native).into(), definition);
        }
        for (name, native) in MODELED {
            if name != native {
                let field = native.strip_prefix("intrinsics.").unwrap();
                let v = engine.field_of_intrinsics(field);
                engine.program.root().set(name, v);
            }
        }
        let do_program = crate::ast::RECORDING.with(|r| {
            r.set(false);
            let p = parser::parse(&source(DO_SOURCE));
            r.set(true);
            p
        })?;
        let mut env = engine.program.clone();
        engine.run_in(&do_program.statements, &do_program.fixities, &mut env)?;
        engine.program = env;
        // The program's scope: the natives' and the prelude's names, each of
        // its own (a program's clauses for one extend it).
        let program = scope(Some(&globals), false);
        let mut names: Vec<(Rc<str>, V)> = vec![];
        let mut s = Some(engine.program.clone());
        while let Some(sc) = s {
            if Rc::ptr_eq(&sc, &globals) {
                break;
            }
            for (k, v) in sc.vars.borrow().iter() {
                if !names.iter().any(|(n, _)| n == k) {
                    names.push((k.clone(), v.clone()));
                }
            }
            s = sc.parent.clone();
        }
        // (An alias of a native, (+) = intrinsics.add, is it from the start:
        // counted reads what an operator is, and computes nothing to.)
        for (_, v) in &names {
            engine.function_root(v);
        }
        let prelude_names = scope(Some(&globals), false);
        for (k, v) in globals.vars.borrow().iter() {
            program.set(k, v.clone());
        }
        for (k, v) in names {
            program.set(&k, v.clone());
            prelude_names.set(&k, v);
        }
        engine.program = program;
        engine.standard = scope(Some(&prelude_names), false);
        engine.prelude = prelude_names;
        for (name, arity) in STANDARD_NATIVES {
            let native = Rc::new(Value::Native(Native { kind: NativeKind::Named((*name).into()), arity: (*arity).max(1) }, vec![]));
            // (A native of no arguments is an action: currentTime.)
            let v = if *arity == 0 { engine.call_native(name, vec![nil()]).map(|s| match s { Step::Val(v) => v, Step::Tail(..) => nil() })? } else { native };
            engine.standard.set(name, v);
        }
        engine.stdout.clear();
        Ok(engine)
    }

    fn field_of_intrinsics(&self, field: &str) -> V {
        let Some(r) = self.program.get("intrinsics") else { return nil() };
        if let Value::Record(fields) = &*r {
            if let Some((_, v)) = fields.iter().find(|(k, _)| &**k == field) {
                return v.clone();
            }
        }
        nil()
    }

    // A program checked without running it (apn --check).
    pub fn check_only(&mut self, source: &str) -> Result<()> {
        self.check_alone(&parser::parse(source)?)
    }
    // An expression checked so in the program's scope.
    pub fn check_expression(&mut self, e: &E) -> Result<()> {
        self.check_alone(&parser::Program { statements: vec![TopLevel::Expr(e.clone())], fixities: Default::default() })
    }
    fn check_alone(&mut self, program: &parser::Program) -> Result<()> {
        self.run_follows = false;
        let r = self.check(program);
        self.run_follows = true;
        r
    }
    // f as a check does it, performing nothing; what it cannot know ends it.
    pub fn statically(&mut self, f: impl FnOnce(&mut Engine) -> Result<()>) -> Result<()> {
        self.checking = Some(Checking::default());
        self.run_follows = false;
        let r = f(self);
        let r = self.reported(r);
        self.run_follows = true;
        self.checking = None;
        r.map_err(|e| self.type_error(e.clone()).unwrap_or(e))
    }
    // A program run in this engine's scope: its value, its last statement's.
    pub fn run(&mut self, source: &str) -> Result<V> {
        let program = parser::parse(source)?;
        if self.checked {
            self.check(&program)?;
        }
        // (A failed checked run leaves the scope as it was, the names it
        // defined there too; an unchecked one keeps what it defined.)
        let before = self.program.clone();
        let root = before.root();
        let defined = root.vars.borrow().clone();
        let mut env = self.program.clone();
        // (Its source is the program's while it runs: compile there reads it.)
        self.sources.push(source.to_string());
        let r = self.run_in(&program.statements, &program.fixities, &mut env);
        if r.is_err() && self.checked {
            *root.vars.borrow_mut() = defined;
            self.sources.pop();
        }
        self.program = if r.is_ok() { env } else { before };
        r
    }

    // A program run again as compile's executable runs it (compile.rs): its
    // definitions as written, which give the values they gave (only actions
    // have effects); each x <- m whose names recorded gives binds what it
    // gave instead of running m (a recorded failure is raised where the name
    // is used); one recorded gives nothing for runs again; any other action
    // is not run.
    pub fn replay(&mut self, source: &str, recorded: &dyn Fn(&str) -> Option<std::result::Result<String, String>>) -> Result<()> {
        let program = parser::parse(source)?;
        let mut env = self.program.clone();
        for statement in &program.statements {
            match statement {
                // (Opening a record defines its names: [..] = std.io.)
                TopLevel::Expr(e) if is_use(e).is_none() => {}
                TopLevel::PatDef { pattern, eager: true, .. } => {
                    let names = pattern_names(pattern);
                    let given: Vec<_> = names.iter().map(|n| recorded(n)).collect();
                    if names.is_empty() || given.iter().any(|g| g.is_none()) {
                        self.run_in(std::slice::from_ref(statement), &program.fixities, &mut env)?;
                        continue;
                    }
                    let mut binds = vec![];
                    for (n, g) in names.into_iter().zip(given) {
                        let value = match g.unwrap() {
                            Ok(text) => {
                                let e = crate::snapshot::data_expression(&text)?;
                                thunk(&e, &env)
                            }
                            Err(reason) => deferred(move |_| Err(mistyped(reason))),
                        };
                        binds.push((n, value));
                    }
                    self.bind_names(&mut env, binds);
                }
                _ => {
                    self.run_in(std::slice::from_ref(statement), &program.fixities, &mut env)?;
                }
            }
        }
        self.program = env;
        Ok(())
    }
    // The program's scope as runs leave it.
    pub fn program_scope(&self) -> Env {
        self.program.clone()
    }
    // f with at most steps steps to take (the run's budget, if smaller, kept).
    pub fn with_steps<T>(&mut self, steps: u64, f: impl FnOnce(&mut Engine) -> T) -> T {
        let saved = self.budget;
        self.budget = Some(saved.map_or(steps, |b| b.min(steps)));
        if let Some(c) = &mut self.checking {
            c.bounded += 1;
            c.outer.push(saved);
        }
        let given = self.budget.unwrap_or(0);
        let r = f(self);
        // (What it spent is spent of the budget around it.)
        let used = given.saturating_sub(self.budget.unwrap_or(0));
        let around = match &mut self.checking {
            Some(c) => {
                c.bounded -= 1;
                c.outer.pop().unwrap_or(saved)
            }
            None => saved,
        };
        self.budget = around.map(|b| b.saturating_sub(used));
        r
    }

    // A checked program is run first statically: pure code as it runs,
    // cells written beside themselves, nothing printed; what it cannot know
    // (a clock, a spent budget) ends the check, and a failure it reaches
    // is the program's type error, before anything runs.
    fn check(&mut self, program: &parser::Program) -> Result<()> {
        let saved = (self.instances.clone(), self.attachments.clone(), self.fixities.clone(), self.modules.clone(), self.budget);
        self.checking = Some(Checking::default());
        typed::forget_terms();
        if let Some(n) = check_steps() {
            self.budget = Some(self.budget.map_or(n, |b| b.min(n)));
        }
        let outer = self.program.clone();
        let mut at = Some(outer.clone());
        while let (Some(s), Some(c)) = (at.filter(|s| !Rc::ptr_eq(s, &self.prelude)), &mut self.checking) {
            c.earlier.insert(Rc::as_ptr(&s));
            at = s.parent.clone();
        }
        let mut env = trial(&outer);
        self.program = env.clone();
        // (Its value is typed too: read through, as showing it would.)
        let shown = matches!(program.statements.last(), Some(TopLevel::Expr(_)));
        let result = self.run_in(&program.statements, &program.fixities, &mut env).and_then(|v| {
            self.read_through(&v, !shown, &mut vec![])
        });
        // (What it could not know, or left to the run, ends no check: the
        // rest is code of its own.)
        let mut result = self.reported(result);
        // (Then each value the program binds that nothing read, and each
        // function the run did not call, run on what it cannot know: its
        // parameters. No run follows these, so their input is not known.)
        let follows = std::mem::replace(&mut self.run_follows, false);
        if result.is_ok() {
            let r = self.check_unforced(&env, &outer);
            result = self.reported(r);
        }
        if result.is_ok() {
            let r = self.probe_uncalled(&env, &outer);
            result = self.reported(r);
        }
        // (And each function given a function's type, which may never have been
        // called with what that type takes.)
        while let (Ok(()), Some((_, f, from))) = (&result, self.checking.as_mut().and_then(|c| c.contracts.pop())) {
            let r = self.probe_contract(&f, &from);
            result = self.reported(r);
        }
        self.run_follows = follows;
        // (Then every name the program reads, run or not, must be bound.)
        let result = result.and_then(|()| {
            if self.checking.as_ref().is_some_and(|c| c.unknown) {
                return Ok(());
            }
            match unbound_in(&program.statements, &env, self) {
                Some(error) => Err(error),
                None => Ok(()),
            }
        });
        let result = result.map_err(|e| self.names_where(e, program, &env));
        let mut state = self.checking.take().unwrap_or_default();
        crate::collect::after(0);
        uncomputed(std::mem::take(&mut state.held));
        if std::env::var("APN_CHECK_TRACE").is_ok() { eprintln!("check: {:?} unknown={}", result.as_ref().err().map(|e| e.to_string()), state.unknown); }
        (self.instances, self.attachments, self.fixities, self.modules, self.budget) = saved;
        self.program = outer;
        match result {
            Err(e) if e.kind == Kind::Runtime => match self.type_error(e) {
                Some(t) => Err(t),
                None => Ok(()),
            },
            other => other,
        }
    }
    // An unbound name's failure, saying where the name is: defined inside a
    // definition of this program or of an input before it, whose value or
    // field it is, or in a standard module it does not import. (A misspelling
    // is hinted where the name is read, whose scope tells.)
    fn names_where(&mut self, error: Error, program: &parser::Program, env: &Env) -> Error {
        let Some(name) = error.name.clone().filter(|_| error.unbound()) else { return error };
        let earlier: Vec<parser::Program> = self.sources.clone().iter().filter_map(|s| parser::parse(s).ok()).collect();
        let place = std::iter::once(program).chain(earlier.iter().rev()).find_map(|p| defined_inside(&p.statements, &name));
        if let Some((owner, field)) = place {
            if field {
                return error.hint(format!("write `{owner}.{name}`"));
            }
            let held = env.get(&owner).map(|v| self.type_name(&v)).unwrap_or_default();
            let action = held.rsplit(" -> ").next().is_some_and(|t| t.starts_with("IO "));
            let last = if action { format!("return {name}") } else { name.to_string() };
            // (A function's result is its caller's to bind.)
            let bound = if held.contains(" -> ") { String::new() } else { format!(", then `{name} {} {owner}`", if action { "<-" } else { "=" }) };
            return error.hint(format!("end `{owner}` with `{last}`{bound}"));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(module) = crate::lsp::standard_exports().get(&name).and_then(|m| m.first()) {
            return error.hint(format!("add `[..] <- import \"{module}\"` to use `{name}`"));
        }
        error
    }
    // A step of the check: the failure it reports, if any.
    fn reported(&mut self, r: Result<()>) -> Result<()> {
        let unknown = self.checking.as_mut().is_some_and(|c| std::mem::take(&mut c.unknown));
        match r {
            Err(e) if e.kind == Kind::Unknown || e.kind == Kind::Runtime && (unknown || e.run || e.fault == Fault::Unknown) => Ok(()),
            r => r,
        }
    }
    // A value read through, as using it all would: its items and fields,
    // each computed; an action in it is not run, a function not called, and a
    // part only the run knows is of its type already.
    // (open: a list's items not shown are code, which may read a name that
    // only code joined before them binds: f u = [n + 1].)
    fn read_through(&mut self, v: &V, open: bool, within: &mut Vec<usize>) -> Result<()> {
        let mut spine = vec![];
        let mut at = match self.force_spine(v, &mut spine) {
            Err(e) if e.kind == Kind::Unknown && e.typed.is_some() => return Ok(()),
            r => r?,
        };
        while let Some((h, t)) = if matches!(&*at, Value::Cons(..)) { self.cell(&at)? } else { None } {
            let written = if open { self.written(&h) } else { None };
            if !written.is_some_and(|(e, env)| unbound_expr(&e, &mut vec![], &env, self).is_some()) {
                self.read_through(&h, open, within)?;
            }
            at = match self.force_spine(&t, &mut spine) {
                Err(e) if e.kind == Kind::Unknown && e.typed.is_some() => return Ok(()),
                r => r?,
            };
        }
        let key = Rc::as_ptr(&at) as *const u8 as usize;
        if within.contains(&key) {
            return Ok(());
        }
        let parts: Vec<V> = match &*at {
            Value::Record(fields) => fields.iter().map(|(_, x)| x.clone()).collect(),
            Value::Variant { fields, .. } => fields.clone(),
            Value::Map(pairs) => pairs.iter().flat_map(|(k, x)| [k.clone(), x.clone()]).collect(),
            _ => return Ok(()),
        };
        within.push(key);
        let r = parts.iter().try_for_each(|x| self.read_through(x, open, within));
        within.pop();
        r
    }
    // The functions a program defines that its static run did not call,
    // each clause's body run with its parameters unknown: a failure the
    // checker decides that does not depend on them is the program's type
    // error (h x = g -1 fails whatever x is). A failure a fail written there
    // gives is the clause's purpose, and one an unknown reaches no failure.
    fn probe_uncalled(&mut self, env: &Env, outer: &Env) -> Result<()> {
        if self.checking.as_ref().is_some_and(|c| c.unknown) {
            return Ok(());
        }
        // (The program's scopes, newest first, up to the prelude's.)
        let mut scopes: Vec<usize> = vec![];
        let mut names: Vec<V> = vec![];
        let mut s = Some(env.clone());
        while let Some(sc) = s {
            if Rc::ptr_eq(&sc, outer) {
                break;
            }
            scopes.push(Rc::as_ptr(&sc) as usize);
            names.extend(sc.vars.borrow().values().cloned());
            s = sc.parent.clone();
        }
        // (Each clause, and the type its result is of where it is known: a
        // constructor's own body, its last clause, gives the constructor's,
        // a rule before it any value, sine 0 = 0.)
        // (With the clauses before it that have no guard.)
        type Earlier = Rc<Vec<Option<Vec<Pattern>>>>;
        let mut probes: Vec<(Vec<Pattern>, E, Env, Option<Rc<Family>>, Earlier, usize)> = vec![];
        let mut seen = HashSet::new();
        for v in &names {
            let (v, makes) = match &**v {
                Value::Native(Native { kind: NativeKind::Constructor { logic: Some(l), family, .. }, .. }, applied) if applied.is_empty() => (l, family.clone()),
                _ => (v, None),
            };
            let before: Earlier = Rc::new(match &**v {
                Value::Clauses(cf, _) => cf.clauses.iter().map(|c| c.guard.is_none().then(|| c.params.clone())).collect(),
                _ => vec![],
            });
            let (key, clauses, at) = match &**v {
                Value::Clauses(cf, applied) if applied.is_empty() => (Rc::as_ptr(cf) as usize, cf.clauses.iter().map(|c| (c.params.clone(), c.body.clone())).collect::<Vec<_>>(), cf.env.clone()),
                Value::Closure { params, at: 0, body, env, .. } => (Rc::as_ptr(body) as usize, vec![(params.iter().map(|p| Pattern::Var(p.clone())).collect(), body.clone())], env.clone()),
                _ => continue,
            };
            let mine = at.parent.as_ref().is_some_and(|p| scopes.contains(&(Rc::as_ptr(p) as usize)));
            if !mine || !seen.insert(key) {
                continue;
            }
            let last = clauses.len() - 1;
            for (n, (params, body)) in clauses.into_iter().enumerate() {
                probes.push((params, body, at.clone(), makes.clone().filter(|_| n == last), before.clone(), n));
            }
        }
        for (params, body, at, makes, before, n) in probes {
            if fails_directly(&body) {
                continue;
            }
            let here = parameters(&at, vec![]);
            let mut lengths = vec![];
            for p in &params {
                // (A name a parameter before it bound stays what it is, as one
                // its type mentions and the program defines does.)
                let types = free_heads(p);
                let bound: Vec<Rc<str>> = pattern_names(p).into_iter().filter(|n| !here.vars.borrow().contains_key(n) && !types.contains(n)).collect();
                let captured: Vec<Rc<str>> = types.into_iter().filter(|n| here.get(n).is_none()).collect();
                for n in &bound {
                    here.set(n, deferred(|_| Err(crate::error::Error::new(Kind::Unknown, "not known before the run", None))));
                }
                // (A name a type captures is a type no one knows: what is
                // wrong whatever it is, 5 : List a, is wrong.)
                for n in &captured {
                    let t = self.fresh_var();
                    here.set(n, t);
                }
                self.bind_parts(p, None, &here)?;
                lengths.extend(self.length_named(p, &[bound, captured].concat(), &here)?);
            }
            self.probe(&mut |e: &mut Engine| {
                if let Some(c) = &mut e.checking {
                    c.facts.extend(lengths.iter().map(|t| (t.clone(), true)));
                }
                let bound: Vec<V> = here.vars.borrow().values().cloned().collect();
                if !bound.iter().all(|v| e.in_refinement(v, false)) || e.taken_before(&before[..n.min(before.len())], &params, &at, &here) {
                    return Ok(());
                }
                let v = e.eval(&body, &here)?;
                if let Some(f) = &makes {
                    e.makes(f, &v)?;
                }
                e.used(&v)
            })?;
        }
        // (The actions it holds and nothing runs, each run as a call's is.)
        for v in names {
            if let Ok(x) = self.look(&v) {
                if matches!(&*x, Value::Io(_)) && !self.checking.as_ref().is_some_and(|c| c.ran.contains(&(Rc::as_ptr(&x) as *const u8 as usize))) {
                    self.probe(&mut |e: &mut Engine| e.used(&x))?;
                }
            }
        }
        Ok(())
    }
    // What a probed clause's pattern binds, each name a value of its type: one
    // its uses decide where none is written, one of that type where one is
    // ((name : String) is a String). The type may name a parameter before it:
    // s is a String after False, for (flag : Bool) -> (flag ? Int : String).
    // (t: the type the pattern's value is of, where it is written.)
    fn bind_parts(&mut self, p: &Pattern, t: Option<V>, here: &Env) -> Result<()> {
        // (A typed pattern's own: that of a name so typed.)
        let written = match p {
            Pattern::Schema { type_, value, written_first } => Some((Pattern::Schema { type_: type_.clone(), value: Box::new(Pattern::Var("$v".into())), written_first: *written_first }, &**value)),
            Pattern::TypeBind { name, value } => Some((Pattern::TypeBind { name: name.clone(), value: Box::new(Pattern::Var("$v".into())) }, &**value)),
            Pattern::Constr { tag, args, typed: true, head } => args.split_last().map(|(value, types)| {
                let mut args = types.to_vec();
                args.push(Pattern::Var("$v".into()));
                (Pattern::Constr { tag: tag.clone(), args, typed: true, head: *head }, value)
            }),
            _ => None,
        };
        if let Some((typed, value)) = written {
            let t = self.parameter_type(&typed, here)?.map(|(_, t)| t);
            return self.bind_parts(value, t, here);
        }
        match p {
            Pattern::Var(n) => {
                let t = t.unwrap_or_else(|| self.fresh_var());
                let v = self.of_parameter(t);
                here.set(n, v);
            }
            // (n.(0 : Int) and n.(k : Int), a signature's name beside a
            // clause's own: what it names is what the other is.)
            Pattern::As { left, right } => {
                self.bind_parts(right, t.clone(), here)?;
                match (&**left, self.taken(right, here)) {
                    (Pattern::Var(n), Some(v)) => here.set(n, v),
                    (left, _) => self.bind_parts(left, t, here)?,
                }
            }
            Pattern::List(items) => {
                for item in items {
                    let t = self.typed_item(t.as_ref())?;
                    self.bind_parts(item, t, here)?;
                }
            }
            Pattern::Cons { head, tail, op: None } => {
                let item = self.typed_item(t.as_ref())?.unwrap_or_else(|| self.fresh_var());
                self.bind_parts(head, Some(item.clone()), here)?;
                self.bind_parts(tail, Some(typed::type_value("List", vec![item])), here)?;
            }
            Pattern::Guarded { value, .. } => self.bind_parts(value, t, here)?,
            // (A constructor's fields are of the types it declares.)
            Pattern::Constr { tag, args, .. } => {
                let family = match here.get(tag).as_deref() {
                    Some(Value::Native(Native { kind: NativeKind::Constructor { family: Some(f), .. }, .. }, applied)) if applied.is_empty() => Some(f.clone()),
                    _ => None,
                };
                let at = family.as_ref().and_then(|f| f.def.variants.iter().position(|v| v.tag == *tag && v.arity == args.len() && v.result.is_none()));
                let types = match (&family, at) {
                    (Some(f), Some(n)) => {
                        let arguments = match t.as_deref() {
                            Some(Value::Type(u)) if u.family.as_ref().is_some_and(|g| Family::same(f, g)) => u.arguments.clone(),
                            _ => vec![],
                        };
                        self.variant_types(f, n, &arguments).into_iter().map(Some).collect()
                    }
                    _ => vec![None; args.len()],
                };
                for (a, t) in args.iter().zip(types) {
                    self.bind_parts(a, t, here)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    // The type of a list type's items.
    fn typed_item(&mut self, t: Option<&V>) -> Result<Option<V>> {
        match t {
            Some(t) => self.item_type(t),
            None => Ok(None),
        }
    }
    // A constructor's body gives a value of its type: any other is an error
    // of the check.
    fn makes(&mut self, family: &Rc<Family>, v: &V) -> Result<()> {
        let x = match self.force(v) {
            Err(e) if e.kind == Kind::Unknown => match e.0.typed {
                Some(t) => self.decided_type(&t),
                None => return Ok(()),
            },
            r => r?,
        };
        let typed = match &*x {
            Value::Variant { family: Some(f), .. } => Family::same(f, family),
            Value::Type(t) => t.family.as_ref().map_or(typed::var_id(&x).is_some() || takes_any(&x) || !t.choices.is_empty(), |f| Family::same(f, family)),
            Value::Num(..) | Value::Str(..) | Value::Bool(_) | Value::Char(_) | Value::Nil | Value::Cons(..) | Value::Variant { .. } => false,
            _ => true,
        };
        if typed {
            return Ok(());
        }
        Err(unfit(&if matches!(&*x, Value::Type(_)) { show::render(self, &x, false)? } else { self.type_name(&x) }, &family.name))
    }
    // A function given the type from -> to, run on a value of from only the
    // run knows: what it gives must be of to (m : Int -> Int -> Int and m n =
    // k -> "a" is wrong though nothing calls m 1 2).
    fn probe_contract(&mut self, f: &V, from: &V) -> Result<()> {
        let whole = match self.force(from) {
            Ok(t) => matches!(&*t, Value::Type(_) | Value::Cons(..)) && !self.has_variable(&t),
            Err(_) => false,
        };
        self.probe(&mut |e: &mut Engine| {
            let t = if whole { from.clone() } else { e.fresh_var() };
            let x = e.of_parameter(t);
            let v = e.apply_value(f, x)?;
            e.used(&v)
        })
    }
    // Whether a type has a variable in it (a -> [a]).
    fn has_variable(&mut self, t: &V) -> bool {
        match self.force(t).as_deref() {
            Ok(t @ Value::Type(u)) => takes_any(t) || u.arguments.iter().any(|a| self.has_variable(a)),
            // (A list of types: an endless one, [Int..], is of the first.)
            Ok(Value::Cons(..)) => match self.each_type(t) {
                Ok(Some(items)) => items.iter().any(|i| self.has_variable(i)),
                _ => self.item_type(t).ok().flatten().is_none_or(|i| self.has_variable(&i)),
            },
            _ => false,
        }
    }
    // Whether a clause before a probed one takes its parameters on this path,
    // where one is of a union: after f (b : Bool) = 0, the x of f x is no Bool.
    fn taken_before(&mut self, before: &[Option<Vec<Pattern>>], params: &[Pattern], at: &Env, here: &Env) -> bool {
        let Some(given) = params.iter().map(|p| self.taken(p, here)).collect::<Option<Vec<V>>>() else { return false };
        if before.is_empty() || !given.iter().any(|v| self.of_union(v)) {
            return false;
        }
        before.iter().flatten().any(|clause| {
            let mut binds = vec![];
            clause.iter().zip(&given).all(|(p, v)| matches!(self.matches_or_choose(p as *const Pattern as usize, p, v, at, &mut binds), Ok(true)))
        })
    }
    // The one value a clause's pattern takes: a literal, or its name's here.
    fn taken(&self, p: &Pattern, here: &Env) -> Option<V> {
        match p {
            Pattern::Var(n) => here.get(n),
            Pattern::Int(k) => Some(num(Numeric::Int(k.clone()))),
            Pattern::Float(f) => Some(num(Numeric::Float(*f))),
            Pattern::Str(x) => Some(string(x)),
            Pattern::Char(c) => Some(Rc::new(Value::Char(*c))),
            Pattern::Bool(b) => Some(boolean(*b)),
            Pattern::Schema { value, .. } => self.taken(value, here),
            Pattern::Constr { args, typed: true, .. } => self.taken(args.last()?, here),
            _ => None,
        }
    }
    // A value used as a caller may: an action run, any other read through.
    fn used(&mut self, v: &V) -> Result<()> {
        let v = self.reference(v)?;
        match &*v {
            Value::Io(_) => self.run_stmt(v).map(|_| ()),
            Value::Pending(_) => Ok(()),
            _ => self.read_through(&v, true, &mut vec![]),
        }
    }
    // Code run on what is not known, apart from the program's own run (its
    // cells left as they were): the type failure it reaches, if any.
    fn probe(&mut self, run: &mut dyn FnMut(&mut Engine) -> Result<()>) -> Result<()> {
        let written = self.checking.as_mut().map(|c| {
            c.probing = true;
            std::mem::take(&mut c.cells)
        });
        // (A probe is a guess at what a call might do: it gets a budget of its
        // own, a part of the check's.)
        let budget = self.budget;
        self.budget = Some(budget.map_or(PROBE_STEPS, |b| b.min(PROBE_STEPS)));
        let r = self.explore(run);
        let used = PROBE_STEPS - self.budget.unwrap_or(0).min(PROBE_STEPS);
        self.budget = budget.map(|b| b.saturating_sub(used));
        let mut unknown = false;
        if let (Some(c), Some(written)) = (self.checking.as_mut(), written) {
            c.probing = false;
            c.cells = written;
            // (What one probe could not know says nothing of the next.)
            unknown = std::mem::take(&mut c.unknown);
        }
        match r {
            Err(e) if e.kind == Kind::Runtime && !unknown && e.shown() && e.fault != Fault::Call => {
                if std::env::var("APN_CHECK_TRACE").is_ok() { eprintln!("probe: {}", e); }
                Err(e)
            }
            _ => Ok(()),
        }
    }
    // A failure a static run reached, as the check reports it: it happens
    // whenever the program runs, so it is an error before it does, unless it
    // is the run's own (Error::of_run).
    fn type_error(&mut self, mut e: crate::error::Error) -> Option<crate::error::Error> {
        if e.run {
            return None;
        }
        e.kind = Kind::Type;
        Some(e)
    }
    // The failure of a call that always fails so, worded by a static run as
    // what it is there.
    fn failing(&self, why: &str) -> Error {
        let always = if self.checking.is_some() { "this call fails whenever it runs: " } else { "" };
        runtime(format!("{always}{why}")).of(Fault::Call)
    }
    // A record read by a name that is none of its fields.
    fn no_field(&self, key: &str) -> Error {
        mistyped(format!("{} '{key}'", if self.checking.is_some() { "missing field" } else { "record has no field" }))
    }
    // Why a pattern cannot take a value, where a typed part of it cannot
    // take the number given there: its type's own failure (300 is out of
    // range for UInt8, -1 is not in Positive).
    fn mismatch_reason(&mut self, p: &Pattern, v: &V, env: &Env) -> Result<Option<Error>> {
        Ok(match p {
            Pattern::Constr { tag, args, typed: true, .. } if args.len() == 1 => {
                let Some(t) = env.get(tag) else { return Ok(None) };
                match self.type_reason(&t, v)? {
                    Some(r) => Some(r),
                    None => self.mismatch_reason(&args[0], v, env)?,
                }
            }
            // ((List _) xs: the type the head makes of its arguments.)
            Pattern::Constr { tag, args, typed: true, .. } if args.len() > 1 => {
                let Some(mut t) = env.get(tag) else { return Ok(None) };
                for a in &args[..args.len() - 1] {
                    let part = match a {
                        Pattern::Wildcard => type_named("_"),
                        Pattern::Constr { tag, args, .. } if args.is_empty() => match env.get(tag) {
                            Some(x) => x,
                            None => return Ok(None),
                        },
                        Pattern::Int(k) => num(Numeric::Int(k.clone())),
                        // (A name bound before is its value; a free one any type.)
                        Pattern::Var(n) => env.get(n).unwrap_or_else(|| type_named(n)),
                        _ => return Ok(None),
                    };
                    t = match self.apply_value(&t, part) {
                        Ok(x) => x,
                        Err(_) => return Ok(None),
                    };
                }
                self.type_reason(&t, v)?
            }
            Pattern::Schema { type_, value, .. } => {
                // (A _ in the type is any type, as the match reads it, and so
                // is a free name: Vect 2 a.)
                let here = scope(Some(env), false);
                here.set(" any", type_named("_"));
                let mut free = vec![];
                type_variables(type_, false, &mut free);
                for n in free {
                    if here.get(&n).is_none() {
                        here.set(&n, type_named(&n));
                    }
                }
                let t = match self.eval(&any_items(type_), &here) {
                    Ok(t) => t,
                    Err(_) => return Ok(None),
                };
                match self.type_reason(&t, v)? {
                    Some(r) => Some(r),
                    None => self.mismatch_reason(value, v, env)?,
                }
            }
            Pattern::List(ps) => {
                let x = self.force(v)?;
                if !matches!(&*x, Value::Nil | Value::Cons(..)) {
                    return Ok(None);
                }
                let items = self.elements(&x)?;
                if items.len() != ps.len() {
                    return Ok(Some(misvalued(format!("length mismatch: expected {}, got {}", ps.len(), items.len()))));
                }
                for (q, y) in ps.iter().zip(&items) {
                    if let Some(r) = self.mismatch_reason(q, y, env)? {
                        return Ok(Some(r));
                    }
                }
                None
            }
            // (A list too short for a :: inside the pattern: x :: y :: z
            // given [1] wants at least one more.)
            Pattern::Cons { head, tail, op: None } => {
                let x = self.force(v)?;
                if !matches!(&*x, Value::Nil | Value::Cons(..)) {
                    return Ok(None);
                }
                let Some((h, t)) = self.cell(&x)? else { return Ok(None) };
                if let Some(r) = self.mismatch_reason(head, &h, env)? {
                    return Ok(Some(r));
                }
                let rest = self.force(&t)?;
                if matches!(&**tail, Pattern::Cons { op: None, .. }) && matches!(&*rest, Value::Nil) {
                    return Ok(Some(misvalued("length mismatch: expected at least 1, got 0")));
                }
                self.mismatch_reason(tail, &rest, env)?
            }
            Pattern::Constr { tag, args, typed: false, .. } if !args.is_empty() => {
                let x = self.force(v)?;
                match &*x {
                    Value::Variant { tag: t, fields, .. } if t == tag && fields.len() == args.len() => {
                        for (q, y) in args.iter().zip(fields.clone().iter()) {
                            if let Some(r) = self.mismatch_reason(q, y, env)? {
                                return Ok(Some(r));
                            }
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        })
    }
    // Whether a static run's value crossed a Dynamic boundary.
    fn through_dynamic(&mut self, v: &V) -> Result<bool> {
        let r = self.reference(v)?;
        let x = self.force(&r)?;
        // (A mark names the value it was made for, not its address, which a
        // later value may reuse once it is freed.)
        if self.checking.as_ref().is_none_or(|c| c.dynamic.is_empty()) {
            return Ok(false);
        }
        let marked = |c: &Checking, v: &V| c.dynamic.get(&(Rc::as_ptr(v) as *const u8 as usize)).is_some_and(|w| w.upgrade().is_some_and(|m| Rc::ptr_eq(&m, v)));
        Ok(self.checking.as_ref().is_some_and(|c| marked(c, &r) || marked(c, &x)))
    }
    // What a value is, said in a message: its type, or its kind where that
    // cannot be told.
    fn type_name(&mut self, v: &V) -> String {
        let was = self.checking.as_ref().is_some_and(|c| c.unknown);
        let named = self.type_of(v).and_then(|t| show::render(self, &t, false));
        if let Some(c) = &mut self.checking {
            c.unknown = was;
        }
        named.unwrap_or_else(|_| show::kind_name(v).into())
    }
    // A value's type as the checker names it: a list of one item type by
    // its length (Vect 3 Int), any other as typeOf shows it.
    fn checker_type(&mut self, v: &V) -> Result<String> {
        let x = self.force(v)?;
        if matches!(&*x, Value::Nil | Value::Cons(..)) {
            if let Some(n) = self.finite_length(&x)? {
                let mut item: Option<String> = None;
                let mut same = true;
                for i in self.elements(&x)? {
                    let t = self.type_of(&i)?;
                    let t = show::render(self, &t, false)?;
                    match &item {
                        None => item = Some(t),
                        Some(u) if *u == t => {}
                        _ => same = false,
                    }
                }
                if let (true, Some(t)) = (same, item) {
                    let t = if t.contains(char::is_whitespace) { format!("({t})") } else { t };
                    return Ok(format!("Vect {n} {t}"));
                }
            }
        }
        let t = self.type_of(&x)?;
        show::render(self, &t, false)
    }
    // A list's length, where it is finite and short enough to count.
    fn finite_length(&mut self, v: &V) -> Result<Option<usize>> {
        let mut count = 0usize;
        let mut cur = self.force(v)?;
        if !matches!(&*cur, Value::Nil | Value::Cons(..)) {
            return Ok(None);
        }
        let mut seen = HashSet::new();
        while let Some((_, t)) = self.cell(&cur)? {
            count += 1;
            if count > 1 << 16 || !seen.insert(Rc::as_ptr(&cur) as *const u8 as usize) {
                return Ok(None);
            }
            cur = self.force(&t)?;
        }
        Ok(Some(count))
    }
    // Why a type cannot take a value, where a number in it is out of a
    // numeric type's range or a refinement: that failure, through a record
    // template's fields.
    fn type_reason(&mut self, t: &V, v: &V) -> Result<Option<Error>> {
        let mut t = self.force(t)?;
        if let Some((_, _, made)) = self.written_type(&t) {
            t = self.force(&made)?;
        }
        t = self.function_read(&t)?;
        if let Some(reason) = self.typed_refusal(&t, v)? {
            return Ok(Some(reason));
        }
        let x = self.force(v)?;
        Ok(match (&*t, &*x) {
            (Value::Type(_), Value::Io(_)) => {
                let given = self.checker_type(&x)?;
                Some(unfit(&given, &show::render(self, &t, false)?))
            }
            // (A plain value where a list or a function is wanted.)
            (Value::Type(u), Value::Num(..) | Value::Str(..) | Value::Bool(_) | Value::Char(_)) if u.family.is_none() && (&*u.name == "->" || &*u.name == "List" && u.arguments.len() == 1) => {
                let given = self.checker_type(&x)?;
                let wanted = if &*u.name == "List" {
                    let item = self.force(&u.arguments[0])?;
                    let open = matches!(&*item, Value::Type(i) if matches!(&*i.name, "_" | "$any"));
                    if open { "List a".to_string() } else { show::render(self, &t, false)? }
                } else {
                    show::render(self, &t, false)?
                };
                Some(unfit(&given, &wanted))
            }
            (Value::Type(u), Value::Str(..) | Value::Bool(_) | Value::Char(_)) if u.family.is_none() && u.arguments.is_empty() && numbers::numeric_type_name(&u.name) => match self.ascribe(&t, x.clone()) {
                Err(e) if e.kind == Kind::Runtime => Some(runtime(e.message.clone()).of(e.fault)),
                Err(e) => return Err(e),
                Ok(_) => None,
            },
            // (A list of a counted length, Vect 2 a given [3], says so.)
            (Value::Type(u), Value::Nil | Value::Cons(..)) if u.counts.is_some() => match self.ascribe(&t, x.clone()).and_then(|y| self.elements(&y)) {
                Err(e) if e.fault == Fault::Length => Some(misvalued(e.0.message)),
                Err(e) if e.kind == Kind::Runtime => None,
                Err(e) => return Err(e),
                Ok(_) => None,
            },
            (Value::Type(_), Value::Num(..)) => match self.ascribe(&t, x.clone()) {
                Err(e) if e.kind == Kind::Runtime => Some(runtime(e.message.clone()).of(e.fault)),
                Err(e) => return Err(e),
                Ok(_) => None,
            },
            // (A list for a record type gives its fields in order.)
            (Value::Record(slots), Value::Nil | Value::Cons(..)) => {
                let n = self.elements(&x)?.len();
                (n != slots.len()).then(|| mistyped(format!("record pattern needs {} positional values, got {n}", slots.len())))
            }
            (Value::Record(slots), Value::Record(fields)) => {
                let fields = fields.clone();
                for (k, st) in slots.clone() {
                    if let Some((_, f)) = fields.iter().rev().find(|(n, _)| *n == k) {
                        if let Some(r) = self.type_reason(&st, f)? {
                            return Ok(Some(r));
                        }
                    }
                }
                None
            }
            (Value::Type(_), _) if self.checking.is_some() => self.apart(&t, &x)?,
            _ => None,
        })
    }
    // Why no clause of a function takes these arguments, where a list's
    // length decides it: each clause takes a list of N items in a place
    // given one of M.
    fn length_mismatch(&mut self, cf: &Rc<ClauseFn>, args: &[V]) -> Result<Option<Error>> {
        for (i, a) in args.iter().enumerate() {
            let mut wanted = None;
            let mut all = true;
            for c in &cf.clauses {
                match c.params.get(i) {
                    Some(Pattern::List(ps)) if wanted.is_none() || wanted == Some(ps.len()) => wanted = Some(ps.len()),
                    _ => {
                        all = false;
                        break;
                    }
                }
            }
            let (true, Some(n)) = (all, wanted) else { continue };
            let x = self.force(a)?;
            if !matches!(&*x, Value::Nil | Value::Cons(..)) {
                continue;
            }
            let mut count = 0usize;
            let mut cur = x;
            while let Some((_, t)) = self.cell(&cur)? {
                count += 1;
                if count > 1 << 16 {
                    return Ok(None);
                }
                cur = t;
            }
            if count != n {
                return Ok(Some(misvalued(format!("length mismatch: expected {n}, got {count}"))));
            }
        }
        Ok(None)
    }
    // What a static run cannot know: the check ends, deciding nothing.
    // A choice of count alternatives the static run cannot decide: the one
    // this path takes, if the run is checking and has choices left. site is
    // which choice of the program's it is, the same on every path: where it is
    // written, and with what it is given there (code_site); or the value it is
    // of (typed::site_of). asked: the term decided, where there is one, which
    // other code may ask too.
    fn decide(&mut self, count: usize, (code, site): (usize, usize), asked: Option<&Rc<typed::Term>>) -> Option<usize> {
        let c = self.checking.as_mut()?;
        // (A look decides nothing: what it meets undecided is unknown.)
        let nth = c.path.iter().filter(|c| c.site == site).count();
        if c.looking || nth >= CHOICES {
            return None;
        }
        // (Past what the path was planned to take, the way tried least.)
        let least = || (0..count).min_by_key(|k| (c.times(site, *k), c.times(code, *k))).unwrap_or(0);
        let at = asked.map_or((site, nth), |t| (typed::site_of(t).0, 0));
        let planned = c.plan.get(c.path.len()).or_else(|| c.together.wanted.get(&at)).copied();
        let chosen = planned.map_or_else(least, |k| k.min(count - 1));
        *c.tried.entry((site, chosen)).or_insert(0) += 1;
        if code != site {
            *c.tried.entry((code, chosen)).or_insert(0) += 1;
        }
        c.path.push(Choice { code, site, at, chosen, count, facts: c.facts.len() });
        c.together.chose(at, chosen);
        Some(chosen)
    }
    // Which choice a pattern given a value is.
    fn given_site(&self, p: &Pattern, v: &V) -> (usize, usize) {
        let code = self.checking.as_ref().map(|c| c.pattern).filter(|c| *c != 0).unwrap_or(p as *const Pattern as usize);
        match &**v {
            Value::Thunk(_, Some(w)) => (code, code ^ code_site(&w.expr, w.env(), 2)),
            _ => (code, code),
        }
    }
    // What is computed depends on a choice made before (the path's nth).
    fn relies(&mut self, choice: Option<usize>) {
        if let (Some(c), Some(i)) = (&mut self.checking, choice) {
            if let Some(Choice { at, chosen, .. }) = c.path.get(i) {
                c.together.chose(*at, *chosen);
            }
        }
    }
    // A pattern's match, which on what the static run cannot know may fit
    // or not: each way is a path, the pattern's names unknown where it fits.
    // (code: which pattern of the program's it is, by its clause's body, as a
    // clause may be copied.)
    fn matches_or_choose(&mut self, code: usize, p: &Pattern, v: &V, env: &Env, binds: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        let before = binds.len();
        let outer = self.checking.as_mut().map(|c| std::mem::replace(&mut c.pattern, code));
        let r = self.matches_or_choose_now(p, v, env, binds);
        if let (Some(c), Some(outer)) = (&mut self.checking, outer) {
            c.pattern = outer;
        }
        // (A static run reads what a typed parameter is given through as its
        // type says, what the function does not read too: a String in a
        // List (List Int) is an error whether or not it is used.)
        if matches!(r, Ok(true)) && self.checking.is_some() {
            let value = match p {
                Pattern::Schema { value, .. } => Some(&**value),
                Pattern::Constr { typed: true, args, .. } => args.last(),
                _ => None,
            };
            if let Some(Pattern::Var(n)) = value {
                let given = binds[before..].iter().rev().find(|(m, _)| m == n).map(|(_, x)| x.clone());
                // (A number, a Char or a Bool has nothing more to read.)
                if given.as_ref().and_then(already).is_some_and(|x| matches!(&*x, Value::Num(..) | Value::Char(_) | Value::Bool(_))) {
                    return r;
                }
                let here = scope(Some(env), false);
                for (m, x) in binds.iter() {
                    here.set(m, x.clone());
                }
                if let (Some(given), Some((_, t))) = (given, self.parameter_type(p, &here)?) {
                    self.read_as(&t, &given)?;
                }
            }
        }
        r
    }
    fn matches_or_choose_now(&mut self, p: &Pattern, v: &V, env: &Env, binds: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        match self.matches(p, v, env, binds) {
            Err(e) if e.kind == Kind::Unknown && matches!(p, Pattern::List(ps) if ps.is_empty()) => match self.decide_empty(&e, self.given_site(p, v)) {
                Some(empty) => Ok(empty),
                None => Err(untyped(e)),
            },
            Err(e) if e.kind == Kind::Unknown && !spent(&e) && self.value_pattern(p, env) => match self.decide(2, self.given_site(p, v), None) {
                Some(0) => {
                    for n in pattern_names(p) {
                        binds.push((n, deferred(|_| Err(crate::error::Error::new(Kind::Unknown, "not known before the run", None)))));
                    }
                    Ok(true)
                }
                Some(_) => Ok(false),
                None => Err(untyped(e)),
            },
            // (A pattern that cannot decide leaves the call unknown, not of
            // the type of the value it read.)
            Err(e) if e.kind == Kind::Unknown => Err(untyped(e)),
            other => other,
        }
    }
    // Whether a pattern tells values apart by what they are, whatever their
    // type: literals, names and lists of them. (A constructor's pattern may
    // be an overload for one type, Glsl a / b, which an unknown, of no
    // known type, is not taken as.)
    fn value_pattern(&self, p: &Pattern, env: &Env) -> bool {
        match p {
            Pattern::Var(_) | Pattern::Wildcard | Pattern::Int(_) | Pattern::Float(_) | Pattern::Str(_) | Pattern::Char(_) | Pattern::Bool(_) | Pattern::Range { .. } => true,
            Pattern::List(v) => v.iter().all(|q| self.value_pattern(q, env)),
            Pattern::Cons { head, tail, op: None } => self.value_pattern(head, env) && self.value_pattern(tail, env),
            Pattern::As { left, right } => self.value_pattern(left, env) && self.value_pattern(right, env),
            _ => false,
        }
    }
    fn unknown(&mut self) -> crate::error::Error {
        if let Some(c) = &mut self.checking {
            c.unknown = true;
        }
        runtime("not known before the run").of(Fault::Unknown)
    }
    // What readStdin gives, the input not read yet, or readLine, its next
    // line with its newline ("" at the end), as a stream is read in other
    // languages. A file's or a pipe's is read whole once, where it is first
    // asked for, and a static run reads that copy where the run will, keeping
    // its own place; a terminal's is what is typed next, which a static run
    // does not read (None).
    fn input(&mut self, line: bool) -> Option<String> {
        use std::io::{BufRead, IsTerminal};
        if self.stdin.is_none() {
            // (A session's input is what its reader reads next, as a
            // terminal's is.)
            let terminal = std::io::stdin().is_terminal() || !self.file;
            if terminal && self.checking.is_some() {
                return None;
            }
            let mut text = String::new();
            let _ = if terminal && line {
                std::io::stdin().lock().read_line(&mut text)
            } else {
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
            };
            if terminal {
                return Some(text);
            }
            self.stdin = Some(text);
        }
        let all = self.stdin.clone().unwrap_or_default();
        let read = match &mut self.checking {
            Some(c) => &mut c.stdin_read,
            None => &mut self.stdin_read,
        };
        let rest = all.get(*read..).unwrap_or_default();
        let taken = match rest.find('\n') {
            Some(end) if line => &rest[..=end],
            _ => rest,
        };
        *read += taken.len();
        Some(taken.to_string())
    }
    // A cell's contents, as a static run has written them.
    pub fn cell_value(&self, cell: &std::cell::RefCell<V>) -> V {
        if let Some(c) = &self.checking {
            if let Some((_, v)) = c.cells.get(&(cell as *const _ as usize)) {
                return v.clone();
            }
            if c.probing {
                return deferred(|_| Err(crate::error::Error::new(Kind::Unknown, "not known before the run", None)));
            }
        }
        cell.borrow().clone()
    }

    // Statements run in a scope (env, its newest version after them): the
    // value is the last statement's (a definition's, the value it binds).
    fn run_in(&mut self, statements: &[TopLevel], fixities: &Fixities, env: &mut Env) -> Result<V> {
        for (k, f) in fixities {
            self.fixities.insert(k.clone(), *f);
        }
        let mut last = unit();
        let count = statements.len();
        // (The program's scope is what its statements have bound so far: a
        // value applied reads the get it defines.)
        let top = Rc::ptr_eq(env, &self.program);
        // (Whether a statement before has run something: then the file is a
        // do-block, its last statement an action too; else it is a value.)
        let mut ran = false;
        for (n, s) in statements.iter().enumerate() {
            let r = if top && self.checking.is_some() { self.run_each_path(s, n, count, &mut ran, env, &mut last) } else { self.run_statement_at(s, n, count, top, &mut ran, env, &mut last) };
            // (A static run goes on past what it cannot know: the statement's
            // names are unknown, and the statements after it are checked.)
            if let Err(e) = r {
                // (Whatever the path's flag says: a look met it and put the
                // flag back.)
                // (Nor does the run's own failure say what its names are.)
                let unknown = e.fault == Fault::Unknown || e.kind == Kind::Unknown || e.run;
                if !(top && self.checking.is_some() && unknown) {
                    return Err(e);
                }
                if let Some(c) = &mut self.checking {
                    c.unknown = false;
                }
                let names: Vec<Rc<str>> = match s {
                    TopLevel::PatDef { pattern, .. } => pattern_names(pattern),
                    TopLevel::Def { name, .. } => vec![name.clone()],
                    _ => vec![],
                };
                for n in names {
                    env.set(&n, deferred(|_| Err(crate::error::Error::new(Kind::Unknown, "not known before the run", None))));
                }
            }
        }
        if top {
            self.program = env.clone();
        }
        Ok(last)
    }
    // A statement of a static run, once for each way the choices it meets
    // may go: the first path's failure the checker decides is its error.
    #[allow(clippy::too_many_arguments)]
    fn run_each_path(&mut self, s: &TopLevel, n: usize, count: usize, ran: &mut bool, env: &mut Env, last: &mut V) -> Result<()> {
        let outermost = self.checking.as_ref().is_some_and(|c| c.statements == 0);
        if let (true, Some(steps)) = (outermost, check_steps()) {
            self.budget = Some(steps);
        }
        if let Some(c) = &mut self.checking {
            c.statements += 1;
        }
        let r = self.explore(&mut |e: &mut Engine| e.run_statement_at(s, n, count, true, ran, env, last));
        if let Some(c) = &mut self.checking {
            c.statements -= 1;
        }
        r
    }
    // A value computed for the code that reads it: what it is, and what it was
    // made from. (Its code is that and what its names were given, as a
    // choice's is: each call of a function gives a value of its own.)
    fn left(&mut self, outer: together::Frame, e: &E, env: &Env, v: Option<&V>, made: std::result::Result<&V, &Error>) {
        let depends = self.checking.as_ref().is_some_and(|c| c.together.depends());
        let kind = if !depends { None } else { match made {
            Ok(x) => Some(self.kind_met(x, 3)),
            Err(e) if e.kind == Kind::Unknown => e.typed.clone().map(|t| self.kind_met(&t, 3)),
            Err(_) => None,
        }};
        if let Some(c) = &mut self.checking {
            let code = if depends { code_site(e, Some(env.clone()), 2) } else { 0 };
            c.together.leave(outer, code, matches!(&**e, Expr::Var(_)), v, kind);
        }
    }
    // What tells one value from another where its type is what matters: its
    // type's name, a Bool or a constructor itself, a function's code, and as
    // much of its parts as is computed.
    fn kind_met(&mut self, v: &V, depth: usize) -> String {
        let Some(x) = already(v).filter(|_| depth > 0) else { return "_".into() };
        let mut parts = |vs: Vec<&V>| vs.iter().take(4).map(|p| self.kind_met(p, depth - 1)).collect::<Vec<_>>().join(" ");
        match &*x {
            Value::Bool(b) => b.to_string(),
            Value::Nil => "[]".into(),
            Value::Cons(h, _) => format!("[{}]", parts(vec![h])),
            Value::Variant { tag, fields, .. } => format!("({tag} {})", parts(fields.iter().collect())),
            Value::Record(fields) => fields.iter().map(|(k, f)| format!("{k} {},", parts(vec![f]))).collect(),
            Value::Closure { body, .. } => format!("{:p}", Rc::as_ptr(body)),
            Value::Clauses(cf, applied) => format!("{:p} {}", Rc::as_ptr(cf), parts(applied.iter().collect())),
            Value::Type(_) => show::render(self, &x, false).unwrap_or_default(),
            Value::Num(..) | Value::Str(..) | Value::Char(_) => self.type_name(&x),
            _ => "_".into(),
        }
    }
    // Code a static run runs once for each way the choices it meets may go.
    // A choice is used as every type it may be: a type's failure on any path
    // is the code's; a value's (a length, a range, a call that fails) only
    // when every path reaches one, as the choice may never go that way.
    // The next path takes the way tried least of those left, so each way of
    // each choice is taken in about as many paths as one choice has ways. Then,
    // as far as MORE and MORE_STEPS, each way of each use of one (a helper's
    // condition, at each call of it), and in turn with those the ways that
    // make values read together of types not yet met together (see together).
    // Any others left are taken as far as PATHS.
    fn explore(&mut self, run: &mut dyn FnMut(&mut Engine) -> Result<()>) -> Result<()> {
        let mut plan: Vec<usize> = vec![];
        // (The ways left: a path, and its choice to take another way at.)
        let mut left: Vec<(Rc<Vec<Choice>>, usize, usize)> = vec![];
        let (tried, together) = self.checking.as_mut().map(|c| (std::mem::take(&mut c.tried), std::mem::take(&mut c.together))).unwrap_or_default();
        let (mut more, mut from) = (0, None);
        // (Each path's result, whether it met an unknown, and whether the
        // checker decides its failure.)
        let mut paths: Vec<(Result<()>, bool, bool)> = vec![];
        let mut complete = false;
        let known = self.checking.as_ref().map(|c| c.facts.clone()).unwrap_or_default();
        let made = self.checking.as_ref().map(|c| (c.constructed.clone(), c.members.clone())).unwrap_or_default();
        let read = self.checking.as_ref().map_or(0, |c| c.stdin_read);
        loop {
            if let Some(c) = &mut self.checking {
                c.plan = plan.clone();
                c.path.clear();
                c.unknown = false;
                c.facts = known.clone();
                (c.constructed, c.members) = made.clone();
                c.entered = Default::default();
                c.whole.clear();
                c.unforced.clear();
                c.stdin_read = read;
                c.spent = false;
                c.statement_budget = self.budget.unwrap_or(u64::MAX);
            }
            typed::start_path();
            let r = run(self);
            let path = self.checking.as_mut().map(|c| std::mem::take(&mut c.path)).unwrap_or_default();
            uncomputed(self.checking.as_mut().map(|c| std::mem::take(&mut c.chosen)).unwrap_or_default());
            let unknown = self.checking.as_ref().is_some_and(|c| c.unknown);
            let decided = matches!(&r, Err(e) if e.kind == Kind::Runtime && !unknown && self.type_error(e.clone()).is_some());
            let typed = decided && matches!(&r, Err(e) if e.of_types());
            paths.push((r, unknown, decided));
            if typed {
                complete = false;
                break;
            }
            let path = Rc::new(path);
            let wanted = self.checking.as_mut().is_some_and(|c| c.together.learn(&path));
            let times = |c: &Choice, k: usize| self.checking.as_ref().map_or((0, 0), |s| (s.times(c.code, k), s.times(c.site, k)));
            for (j, c) in path.iter().enumerate().skip(plan.len()) {
                left.extend((0..c.count).filter(|k| *k != c.chosen && (!wanted || times(c, *k).1 == 0)).map(|k| (path.clone(), j, k)));
            }
            let next = left.iter().enumerate().rev().map(|(i, (path, j, k))| (i, times(&path[*j], *k))).min_by_key(|(_, (code, site))| (*code > 0, *site));
            let Some((n, (code, site))) = next else {
                complete = true;
                break;
            };
            if self.budget == Some(0) {
                break;
            }
            if code > 0 {
                let from = *from.get_or_insert(self.budget);
                let within = more < MORE && from.zip(self.budget).is_none_or(|(a, b): (u64, u64)| a.saturating_sub(b) < MORE_STEPS);
                more += 1;
                if within && (site > 0 || more % 2 == 0) && self.checking.as_mut().is_some_and(|c| c.together.want()) {
                    plan.clear();
                    continue;
                }
                if !(within && site == 0) && paths.len() >= PATHS {
                    break;
                }
            }
            let (path, j, k) = left.swap_remove(n);
            plan = path[..j].iter().map(|c| c.chosen).chain([k]).collect();
        }
        let failing = paths.iter().any(|(r, _, d)| *d && matches!(r, Err(e) if e.of_types()));
        let everywhere = complete && paths.iter().all(|(_, _, d)| *d);
        let at = if failing {
            paths.iter().position(|(r, _, d)| *d && matches!(r, Err(e) if e.of_types())).unwrap()
        } else if everywhere {
            0
        } else {
            paths.iter().position(|(_, _, d)| !*d).unwrap_or(0)
        };
        let (r, unknown, _) = paths.swap_remove(at);
        if let Some(c) = &mut self.checking {
            c.plan.clear();
            (c.tried, c.together) = (tried, together);
            c.unknown = unknown;
            c.facts = known;
            (c.constructed, c.members) = made;
        }
        r
    }
    // One statement of run_in.
    #[allow(clippy::too_many_arguments)]
    fn run_statement_at(&mut self, s: &TopLevel, n: usize, count: usize, top: bool, ran: &mut bool, env: &mut Env, last: &mut V) -> Result<()> {
            if top {
                self.program = env.clone();
            }
            self.failed.clear();
            match s {
                TopLevel::Type(def) => {
                    if let Some(v) = self.declare(def, env)? {
                        *last = v;
                    }
                }
                TopLevel::Def { name, clauses } => {
                    *last = self.eval_def(name, clauses, env)?;
                    // (A static run reads a typed value where it is defined:
                    // x : Int8 = 300 fails there.)
                    if self.checking.is_some() && clauses.len() == 1 && clauses[0].params.is_empty() && matches!(&*clauses[0].body, Expr::App { ascribed: true, .. }) {
                        let v = last.clone();
                        self.read_through(&v, false, &mut vec![])?;
                    }
                }
                TopLevel::PatDef { pattern, value, eager, update } => {
                    *ran |= *eager;
                    *last = self.pattern_binding(pattern, value, *eager, env, update.as_ref())?
                }
                TopLevel::Expr(e) => {
                    if let Some(opened) = is_use(e) {
                        *ran = true;
                        self.open(opened, env)?;
                        return Ok(());
                    }
                    let here = env.clone();
                    let v = match self.eval(e, &here).and_then(|v| self.force(&v)) {
                        // (An input's value may be a term no rule finishes.)
                        Err(error) if error.unbound() && n + 1 == count && top && !self.file && self.checking.is_none() => {
                            (self.ran_action, *ran) = (false, true);
                            *last = item(e, &here);
                            return Ok(());
                        }
                        made => made?,
                    };
                    if n + 1 < count || self.file && top && *ran {
                        self.dropped(&v).map_err(|mut error| {
                            if let (None, Some((start, end, src))) = (error.pos, crate::ast::location(e)) {
                                error.pos = Some(start);
                                error.len = Some(end - start);
                                error.src = Some(src);
                            }
                            error
                        })?;
                    }
                    self.ran_action = matches!(&*self.force(&v)?, Value::Io(_) | Value::Pending(_));
                    *ran = true;
                    *last = self.run_stmt(v)?;
                }
            }
        Ok(())
    }
    // A file's statement that binds nothing, but the last, is an action (the
    // top level is a block run as it goes): [] is the unit, and a value of a
    // monad the program defines >>= for is one too.
    fn dropped(&mut self, v: &V) -> Result<()> {
        let x = self.force(v)?;
        if matches!(&*x, Value::Io(_) | Value::Pending(_) | Value::Nil) {
            return Ok(());
        }
        if let Value::Variant { family: Some(f), .. } = &*x {
            for g in self.instances_of(">>=") {
                if self.instance_head(&g)?.as_deref() == Some(&*f.name) {
                    return Ok(());
                }
            }
        }
        let t = self.type_of(&x)?;
        let shown = show::render(self, &t, false)?;
        Err(mistyped(format!("a statement in a do-block must be an action, not {shown}: its value would be dropped")).hint("bind it (`x = ...`), or remove it"))
    }

    // ---- modules

    // The module a path names from a folder: a file (name.apn), else a
    // folder's entries; the standard library's are std/name.
    // A module by its name: name.apn, else a name/ folder, here, then in
    // the parent folders up to the program's.
    pub fn resolve(&self, spec: &str) -> Option<(String, Option<std::path::PathBuf>, Vec<(String, String)>)> {
        if spec != "std" && !spec.starts_with("std/") {
            let top = self.files.canonical(&self.program_dir);
            let mut dir = self.files.canonical(&self.source_dir)?;
            loop {
                if let Some(found) = self.resolve_in(spec, &dir) {
                    return Some(found);
                }
                if top.as_ref().is_none_or(|t| !dir.starts_with(t) || dir == *t) {
                    return None;
                }
                dir = dir.parent()?.to_path_buf();
            }
        }
        self.resolve_in(spec, &self.source_dir)
    }
    fn resolve_in(&self, spec: &str, dir: &std::path::Path) -> Option<(String, Option<std::path::PathBuf>, Vec<(String, String)>)> {
        let (base, name, std) = if spec == "std" {
            (self.files.std_dir(), String::new(), true)
        } else if let Some(rest) = spec.strip_prefix("std/") {
            (self.files.std_dir(), rest.to_string(), true)
        } else {
            (dir.to_path_buf(), spec.to_string(), self.files.canonical(dir).is_some_and(|d| self.files.canonical(&self.files.library()).is_some_and(|l| d.starts_with(l))))
        };
        let file = base.join(format!("{}.apn", name));
        if !name.is_empty() && self.files.is_file(&file) {
            let key = self.files.canonical(&file)?.display().to_string();
            return Some((key, Some(file), vec![]));
        }
        let folder = if name.is_empty() { base.clone() } else { base.join(&name) };
        let mut listed: Vec<String> = self.files.read_dir(&folder)?.into_iter().filter_map(|(n, dir)| if dir { Some(n) } else { n.strip_suffix(".apn").map(str::to_string) }).collect();
        listed.sort();
        listed.dedup();
        if listed.is_empty() {
            return None;
        }
        let key = self.files.canonical(&folder)?.display().to_string() + "/";
        let prefix = if std { if spec == "std" { "std/".to_string() } else { format!("{}/", spec) } } else { format!("{}/", spec) };
        Some((key, None, listed.into_iter().map(|n| (n.clone(), format!("{}{}", prefix, n))).collect()))
    }

    fn import_module(&mut self, spec: &str) -> Result<V> {
        let Some((key, file, entries)) = self.resolve(spec) else {
            return Err(mistyped(format!("unknown module '{}'", spec)).hint(match spec.strip_prefix("std/") {
                Some(rest) => format!("the standard library has no module '{}'", rest),
                None => format!("no {}.apn or {}/ here or in a parent folder of the program", spec, spec),
            }));
        };
        if let Some(v) = self.modules.get(&key) {
            return Ok(v.clone());
        }
        if self.importing.contains(&key) {
            return err(format!("cyclic import '{}'", spec));
        }
        self.importing.insert(key.clone());
        let value = match file {
            Some(path) => self.run_module_file(&path),
            // (A folder's modules are all imported with it, their instances
            // joining their methods; the folder is its record already while
            // they run, as they may import it.)
            None => {
                let fields: Vec<(Rc<str>, V)> = entries.iter().map(|(name, spec)| {
                    let spec = spec.clone();
                    let v = deferred(move |e| e.import_module(&spec));
                    (Rc::<str>::from(name.as_str()), v)
                }).collect();
                let record = Rc::new(Value::Record(fields.clone()));
                self.modules.insert(key.clone(), record.clone());
                // (Imported by one of its own entries, std/sequence importing
                // std, it imports each when first read: another may need the
                // one being imported.)
                let running = self.importing.iter().any(|k| *k != key && k.starts_with(&key));
                let imported = if running { Ok(()) } else { fields.iter().try_for_each(|(_, v)| self.force(v).map(|_| ())) };
                if imported.is_err() {
                    self.modules.remove(&key);
                }
                imported.map(|()| record)
            }
        };
        self.importing.remove(&key);
        let value = value?;
        self.modules.insert(key, value.clone());
        Ok(value)
    }

    // A module file runs against the prelude only: its value is its last
    // statement's.
    fn run_module_file(&mut self, path: &std::path::Path) -> Result<V> {
        let source = self.files.read(path).map_err(|_| runtime(format!("load: cannot read '{}'", path.display())))?;
        let library = self.files.canonical(&self.files.library()).zip(self.files.canonical(path)).is_some_and(|(l, p)| p.starts_with(l));
        let program = parser::parse_source(crate::ast::Source { text: source.as_str().into(), file: Some(path.into()), library }, &HashMap::new())?;
        let mut env = scope(Some(&self.standard), false);
        let saved = std::mem::replace(&mut self.source_dir, path.parent().map(|p| p.to_path_buf()).unwrap_or_default());
        let r = self.run_in(&program.statements, &program.fixities, &mut env);
        self.source_dir = saved;
        r
    }

    // A bound C function as APN calls it: a function of its parameters, or,
    // taking none, a value computed at each read (see reference).
    pub fn foreign(&mut self, symbol: Rc<str>, address: usize, parameters: Vec<String>, result: String, owner: Rc<std::cell::Cell<bool>>, action: bool) -> V {
        let kind = NativeKind::Foreign(Rc::new(Foreign { symbol: symbol.clone(), address, parameters: parameters.clone().into(), result: result.as_str().into(), owner: owner.clone(), action }));
        Rc::new(Value::Native(Native { kind, arity: parameters.len() }, vec![]))
    }
    // The prelude's scope, where the standard names are bound.
    pub fn standard_scope(&self) -> Env {
        self.standard.clone()
    }
    pub fn run_statement_value(&mut self, v: V) -> Result<V> {
        self.run_stmt(v)
    }
    // A statement's value: an action runs (its result the value).
    // (An undecided value runs as IO: return 5 is an action there.)
    fn run_stmt(&mut self, v: V) -> Result<V> {
        let v = self.force(&v)?;
        if let Value::Io(_) | Value::Pending(_) = &*v {
            if let Some(c) = &mut self.checking {
                c.ran.insert(Rc::as_ptr(&v) as *const u8 as usize);
            }
            return self.run_io(v);
        }
        Ok(v)
    }

    pub fn run_io(&mut self, v: V) -> Result<V> {
        let mut current = self.force(&v)?;
        // (The types of what it yields, the outermost first: an action whose
        // last step is one of the same type, as a recursive one's is, adds none.)
        let mut yields: Vec<V> = vec![];
        loop {
            if let Value::Pending(_) = &*current {
                current = self.realize(&current, "IO")?;
            }
            let Value::Io(f) = &*current else { return Ok(current) };
            self.failed.clear();
            // (The check learns little from an action run again and again: an
            // endless loop's take its budget soon, and the program starts.)
            if let (Some(_), Some(b)) = (&self.checking, &mut self.budget) {
                *b = b.saturating_sub(ACTION_STEPS);
            }
            let f = f.clone();
            match f(self)? {
                IoStep::Done(v) => return yields.iter().rev().try_fold(v, |v, t| self.ascribe(t, v)),
                IoStep::Then(next) => current = self.force(&next)?,
                IoStep::As(next, t) => {
                    let same = match yields.last() {
                        Some(last) => self.equal(last, &t)?,
                        None => false,
                    };
                    if !same {
                        yields.push(t);
                    }
                    current = next;
                }
            }
        }
    }

    // ---- binding

    // Bind names as Haskell binds values: a name not visible here is defined
    // for its whole scope; one visible here is rebound, a new version.
    fn bind_names(&mut self, env: &mut Env, bindings: Vec<(Rc<str>, V)>) {
        let mut rebound = vec![];
        for (name, v) in bindings {
            if env.get(&name).is_none() {
                env.root().set(&name, v);
            } else {
                rebound.push((name, v));
            }
        }
        if rebound.is_empty() {
            return;
        }
        let next = scope(Some(env), true);
        for (name, v) in rebound {
            next.set(&name, v);
        }
        *env = next;
    }

    // A declaration, whose names the whole scope sees; one the scope has bound
    // anew since is bound anew again, for the code after it.
    fn declare(&mut self, def: &DataDef, env: &mut Env) -> Result<Option<V>> {
        let names: Vec<Rc<str>> = std::iter::once(&def.name).chain(def.variants.iter().map(|v| &v.tag)).cloned().collect();
        let rooted = |env: &Env, name: &Rc<str>| env.root().vars.borrow().get(name).cloned();
        let before: Vec<Option<V>> = names.iter().map(|n| rooted(env, n)).collect();
        let at = env.clone();
        let last = self.declare_in(def, &at)?;
        let mut hidden = vec![];
        for (name, old) in names.into_iter().zip(before) {
            if let Some(v) = rooted(env, &name) {
                let set = old.is_none_or(|o| !Rc::ptr_eq(&o, &v));
                if set && Engine::scope_binding(env, &name).is_some_and(|b| !Rc::ptr_eq(&b, &v)) {
                    hidden.push((name, v));
                }
            }
        }
        self.bind_names(env, hidden);
        Ok(last)
    }

    // The binding a name has in this scope (any of its versions).
    fn scope_binding(env: &Env, name: &str) -> Option<V> {
        let mut s = env.clone();
        loop {
            if let Some(v) = s.vars.borrow().get(name) {
                return Some(v.clone());
            }
            if !s.version {
                return None;
            }
            s = s.parent.clone().unwrap();
        }
    }

    fn eval_def(&mut self, name: &Rc<str>, clauses: &[Clause], env: &mut Env) -> Result<V> {
        // (An item set in a collection, xs (pos 0) = 99, reads its index as
        // an expression; a function's parameters are patterns.)
        // (Only a value already known is read: a definition evaluates nothing.)
        let collection = match env.get(name) {
            Some(b) if ready(&b, 0) => matches!(&*self.force(&b)?, Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..) | Value::Record(_) | Value::Map(_)),
            Some(b) => !matches!(&*b, Value::Clauses(..) | Value::Closure { .. } | Value::Native(..)),
            None => false,
        };
        if !collection {
            for c in clauses {
                for p in &c.params {
                    self.type_parameters_given(p, env)?;
                }
            }
        }
        let arity = clauses[0].params.len();
        if clauses.iter().any(|c| c.params.len() != arity) {
            return err(format!("every clause of {} takes {} parameters", name, arity));
        }
        // (An existing constructor given fields takes a value apart, each
        // clause a binding of its own: Some x = Some 1. A bare name, as any
        // name, is defined: Some = f.)
        if upper(name) && arity > 0 {
            let takes_apart = match env.get(name).map(|b| self.force(&b)).transpose()?.as_deref() {
                Some(Value::Native(Native { kind: NativeKind::Constructor { .. }, .. }, a)) => a.is_empty(),
                Some(Value::Native(Native { kind: NativeKind::Named(n), .. }, a)) => a.is_empty() && TAKEN_APART.contains(&&**n),
                _ => false,
            };
            if takes_apart {
                let mut last = unit();
                for c in clauses {
                    let pattern = Pattern::Constr { tag: name.clone(), args: c.params.clone(), typed: false, head: false };
                    last = self.pattern_binding(&pattern, &c.body, false, env, None)?;
                }
                return Ok(last);
            }
        }
        if let Some(joined) = self.travelling(name, clauses, env)? {
            return Ok(joined);
        }
        // (One whose length its index makes, F 0 a = [] and F (S k) a =
        // a :: F k a, is a family of lists, known by that length; those
        // counting n are one type, Vect.)
        if upper(name) {
            if let Some(step) = self.counting_of(name, clauses, env)? {
                let t = list_family(name, step);
                self.bind_names(env, vec![(name.clone(), t.clone())]);
                return Ok(t);
            }
        }
        let previous = env.get(name);
        // (A collection's name given a parameter assigns an item: arr i = 9
        // reads i as the index, an expression.)
        if let Some(p) = &previous {
            let function = matches!(&**p, Value::Clauses(..) | Value::Native(..) | Value::Closure { .. });
            let pending_placeholder = matches!(&**p, Value::Thunk(c, _) if matches!(&*c.borrow(), Thunk::Pending(e, _) if matches!(&**e, Expr::Placeholder)));
            if arity >= 1 && !function && !pending_placeholder {
                let mut collection = self.force(p)?;
                if matches!(&*collection, Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..) | Value::Record(_) | Value::Map(_)) {
                    for c in clauses {
                        if c.params.len() != 1 {
                            return err("collection assignment needs one index or field name");
                        }
                        let here = env.clone();
                        let key = self.eval(&assignment_key(&c.params[0])?, &here)?;
                        let value = thunk(&c.body, &here);
                        collection = self.assign(&collection, &key, value)?;
                        self.bind_names(env, vec![(name.clone(), collection.clone())]);
                    }
                    return Ok(collection);
                }
            }
        }
        if arity >= 1 {
            let own = previous.as_ref().filter(|p| Engine::scope_binding(env, name).is_some_and(|b| Rc::ptr_eq(&b, p)));
            let own_fn = own.and_then(|p| match &**p {
                Value::Clauses(f, applied) if applied.is_empty() && f.arity == arity => Some(f.clone()),
                _ => None,
            });
            let mut all: Vec<Clause> = vec![];
            // (A previous meaning of this arity, through aliases ((+) =
            // intrinsics.add), takes what the clauses do not: 1 + 1 = 3.)
            let previous_arity = match own {
                Some(p) if own_fn.is_none() => self.function_root(p).and_then(|r| self.known_arity(&r)),
                _ => None,
            };
            let fallback = match (&own_fn, own) {
                (Some(f), _) => {
                    all.extend(f.clauses.iter().cloned());
                    f.fallback.clone()
                }
                (None, Some(p)) if previous_arity == Some(arity) => Some(p.clone()),
                _ => None,
            };
            // (A clause equivalent to one there, names aside, replaces it,
            // unless its result has another type: then they overload.)
            let probe = ClauseFn { name: name.clone(), clauses: vec![], arity, env: env.clone(), fallback: None, shape: Default::default() };
            for c in clauses {
                let key = clause_key(name, c);
                let same: Vec<usize> = all.iter().enumerate().filter(|(_, d)| clause_key(name, d) == key).map(|(i, _)| i).collect();
                if same.is_empty() {
                    all.push(c.clone());
                    continue;
                }
                let head = self.clause_head(&probe, c);
                let mut at = None;
                for i in same {
                    let other = self.clause_head(&probe, &all[i]);
                    if head.is_none() || other.is_none() || other == head {
                        at = Some(i);
                        break;
                    }
                }
                match at {
                    Some(i) => all[i] = c.clone(),
                    None => all.push(c.clone()),
                }
            }
            let child = scope(Some(env), false);
            let f = Rc::new(Value::Clauses(Rc::new(ClauseFn { name: name.clone(), clauses: all, arity, env: child.clone(), fallback: fallback.clone(), shape: Default::default() }), vec![]));
            // (What the clauses extend: the definition they join, or the
            // meaning they fall back to.)
            if let Some(base) = own_fn.as_ref().and(own).cloned().or(fallback) {
                self.extensions.insert(Rc::as_ptr(&f) as usize, (Rc::downgrade(&f), base));
            }
            child.set(name, f.clone());
            self.bind_names(env, vec![(name.clone(), f.clone())]);
            self.check_claims(name, &f)?;
            return Ok(f);
        }
        if upper(name) && clauses.len() > 1 {
            return err(format!("{} is defined twice", name));
        }
        let body = &clauses[0].body;
        let held = if upper(name) && !literal(body) {
            // (A capitalized definition names the type it gives: see named.)
            let (name, body, at) = (name.clone(), body.clone(), env.clone());
            deferred(move |e| {
                let v = e.eval(&body, &at)?;
                let v = e.force(&v)?;
                e.named(&name, v, &at)
            })
        } else if literal(body) {
            let child = scope(Some(env), false);
            let v = self.eval(body, &child)?;
            if matches!(&**body, Expr::Lambda { .. } | Expr::PatternLambda { .. }) {
                child.set(name, v.clone());
                self.check_claims(name, &v)?;
            }
            v
        } else {
            thunk(body, env)
        };
        if env.get(name).is_none() {
            env.root().set(name, held.clone());
        } else {
            self.bind_names(env, vec![(name.clone(), held.clone())]);
            // (A rebinding's right side reads the version before it.)
            if let Value::Thunk(cell, _) = &*held {
                let pending = match &*cell.borrow() {
                    Thunk::Pending(e, _) => Some(e.clone()),
                    _ => None,
                };
                if let Some(e) = pending {
                    *cell.borrow_mut() = Thunk::Pending(e, env.parent.clone().unwrap());
                }
            }
        }
        Ok(held)
    }

    // How many items each step of a type function of lists adds, read off
    // its two clauses by induction: a base of no
    // items at zero, and a step of so many items before the function at k.
    fn counting_of(&mut self, name: &Rc<str>, clauses: &[Clause], env: &Env) -> Result<Option<usize>> {
        if clauses.len() != 2 || clauses.iter().any(|c| c.params.len() != 2) {
            return Ok(None);
        }
        // (The names a pattern writes, read: Z is 0, S the successor.)
        let bound = |e: &mut Engine, p: &Pattern| -> Result<Option<V>> {
            match p {
                Pattern::Constr { tag, .. } => match env.get(tag) {
                    Some(v) => Ok(Some(e.force(&v)?)),
                    None => Ok(None),
                },
                _ => Ok(None),
            }
        };
        let mut zero = vec![];
        for c in clauses {
            let z = match &c.params[0] {
                Pattern::Int(k) => k.is_zero(),
                p @ Pattern::Constr { args, .. } if args.is_empty() => matches!(bound(self, p)?.as_deref(), Some(Value::Num(Numeric::Int(k), _)) if k.is_zero()),
                _ => false,
            };
            zero.push(z);
        }
        let Some(at) = zero.iter().position(|z| *z) else { return Ok(None) };
        let (base, step) = (&clauses[at], &clauses[1 - at]);
        let (Pattern::Var(_), Pattern::Var(element)) = (&base.params[1], &step.params[1]) else { return Ok(None) };
        let successor = matches!(bound(self, &step.params[0])?.as_deref(), Some(Value::Native(Native { kind: NativeKind::Named(n), .. }, a)) if &**n == "intrinsics.successor" && a.is_empty());
        let k = match &step.params[0] {
            Pattern::Constr { args, .. } if args.len() == 1 && successor => match &args[0] {
                Pattern::Var(k) => k.clone(),
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        // (The base: no items; the step: elements :: F k a.)
        if !matches!(&*bare_block(&base.body), Expr::List { v, .. } if v.is_empty()) {
            return Ok(None);
        }
        let is = |e: &E, v: &str| matches!(&*bare_block(e), Expr::Var(n) if &**n == v);
        let mut scale = 0;
        let mut rest = bare_block(&step.body);
        while let Expr::Binop { op, l, r, .. } = &*rest.clone() {
            if &**op != "::" || !is(l, element) {
                break;
            }
            scale += 1;
            rest = bare_block(r);
        }
        let mut args = vec![];
        while let Expr::App { f, a, .. } = &*rest.clone() {
            args.insert(0, a.clone());
            rest = bare_block(f);
        }
        if scale == 0 || !is(&rest, name) || args.len() != 2 || !is(&args[0], &k) || !is(&args[1], element) {
            return Ok(None);
        }
        Ok(Some(scale))
    }
    // A capitalized definition names the type it gives (a lowercase one binds
    // it as it is): a scalar type names a subtype (Money = Float: a Float
    // wherever one is accepted, keeping its name), as does a refinement of
    // one (Positive = (n : Int) | n > 0), its values the refinement's.
    fn named(&mut self, name: &Rc<str>, v: V, env: &Env) -> Result<V> {
        let Value::Type(t) = &*v else { return self.remembered(name, vec![], v) };
        let scalar = t.family.is_none() && t.arguments.is_empty() && t.choices.is_empty() && t.refine.is_none() && t.counts.is_none() && t.description.is_none()
            && (numbers::numeric_type_name(&t.name) && !numbers::NUMERIC_CLASSES.contains(&&*t.name) || matches!(&*t.name, "String" | "Char" | "Bool"));
        let base = if scalar {
            v.clone()
        } else if t.refine.is_some() {
            Rc::new(Value::Type(Rc::new(TypeV { name: name.clone(), arguments: t.arguments.clone(), family: t.family.clone(), choices: t.choices.clone(), refine: t.refine.clone(), counts: t.counts, description: None, read: false })))
        } else {
            return self.remembered(name, vec![], v);
        };
        let def = DataDef { name: name.clone(), parameters: vec![], variants: vec![], extends: false };
        let family = Rc::new(Family { name: name.clone(), def, env: env.clone(), base: Some(base), earlier: None });
        Ok(Rc::new(Value::Type(Rc::new(TypeV { name: name.clone(), arguments: vec![], family: Some(family), choices: vec![], refine: None, counts: None, description: None, read: false }))))
    }
    // A type a capitalized name gives, remembering how it was written: a
    // type (not a scalar, named as Count = Int is) or a list or record of
    // types; the values made as it remember it.
    fn remembered(&mut self, name: &Rc<str>, args: Vec<V>, made: V) -> Result<V> {
        let remembers = match &*made {
            Value::Type(t) => !typed::is_variable(t) && !t.read && !(t.family.is_none() && t.arguments.is_empty() && t.choices.is_empty() && (numbers::numeric_type_name(&t.name) || matches!(&*t.name, "String" | "Char" | "Bool"))),
            Value::Record(_) | Value::Cons(..) => self.is_type_value(&made)?,
            _ => false,
        };
        if !remembers {
            return Ok(made);
        }
        let named = shallow_copy(&made);
        if self.as_written.len() >= 64 && self.as_written.len().is_power_of_two() {
            self.as_written.retain(|_, (r, ..)| r.strong_count() > 0);
        }
        self.as_written.insert(Rc::as_ptr(&named) as *const u8 as usize, (Rc::downgrade(&named), name.clone(), args, made));
        Ok(named)
    }
    // How a type was written, if a capitalized definition gave it.
    pub fn written_type(&self, v: &V) -> Option<(Rc<str>, Vec<V>, V)> {
        let (held, name, args, made) = self.as_written.get(&(Rc::as_ptr(v) as *const u8 as usize))?;
        held.upgrade().filter(|h| Rc::ptr_eq(h, v))?;
        Some((name.clone(), args.clone(), made.clone()))
    }
    // The name two operands share, where either is a named value: an error
    // for two different names.
    fn named_operands(&mut self, l: &V, r: &V) -> Result<Option<Rc<Family>>> {
        let name = |v: &V| match &**v {
            Value::Variant { family: Some(f), .. } if f.base.is_some() => Some(f.clone()),
            _ => None,
        };
        match (name(l), name(r)) {
            (Some(a), Some(b)) if !Rc::ptr_eq(&a, &b) => {
                let base = show::render(self, b.base.as_ref().unwrap(), false)?;
                Err(mistyped(format!("cannot combine {} and {}", a.name, b.name)).hint(format!("convert one explicitly, as in `((x : {base}) : {})`", a.name)))
            }
            (Some(a), _) | (_, Some(a)) => Ok(Some(a)),
            _ => Ok(None),
        }
    }
    // Whether a type is the one the prelude binds to name (JSON), however
    // it is reached.
    fn is_prelude_type(&mut self, t: &V, name: &str) -> Result<bool> {
        let Value::Type(ty) = &**t else { return Ok(false) };
        let Some(f) = &ty.family else { return Ok(false) };
        let Some(b) = self.prelude.get(name) else { return Ok(false) };
        Ok(matches!(&*self.force(&b)?, Value::Type(u) if u.family.as_ref().is_some_and(|g| Family::same(f, g))))
    }
    // JSON text for a value: a non-empty list of [String,value]
    // pairs, a record and a HashMap with string keys become objects, other
    // lists arrays; integers stay exact; indent > 0 lays it out.
    fn to_json(&mut self, v: &V, indent: usize, name: &str) -> Result<String> {
        self.json_encode(v, 0, indent, name)
    }
    fn json_encode(&mut self, input: &V, depth: usize, indent: usize, name: &str) -> Result<String> {
        let fail = |m: String| -> Result<String> { err(format!("{name}: {m}")) };
        let pad = |n: usize| if indent > 0 { format!("\n{}", " ".repeat(indent * n)) } else { String::new() };
        let join = |parts: Vec<String>, open: &str, close: &str| if parts.is_empty() { format!("{open}{close}") } else {
            format!("{open}{}{}{close}", parts.iter().map(|p| format!("{}{p}", pad(depth + 1))).collect::<Vec<_>>().join(","), pad(depth))
        };
        let colon = if indent > 0 { ": " } else { ":" };
        let v = self.base_value(input)?;
        match &*v {
            Value::Str(s, at) => Ok(crate::json::quote(&s[*at..])),
            Value::Char(c) => Ok(crate::json::quote(&c.to_string())),
            Value::Bool(b) => Ok(if *b { "true" } else { "false" }.into()),
            Value::Num(Numeric::Int(n), _) => Ok(n.to_string_radix(10)),
            Value::Num(Numeric::Float(f), _) => {
                if !f.is_finite() {
                    return fail(format!("{} has no JSON number", numbers::js_number(*f)));
                }
                Ok(numbers::js_number(*f))
            }
            Value::Num(..) => {
                let text = show::render(self, &v, false)?;
                Err(runtime(format!("{name}: {text} has no JSON number")).hint("convert it with inexact first (a JSON number is an integer or a float)"))
            }
            Value::Record(fields) => {
                let mut parts = vec![];
                for (k, x) in fields.clone() {
                    parts.push(format!("{}{colon}{}", crate::json::quote(&k), self.json_encode(&x, depth + 1, indent, name)?));
                }
                Ok(join(parts, "{", "}"))
            }
            Value::Map(pairs) => {
                let mut parts = vec![];
                for (k, x) in pairs.to_vec() {
                    let key = match &*self.force(&k)? {
                        Value::Str(s, at) => s[*at..].to_string(),
                        Value::Char(c) => c.to_string(),
                        _ => return fail("a HashMap's keys must be strings to become a JSON object".into()),
                    };
                    parts.push(format!("{}{colon}{}", crate::json::quote(&key), self.json_encode(&x, depth + 1, indent, name)?));
                }
                Ok(join(parts, "{", "}"))
            }
            Value::Variant { tag, .. } => Err(runtime(format!("{name}: cannot encode the variant {tag}")).hint("convert it to a record, list or string first")),
            _ if self.is_list(&v)? => {
                let items = self.elements(&v)?;
                let mut pairs = vec![];
                for item in &items {
                    let pair = self.force(item)?;
                    let key = if matches!(&*pair, Value::Nil | Value::Cons(..)) {
                        let parts = self.elements(&pair)?;
                        match (parts.len(), parts.first().map(|k| self.force(k)).transpose()?) {
                            (2, Some(k)) => match &*k {
                                Value::Str(s, at) => Some((s[*at..].to_string(), parts[1].clone())),
                                _ => None,
                            },
                            _ => None,
                        }
                    } else {
                        None
                    };
                    pairs.push(key);
                }
                if !items.is_empty() && pairs.iter().all(|p| p.is_some()) {
                    let mut parts = vec![];
                    for (k, x) in pairs.into_iter().flatten() {
                        parts.push(format!("{}{colon}{}", crate::json::quote(&k), self.json_encode(&x, depth + 1, indent, name)?));
                    }
                    return Ok(join(parts, "{", "}"));
                }
                let mut parts = vec![];
                for x in &items {
                    parts.push(self.json_encode(x, depth + 1, indent, name)?);
                }
                Ok(join(parts, "[", "]"))
            }
            other => fail(format!("cannot encode a {} value", show::kind_name(other))),
        }
    }
    // Whether an index fits what is wanted: numbers by value; a type the
    // value's elements did not decide (VNil's a) fits any type.
    fn same_index(&mut self, wanted: &V, actual: &V) -> Result<bool> {
        let (a, b) = (self.force(wanted)?, self.force(actual)?);
        let open = |v: &Value| matches!(v, Value::Type(t) if t.family.is_none() && t.arguments.is_empty() && (matches!(&*t.name, "_" | "$any") || lower(&t.name)));
        if open(&a) || open(&b) {
            return Ok(true);
        }
        self.equal(&a, &b)
    }
    // A named subtype's value as its base (Money 1.2 is 1.2 to builtins);
    // any other value as it is.
    pub fn base_value(&mut self, v: &V) -> Result<V> {
        let mut x = self.force(v)?;
        loop {
            let inner = match &*x {
                Value::Variant { family: Some(f), fields, .. } if f.base.is_some() && fields.len() == 1 => fields[0].clone(),
                _ => return Ok(x),
            };
            x = self.force(&inner)?;
        }
    }
    // The function a binding is, through aliases ((+) = intrinsics.add) and
    // the meanings clauses overload; None for any other value (a thunk not
    // computed yet is not run, but one reading a field: intrinsics.bind).
    fn function_root(&mut self, v: &V) -> Option<V> {
        let mut v = v.clone();
        for _ in 0..64 {
            let next = match &*v {
                Value::Thunk(cell, _) => {
                    let ready = match &*cell.borrow() {
                        Thunk::Done(x) => Some(Some(x.clone())),
                        Thunk::Pending(e, _) if matches!(&**e, Expr::RecordAccess { .. }) => Some(None),
                        _ => None,
                    };
                    match ready {
                        Some(Some(x)) => x,
                        Some(None) => self.force(&v).ok()?,
                        None => return None,
                    }
                }
                Value::Clauses(f, _) if f.fallback.is_some() => f.fallback.clone().unwrap(),
                _ => break,
            };
            v = next;
        }
        matches!(&*v, Value::Clauses(..) | Value::Native(..)).then_some(v)
    }
    fn function_key(f: &V) -> Option<FnKey> {
        match &**f {
            Value::Clauses(cf, _) => Some(FnKey::Clauses(Rc::as_ptr(cf) as usize)),
            Value::Native(Native { kind: NativeKind::Named(n), .. }, _) => Some(FnKey::Native(n.clone())),
            Value::Native(Native { kind: NativeKind::Constructor { tag, .. }, .. }, _) => Some(FnKey::Constructor(tag.clone())),
            _ => None,
        }
    }
    // Whether a pattern names a type: a list's, or one declared with constructors.
    fn names_type(&mut self, p: &Pattern, env: &Env) -> bool {
        match p {
            Pattern::List(_) | Pattern::Cons { op: None, .. } => true,
            Pattern::Constr { tag, args, .. } => {
                if &**tag == "List" {
                    return true;
                }
                let declared = match env.get(tag) {
                    Some(b) => match &*b {
                        Value::Native(Native { kind: NativeKind::Constructor { family: Some(_), .. }, .. }, _) => true,
                        Value::Variant { family: Some(_), .. } => true,
                        Value::Type(t) => t.family.is_some(),
                        _ => false,
                    },
                    None => false,
                };
                declared || args.iter().any(|q| self.names_type(q, env))
            }
            Pattern::As { left, right } => self.names_type(left, env) || self.names_type(right, env),
            Pattern::Schema { value, .. } | Pattern::TypeBind { value, .. } => self.names_type(value, env),
            _ => false,
        }
    }
    // Clauses for a function visible here, for types: they join it wherever
    // it is called (see attachments), and the name keeps its meaning here.
    fn travelling(&mut self, name: &Rc<str>, clauses: &[Clause], env: &mut Env) -> Result<Option<V>> {
        let arity = clauses[0].params.len();
        let here = env.clone();
        let Some(previous) = env.get(name) else { return Ok(None) };
        // (A method's definition is for a type by what it takes or, as it is
        // overloaded on its result, what its body makes: return x = Parser ...)
        // (The binding is read only for clauses that could be for a type.)
        let typed = clauses.iter().any(|c| c.params.iter().any(|p| !matches!(p, Pattern::Var(_) | Pattern::Wildcard)) || makes_declared(&c.body, &here));
        // (A binding being computed is no method or function to join: it is
        // the very definition being made.)
        let busy = matches!(&*previous, Value::Thunk(c, _) if c.try_borrow().map_or(true, |t| matches!(&*t, Thunk::Busy)));
        // (Nor is a function of this scope's own, which clauses add to.)
        let own = matches!(&*previous, Value::Clauses(f, a) if a.is_empty() && f.arity == arity) && Engine::scope_binding(env, name).is_some();
        if !typed || busy || own {
            return Ok(None);
        }
        let method = match &*self.force(&previous)? {
            Value::Native(Native { kind: NativeKind::Named(n), .. }, applied) if applied.is_empty() => METHODS.iter().find(|(m, _)| *m == &**n).map(|(_, m)| *m),
            _ => None,
        };
        let for_type = clauses.iter().any(|c| c.params.iter().any(|p| self.names_type(p, &here)) || method.is_some() && makes_declared(&c.body, &here));
        if !for_type || method.is_none() && arity == 0 {
            return Ok(None);
        }
        if let Some(method) = method {
            let child = scope(Some(env), false);
            let f = if arity == 0 {
                thunk(&clauses[0].body, &child)
            } else {
                Rc::new(Value::Clauses(Rc::new(ClauseFn { name: name.clone(), clauses: clauses.to_vec(), arity, env: child, fallback: None, shape: Default::default() }), vec![]))
            };
            self.instances.entry(method).or_default().push(f.clone());
            if Engine::scope_binding(env, name).is_none() {
                self.bind_names(env, vec![(name.clone(), previous)]);
            }
            return Ok(Some(f));
        }
        let Some(root) = self.function_root(&previous) else { return Ok(None) };
        // (A clause returning a function takes its arguments too, curried:
        // to TempC = InF f -> ... is to TempC (InF f) = ....)
        let mut clauses = clauses.to_vec();
        let mut arity = arity;
        if let Some(n) = self.known_arity(&root).filter(|n| *n > arity) {
            let flat: Vec<Clause> = clauses.iter().map(|c| self.flat_clause(c.clone(), &here)).collect();
            if flat.iter().all(|c| c.params.len() == n) {
                clauses = flat;
                arity = n;
            }
        }
        if self.known_arity(&root) != Some(arity) {
            return Ok(None);
        }
        let key = Engine::function_key(&root).unwrap();
        let written = Rc::as_ptr(&env.root()) as usize;
        let joined = self.attachments.entry(key).or_default();
        let mut all: Vec<Clause> = vec![];
        if let Some((last, at, n)) = joined.last() {
            if *at == written && n == name {
                if let Value::Clauses(cf, _) = &**last {
                    all.extend(cf.clauses.iter().cloned());
                }
                joined.pop();
            }
        }
        all.extend(clauses.iter().cloned());
        let child = scope(Some(env), false);
        let f = Rc::new(Value::Clauses(Rc::new(ClauseFn { name: name.clone(), clauses: all, arity, env: child, fallback: None, shape: Default::default() }), vec![]));
        joined.push((f.clone(), written, name.clone()));
        if Engine::scope_binding(env, name).is_none() {
            self.bind_names(env, vec![(name.clone(), previous)]);
        }
        Ok(Some(f))
    }
    // The newest joined clauses that take these arguments, applied.
    fn joined_call(&mut self, f: &V, args: &[V]) -> Result<Option<Step>> {
        if self.attachments.is_empty() {
            return Ok(None);
        }
        let Some(key) = Engine::function_key(f) else { return Ok(None) };
        let Some(joined) = self.attachments.get(&key) else { return Ok(None) };
        for (g, _, _) in joined.clone().iter().rev() {
            if let Value::Clauses(cf, _) = &**g {
                if let Some(step) = self.try_clauses(cf, args)? {
                    return Ok(Some(step));
                }
            }
        }
        Ok(None)
    }
    // How an argument fits a pattern, what clauses are ordered by first: 1
    // when it is a value of the type or literal the pattern names, as it is;
    // 0 when the pattern names none or converts it losslessly; -1000 when it
    // cannot match.
    pub fn pattern_score(&mut self, p: &Pattern, arg: &V, env: &Env) -> Result<i32> {
        let (tag, typed, args) = match p {
            Pattern::Int(_) | Pattern::Float(_) | Pattern::Bool(_) | Pattern::Str(_) | Pattern::Char(_) => return Ok(1),
            Pattern::Constr { tag, typed, args, .. } => (tag, *typed, args),
            // (n.(0 : Int) names what either side does.)
            Pattern::As { left, right } => {
                let (l, r) = (self.pattern_score(left, arg, env)?, self.pattern_score(right, arg, env)?);
                return Ok(if l.min(r) < 0 { l.min(r) } else { l.max(r) });
            }
            _ => return Ok(0),
        };
        let bound = env.get(tag);
        if !typed {
            if let Some(b) = &bound {
                if let Value::Native(Native { kind: NativeKind::Constructor { tag: t, .. }, .. }, _) = &**b {
                    if t == tag {
                        return Ok(1);
                    }
                }
            }
        }
        let names_type = typed || args.is_empty();
        let mut ty = match &bound {
            Some(b) if names_type => match &*self.force(b)? {
                Value::Type(t) => Some(t.clone()),
                _ => None,
            },
            _ => None,
        };
        // (A bare type name takes the types within it: d Int = ... takes Int.)
        if !typed {
            if let Some(t) = &ty {
                let v = self.force(arg)?;
                if !matches!(&*v, Value::Type(_) | Value::Nil | Value::Cons(..)) || !self.is_type_value(&v)? {
                    return Ok(-1000);
                }
                let t = Rc::new(Value::Type(t.clone()));
                return Ok(if self.equal(&v, &t)? || self.within(&v, &t)? { 1 } else { -1000 });
            }
        }
        if typed && args.len() > 1 {
            if let Some(t) = ty.clone() {
                let mut applied = Rc::new(Value::Type(t));
                for a in &args[..args.len() - 1] {
                    let x = match a {
                        Pattern::Constr { tag, args, .. } if args.is_empty() => env.get(tag).unwrap_or_else(|| type_named("_")),
                        Pattern::Int(k) => num(Numeric::Int(k.clone())),
                        _ => type_named("_"),
                    };
                    applied = self.apply_value(&applied, x)?;
                }
                ty = match &*self.force(&applied)? {
                    Value::Type(t) => Some(t.clone()),
                    _ => None,
                };
            }
        }
        let Some(ty) = ty else {
            let made = self.force(arg)?;
            return Ok(matches!(&*made, Value::Variant { tag: t, .. } if t == tag) as i32);
        };
        // (A named type's pattern takes one of its values as it is, and
        // converts a value of its base.)
        if let Some(f) = ty.family.as_ref().filter(|f| f.base.is_some()) {
            let x = self.force(arg)?;
            if matches!(&*x, Value::Variant { family: Some(g), .. } if Family::same(g, f)) {
                return Ok(1);
            }
            return Ok(match self.member(&Rc::new(Value::Type(ty.clone())), &x) {
                Ok(Some(_)) => 0,
                _ => -1000,
            });
        }
        if ty.family.is_some() || !ty.choices.is_empty() || ty.counts.is_some() {
            // (A type its arguments cannot make yet ranks as any.)
            return Ok(match self.member(&Rc::new(Value::Type(ty.clone())), arg) {
                Ok(Some(_)) => 1,
                _ => 0,
            });
        }
        // (A named value matches its base's patterns: (Float x) takes Money 1.2.)
        let v = self.base_value(arg)?;
        // (A number: 1 when it is one of the type, 0 when it converts
        // losslessly; a class, Integer or Real, converts nothing.)
        if numbers::numeric_type_name(&ty.name) && ty.family.is_none() {
            let number = match &*v {
                Value::Num(n, t) => Some((n.clone(), t.clone())),
                Value::Char(c) => Some((Numeric::Int(BigInt::from_i64(*c as i64)), Some("Char".into()))),
                _ => None,
            };
            let Some((n, given)) = number else { return Ok(-1000) };
            return Ok(if numbers::matches_type(&ty.name, &n, given.as_deref()) {
                1
            } else if numbers::NUMERIC_CLASSES.contains(&&*ty.name) || numbers::cast_numeric(&ty.name, &n, false).is_err() {
                -1000
            } else {
                0
            });
        }
        Ok(match (&*ty.name, &*v) {
            ("String", Value::Str(..)) => 1,
            ("String", _) if self.is_list(&v)? => if self.text_of(&v).is_ok() { 0 } else { -1000 },
            ("_" | "$any" | "Dynamic", _) => 0,
            // (A HashMap pattern takes a map, converting nothing.)
            ("HashMap", _) => if matches!(&*v, Value::Map(_)) { 1 } else { -1000 },
            _ => if self.member(&Rc::new(Value::Type(ty.clone())), &v)?.is_some() { 1 } else { -1000 },
        })
    }

    // (xs : Vect n a): a list of n steps of items, each an a; n and a, where
    // unbound, are what the list gives. A fixed length reads no further than
    // one item past it.
    #[allow(clippy::too_many_arguments)]
    fn counted_match(&mut self, step: usize, size: &Pattern, element: &Pattern, value: &Pattern, v: &V, env: &Env, binds: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        if !self.is_list(v)? {
            return Ok(false);
        }
        // (A name the clause bound already is known; one bound outside it is
        // known when it is what it stands for, a size or a type, else the
        // pattern's own name.)
        let known = |e: &mut Engine, p: &Pattern, binds: &Vec<(Rc<str>, V)>, size: bool| -> Result<Option<V>> {
            Ok(match p {
                Pattern::Int(k) => Some(num(Numeric::Int(k.clone()))),
                Pattern::Var(n) => match binds.iter().rev().find(|(m, _)| m == n) {
                    Some((_, x)) => Some(x.clone()),
                    None => match env.get(n) {
                        Some(x) => {
                            let y = e.force(&x)?;
                            (if size { matches!(&*y, Value::Num(..)) } else { e.is_type_value(&y)? }).then_some(x)
                        }
                        None => None,
                    },
                },
                _ => None,
            })
        };
        let wanted = match known(self, size, binds, true)? {
            Some(n) => match &*self.force(&n)? {
                Value::Num(Numeric::Int(k), _) => Some(k.to_i64().unwrap_or(-1).max(-1) as i128 * step as i128),
                _ => return Ok(false),
            },
            None => None,
        };
        let mut items = vec![];
        let mut cur = v.clone();
        while let Some((h, t)) = self.cell(&cur)? {
            items.push(h);
            if wanted.is_some_and(|w| items.len() as i128 > w) {
                return Ok(false);
            }
            cur = t;
        }
        match wanted {
            Some(w) if items.len() as i128 != w => return Ok(false),
            None => {
                if items.len() % step != 0 {
                    return Ok(false);
                }
                if let Pattern::Var(n) = size {
                    binds.push((n.clone(), int((items.len() / step) as i64)));
                }
            }
            _ => {}
        }
        // (An element type an empty list left open, the variable itself, is
        // settled by these items.)
        let element_type = match element {
            Pattern::Var(n) => {
                let is_open = |x: &V| matches!(&**x, Value::Type(t) if t.name == *n && t.family.is_none());
                let open = binds.iter().rposition(|(m, x)| m == n && is_open(x));
                // (An enclosing pattern's too, binding it here: (xs : Vect n a) ->
                // (ys : Vect m a) given [] [3] has a Int.)
                let outer = !binds.iter().any(|(m, _)| m == n) && match env.get(n) {
                    Some(x) => is_open(&self.force(&x)?),
                    None => false,
                };
                match open {
                    Some(i) if !items.is_empty() => {
                        binds.remove(i);
                        None
                    }
                    _ if outer && !items.is_empty() => None,
                    _ => known(self, element, binds, false)?,
                }
            }
            Pattern::Constr { tag, args, .. } if args.is_empty() => Some(self.lookup(tag, env)?),
            _ => None,
        };
        let mut converted = vec![];
        match element_type {
            Some(t) => {
                for x in items {
                    match self.member(&t, &x)? {
                        Some(y) => converted.push(y),
                        None => return Ok(false),
                    }
                }
            }
            None => {
                if let Pattern::Var(n) = element {
                    // (A type variable reads no element: a is the elements'
                    // type, computed only if used; an empty list's is the one
                    // it was made as, else a itself.)
                    let given = self.force(v)?;
                    let declared = self.declared_of(&given).and_then(|t| match &*t {
                        Value::Type(u) if u.counts.is_some() && u.arguments.len() == 2 => Some(u.arguments[1].clone()),
                        _ => None,
                    });
                    let held = items.clone();
                    let name = n.clone();
                    let t = if self.textual(&given)? {
                        // (Text's items are Chars, read off a String.)
                        self.text_char(&given)?
                    } else if held.is_empty() {
                        declared.or_else(|| self.empty_item_type(&given)).unwrap_or_else(|| type_named(&name))
                    } else {
                        deferred(move |e| e.union_of_types(&held))
                    };
                    binds.push((n.clone(), t));
                }
                converted = items;
            }
        }
        self.matches(value, &list_of(converted), env, binds)
    }

    // A value's indices in its indexed family: its constructor's result's
    // arguments, its fields' types binding the names they use (VCons a (Vec
    // k a) -> Vec (S k) a: a the head's type, k the tail's index).
    fn indices(&mut self, v: &V) -> Result<Option<Vec<V>>> {
        let x = self.force(v)?;
        let Value::Variant { tag, fields, family: Some(f) } = &*x else { return Ok(None) };
        let Some(variant) = f.def.variants.iter().find(|w| w.tag == *tag).cloned() else { return Ok(None) };
        // (A family without results: the arguments its type has, Box Int
        // for Box 2.)
        let Some(result) = variant.result.clone() else {
            return Ok(match &*self.type_of(&x)? {
                Value::Type(t) => Some(t.arguments.clone()),
                _ => None,
            });
        };
        let here = scope(Some(&f.env), false);
        for (t, value) in variant.fields.iter().zip(fields.clone()) {
            let t = &parser::bare_type(t);
            match &**t {
                Expr::Var(p) if lower(p) => {
                    if here.vars.borrow().get(p).is_none() {
                        let ty = self.type_of(&value)?;
                        here.set(p, ty);
                    }
                }
                _ => {
                    let mut args = vec![];
                    let mut head = t.clone();
                    while let Expr::App { f: g, a, .. } = &*head.clone() {
                        args.insert(0, a.clone());
                        head = g.clone();
                    }
                    if matches!(&*head, Expr::Var(n) if *n == f.name) {
                        if let Some(idx) = self.indices(&value)? {
                            // (A name a field gave already keeps it: VNil's a is any.)
                            for (a, i) in args.iter().zip(idx) {
                                if let Expr::Var(n) = &**a {
                                    if lower(n) && here.vars.borrow().get(n).is_none() {
                                        here.set(n, i);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut args = vec![];
        let mut head = parser::bare_type(&result);
        while let Expr::App { f: g, a, .. } = &*head.clone() {
            args.insert(0, a.clone());
            head = g.clone();
        }
        let mut out = vec![];
        for (at, a) in args.into_iter().enumerate() {
            // (An index no field gives is any type, a variable named as the
            // family's parameter there: VNil's a.)
            // (One bound outside to no type is the variant's own, as in a
            // pattern: a = 100 leaves VNil's a any.)
            if let Expr::Var(n) = &*parser::bare_type(&a) {
                let local = here.vars.borrow().get(n).is_some();
                if lower(n) && !local && self.type_variable_name(n, &f.env)? {
                    out.push(type_named(f.def.parameters.get(at).unwrap_or(n)));
                    continue;
                }
            }
            let v = self.eval(&a, &here)?;
            out.push(self.force(&v)?);
        }
        Ok(Some(out))
    }
    fn indexed_match(&mut self, _f: &Rc<Family>, indices: &[Pattern], value: &Pattern, v: &V, env: &Env, binds: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        let Some(found) = self.indices(v)? else { return Ok(false) };
        for (p, i) in indices.iter().zip(found) {
            match p {
                Pattern::Wildcard => {}
                Pattern::Var(n) => {
                    let known = binds.iter().rev().find(|(m, _)| m == n).map(|(_, x)| x.clone()).or_else(|| env.get(n));
                    match known {
                        Some(k) => {
                            if !self.same_index(&k, &i)? {
                                return Ok(false);
                            }
                        }
                        None => binds.push((n.clone(), i)),
                    }
                }
                other => {
                    let e = assignment_key(other)?;
                    let k = self.eval(&e, env)?;
                    if !self.same_index(&k, &i)? {
                        return Ok(false);
                    }
                }
            }
        }
        self.matches(value, v, env, binds)
    }

    // A name a pattern repeats takes equal values (f x [x] = x).
    fn consistent(&mut self, binds: &[(Rc<str>, V)]) -> Result<bool> {
        for (i, (n, v)) in binds.iter().enumerate() {
            if let Some((_, w)) = binds[..i].iter().find(|(m, _)| m == n) {
                if !self.equal(v, w)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    // The clauses in the order they are tried for these arguments: by score,
    // highest first, then as written.
    fn clause_order(&mut self, cf: &Rc<ClauseFn>, args: &[V], places: &[usize]) -> Result<Vec<usize>> {
        let mut scored = vec![];
        for (n, c) in cf.clauses.iter().enumerate() {
            let mut score = 0;
            for (p, a) in c.params.iter().zip(args) {
                score += self.pattern_score(p, a, &cf.env)?;
            }
            scored.push((score, places[n], n));
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        Ok(scored.into_iter().map(|(_, _, n)| n).collect())
    }

    // Clauses are tried most specific first: one whose patterns match only
    // values another's match goes before it, wherever either was written;
    // patterns neither of which contains the other keep their order. Each
    // clause's place.
    pub fn clause_places(&mut self, clauses: &[Clause], env: &Env) -> Result<Vec<usize>> {
        let mut places = vec![0; clauses.len()];
        let mut left: Vec<usize> = (0..clauses.len()).collect();
        let mut place = 0;
        while !left.is_empty() {
            let mut next = None;
            for &i in &left {
                let mut beaten = false;
                for &j in &left {
                    if j != i && self.more_specific(&clauses[j], &clauses[i], env)? {
                        beaten = true;
                        break;
                    }
                }
                if !beaten {
                    next = Some(i);
                    break;
                }
            }
            let next = next.unwrap_or(left[0]);
            places[next] = place;
            place += 1;
            left.retain(|&i| i != next);
        }
        Ok(places)
    }
    fn more_specific(&mut self, a: &Clause, b: &Clause, env: &Env) -> Result<bool> {
        Ok(self.takes_all(b, a, env)? && (!self.takes_all(a, b, env)? || a.guard.is_some() && b.guard.is_none()))
    }
    // Whether clause b's patterns take every argument clause a's do.
    pub fn takes_all(&mut self, b: &Clause, a: &Clause, env: &Env) -> Result<bool> {
        if a.params.len() != b.params.len() {
            return Ok(false);
        }
        // (A name a clause repeats tests, so takes less: x x.)
        let tests = |c: &Clause| -> Vec<Rc<str>> {
            let all: Vec<Rc<str>> = c.params.iter().flat_map(pattern_names).collect();
            all.iter().enumerate().filter(|(n, x)| all[..*n].contains(x)).map(|(_, x)| x.clone()).collect()
        };
        let (at, bt) = (tests(a), tests(b));
        for (q, p) in b.params.iter().zip(&a.params) {
            if !self.covers(q, p, &bt, &at, env)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
    // q matches every value p matches; a pattern naming a type takes what
    // the type holds (see contains_pattern).
    fn covers(&mut self, q: &Pattern, p: &Pattern, qt: &[Rc<str>], pt: &[Rc<str>], env: &Env) -> Result<bool> {
        if let Pattern::As { left, right } = p {
            return Ok(self.covers(q, left, qt, pt, env)? || self.covers(q, right, qt, pt, env)?);
        }
        if let Some(typed) = self.contains_pattern(q, p, env)? {
            let inner = |x: &Pattern| -> Pattern {
                match x {
                    Pattern::Constr { args, .. } if !args.is_empty() => args[args.len() - 1].clone(),
                    _ => x.clone(),
                }
            };
            let q_args = matches!(q, Pattern::Constr { args, .. } if !args.is_empty());
            return Ok(typed && (!q_args || self.covers(&inner(q), &inner(p), qt, pt, env)?));
        }
        Ok(match q {
            Pattern::Wildcard => true,
            Pattern::Var(n) => !qt.contains(n),
            Pattern::As { left, right } => self.covers(left, p, qt, pt, env)? && self.covers(right, p, qt, pt, env)?,
            Pattern::TypeBind { name, value } => {
                let pv = match p {
                    Pattern::TypeBind { value: v, .. } => (**v).clone(),
                    _ => p.clone(),
                };
                !qt.contains(name) && self.covers(value, &pv, qt, pt, env)?
            }
            Pattern::Int(a) => matches!(p, Pattern::Int(b) if a == b),
            Pattern::Float(a) => matches!(p, Pattern::Float(b) if a == b),
            Pattern::Bool(a) => matches!(p, Pattern::Bool(b) if a == b),
            Pattern::Str(a) => matches!(p, Pattern::Str(b) if a == b),
            Pattern::Char(a) => matches!(p, Pattern::Char(b) if a == b),
            Pattern::Range { lo, hi } => match p {
                Pattern::Int(v) => v >= lo && v <= hi,
                Pattern::Range { lo: l, hi: h } => l >= lo && h <= hi,
                _ => false,
            },
            Pattern::List(qs) => match p {
                Pattern::List(ps) if ps.len() == qs.len() => {
                    for (x, y) in qs.iter().zip(ps) {
                        if !self.covers(x, y, qt, pt, env)? {
                            return Ok(false);
                        }
                    }
                    true
                }
                _ => false,
            },
            Pattern::Cons { head, tail, op } => match p {
                Pattern::Cons { head: h, tail: t, op: o } => o.as_deref().unwrap_or("::") == op.as_deref().unwrap_or("::") && self.covers(head, h, qt, pt, env)? && self.covers(tail, t, qt, pt, env)?,
                Pattern::List(ps) if op.is_none() && !ps.is_empty() => self.covers(head, &ps[0], qt, pt, env)? && self.covers(tail, &Pattern::List(ps[1..].to_vec()), qt, pt, env)?,
                _ => false,
            },
            Pattern::Constr { tag, args, typed, .. } => match p {
                Pattern::Constr { tag: t, args: a, typed: ty, .. } if t == tag && ty == typed && a.len() == args.len() => {
                    for (x, y) in args.iter().zip(a) {
                        if !self.covers(x, y, qt, pt, env)? {
                            return Ok(false);
                        }
                    }
                    true
                }
                _ => false,
            },
            Pattern::RecPat(qs) => matches!(p, Pattern::RecPat(ps) if qs.iter().all(|(k, _)| ps.iter().any(|(o, _)| o == k))),
            _ => false,
        })
    }
    // The run's reading of a pattern naming a type: q takes what p takes
    // when p's type is within q's (Int within Number, a named type within
    // its base), p's literal is one of q's values, or p's constructor makes
    // q's type; undefined when q names no type.
    fn contains_pattern(&mut self, q: &Pattern, p: &Pattern, env: &Env) -> Result<Option<bool>> {
        let type_of = |e: &mut Engine, x: &Pattern| -> Result<Option<V>> {
            let Pattern::Constr { tag, args, typed, .. } = x else { return Ok(None) };
            if !(*typed && args.len() == 1 || args.is_empty()) {
                return Ok(None);
            }
            let Some(bound) = env.get(tag) else { return Ok(None) };
            let t = e.force(&bound)?;
            Ok((!matches!(&*t, Value::Variant { .. }) && e.is_type_value(&t)?).then_some(t))
        };
        let Some(t) = type_of(self, q)? else { return Ok(None) };
        let holds = matches!(q, Pattern::Constr { args, .. } if !args.is_empty());
        let literal = match p {
            Pattern::Int(k) => Some(num(Numeric::Int(k.clone()))),
            Pattern::Float(f) => Some(num(Numeric::Float(*f))),
            Pattern::Str(x) => Some(string(x)),
            Pattern::Char(c) => Some(Rc::new(Value::Char(*c))),
            Pattern::Bool(b) => Some(boolean(*b)),
            _ => None,
        };
        if let Some(l) = literal {
            return Ok(Some(holds && matches!(self.member(&t, &l), Ok(Some(_)))));
        }
        // (A constructor's pattern, Circle r or None, is within its type's.)
        if let Pattern::Constr { tag, typed: false, .. } = p {
            if let Some(bound) = env.get(tag) {
                let made = self.force(&bound)?;
                let family = match &*made {
                    Value::Native(Native { kind: NativeKind::Constructor { family, .. }, .. }, _) => family.clone(),
                    Value::Variant { family, .. } => family.clone(),
                    _ => None,
                };
                if let Some(f) = family {
                    return Ok(Some(holds && matches!(&*t, Value::Type(u) if u.family.as_ref().is_some_and(|g| Family::same(g, &f)))));
                }
            }
        }
        let Some(s) = type_of(self, p)? else { return Ok(Some(false)) };
        if holds != matches!(p, Pattern::Constr { args, .. } if !args.is_empty()) {
            return Ok(Some(false));
        }
        // (A named type's pattern is within its base's: Money within Float.)
        let mut x = Some(s);
        for _ in 0..32 {
            let Some(cur) = x else { break };
            if self.equal(&cur, &t)? || self.within(&cur, &t)? {
                return Ok(Some(true));
            }
            x = match &*self.force(&cur)? {
                Value::Type(u) => u.family.as_ref().and_then(|f| f.base.clone()),
                _ => None,
            };
        }
        Ok(Some(false))
    }

    // The first clause that takes these arguments, its body to run.
    // A clause's result type's head (Int, Option), described from its
    // source without running it.
    pub fn clause_head(&mut self, cf: &ClauseFn, c: &Clause) -> Option<Rc<str>> {
        let one = Rc::new(Value::Clauses(Rc::new(ClauseFn { name: cf.name.clone(), clauses: vec![c.clone()], arity: c.params.len(), env: cf.env.clone(), fallback: None, shape: Default::default() }), vec![]));
        crate::describe::result_head(self, &one, c.params.len())
    }
    // For each clause, its overloads: the clauses with its patterns whose
    // results have other types, itself among them.
    fn result_overloads(&mut self, cf: &ClauseFn) -> Vec<Vec<usize>> {
        let mut out = vec![vec![]; cf.clauses.len()];
        if cf.clauses.len() < 2 {
            return out;
        }
        let keys: Vec<String> = cf.clauses.iter().map(|c| clause_key(&cf.name, c)).collect();
        for (n, k) in keys.iter().enumerate() {
            let group: Vec<usize> = keys.iter().enumerate().filter(|(_, j)| *j == k).map(|(i, _)| i).collect();
            if group.len() < 2 {
                continue;
            }
            let mut heads = vec![];
            for &i in &group {
                let h = self.clause_head(cf, &cf.clauses[i]);
                if !heads.contains(&h) {
                    heads.push(h);
                }
            }
            if heads.len() > 1 {
                out[n] = group;
            }
        }
        out
    }
    // An undecided call made in the type a context names: the overload
    // whose result has that head.
    pub fn chosen_overload(&mut self, cf: &Rc<ClauseFn>, args: &[V], choices: &[usize], head: &str) -> Result<V> {
        for &i in choices {
            let c = cf.clauses[i].clone();
            if self.clause_head(cf, &c).as_deref() != Some(head) {
                continue;
            }
            let mut binds = vec![];
            for (p, a) in c.params.iter().zip(args) {
                if !self.matches(p, a, &cf.env, &mut binds)? {
                    return err(format!("no clause of '{}' matches the given arguments", cf.name));
                }
            }
            let child = parameters(&cf.env, vec![]);
            for (n, v) in binds {
                child.set(&n, v);
            }
            let v = self.eval(&c.body, &child)?;
            return self.force(&v);
        }
        err(format!("no overload of '{}' makes a {}", cf.name, head))
    }
    // A function as its tree of S and K (apn --sk; docs/lambda.md), the
    // leaves evaluated in its scope, each pattern's test the run's own; none
    // where its body has a form the translation does not reach.
    fn tree_of(&mut self, code: &E, clauses: &[Clause], arity: usize, name: &str, env: &Env) -> Option<Rc<crate::sk::Tree>> {
        // (By its first body and its clauses' patterns: clauses added later
        // make another function, and so does a body shared by another, as a
        // clause's is by the lambda its tree binds names with.)
        let patterns = clauses.iter().map(|c| c.params.iter().map(crate::printer::pattern_source).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("; ");
        let key = (Rc::as_ptr(code) as usize, patterns);
        if let Some((held, t)) = self.translations.get(&key) {
            if Rc::ptr_eq(held, code) {
                return t.clone();
            }
        }
        let tree = crate::sk::clauses_tree(name, clauses, arity, &mut EngineHost { engine: self, env: env.clone() }).map(Rc::new);
        self.translations.insert(key, (code.clone(), tree.clone()));
        tree
    }
    // The order a function's clauses are tried in for these arguments:
    // literals first, a constructor's rank by the value, then as written.
    fn clause_sequence(&mut self, cf: &Rc<ClauseFn>, args: &[V]) -> Result<Rc<[usize]>> {
        let shape = self.shape(cf)?;
        Ok(match &shape.fixed_order {
            Some(o) => o.clone(),
            None => {
                let places = shape.places.clone();
                match self.clause_order(cf, args, &places) {
                    // (Ranked by values the run cannot know: as written.)
                    Err(e) if e.kind == Kind::Unknown && self.checking.is_some() => {
                        let mut order: Vec<usize> = (0..cf.clauses.len()).collect();
                        order.sort_by_key(|n| places[*n]);
                        order.into()
                    }
                    other => other?.into(),
                }
            }
        })
    }
    fn shape(&mut self, cf: &Rc<ClauseFn>) -> Result<Rc<Shape>> {
        if cf.shape.get().is_none() {
            let names: Vec<Vec<Rc<str>>> = cf.clauses.iter().map(|c| c.params.iter().flat_map(pattern_names).collect()).collect();
            let self_named = names.iter().flatten().any(|n| *n == cf.name);
            let places = if cf.clauses.len() > 1 { self.clause_places(&cf.clauses, &cf.env)? } else { vec![0] };
            // (Only a constructor pattern's rank depends on the value: clauses
            // without one, or one clause, rank the same for every call, once.)
            let dynamic = cf.clauses.len() > 1 && cf.clauses.iter().any(|c| c.params.iter().any(|p| matches!(p, Pattern::Constr { .. })));
            let fixed_order = (!dynamic).then(|| {
                let mut scored: Vec<(i32, usize, usize)> = cf.clauses.iter().enumerate().map(|(n, c)| {
                    (c.params.iter().filter(|p| matches!(p, Pattern::Int(_) | Pattern::Float(_) | Pattern::Bool(_) | Pattern::Str(_) | Pattern::Char(_))).count() as i32, places[n], n)
                }).collect();
                scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
                scored.into_iter().map(|(_, _, n)| n).collect()
            });
            let overloads = self.result_overloads(cf);
            let _ = cf.shape.set(Rc::new(Shape { self_named, fixed_order, places, overloads, tree: Default::default() }));
        }
        Ok(cf.shape.get().unwrap().clone())
    }
    fn try_clauses(&mut self, cf: &Rc<ClauseFn>, args: &[V]) -> Result<Option<Step>> {
        if let Some(c) = &mut self.checking {
            c.called.insert(Rc::as_ptr(cf) as usize);
        }
        let entered = match self.repeated_call(Rc::as_ptr(cf) as usize, args)? {
            typed::Call::Known(v) => return Ok(Some(Step::Val(v))),
            typed::Call::Entered(i) => Some(i),
            typed::Call::Plain => None,
        };
        let order = self.clause_sequence(cf, args)?;
        let shape = cf.shape.get().unwrap();
        let self_named = shape.self_named;
        // (A parameter named as the function is equal to it: x x = 1.)
        let own = if self_named { cf.env.vars.borrow().get(&cf.name).cloned() } else { None };
        for &n in order.iter() {
            let c = &cf.clauses[n];
            let mut binds = match &own {
                Some(f) => vec![(cf.name.clone(), f.clone())],
                None => vec![],
            };
            let mut fits = true;
            let single = cf.clauses.len() == 1 && cf.fallback.is_none();
            let was = self.checking.as_mut().map(|c| std::mem::replace(&mut c.constraining, single));
            let matched = (|| -> Result<bool> {
                for (i, (p, a)) in c.params.iter().zip(args).enumerate() {
                    if !self.matches_or_choose(Rc::as_ptr(&c.body) as usize + i, p, a, &cf.env, &mut binds)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            })();
            if let (Some(c), Some(was)) = (&mut self.checking, was) {
                c.constraining = was;
            }
            if !matched? {
                fits = false;
            }
            if !fits || !self.consistent(&binds)? {
                continue;
            }
            // (A name bound twice is one value, which consistent checked: the
            // definition's own name stays itself, x x = x.)
            let child = parameters(&cf.env, binds);
            if let Some(g) = &c.guard {
                let t = self.eval(g, &child)?;
                if !self.truthy(&t)? {
                    continue;
                }
            }
            // (Overloads differing only in result type: the context of the
            // result chooses, Int (read "3").)
            if !shape.overloads[n].is_empty() {
                return Ok(Some(Step::Val(Rc::new(Value::Pending(Rc::new(Pending::Call(cf.clone(), args.to_vec(), shape.overloads[n].clone())))))));
            }
            // (A static run's call taking a clause written as fail message
            // fails whenever it runs; a fail written elsewhere is the run's.)
            if self.checking.is_some() && fails_directly(&c.body) {
                let message = match &*parser::bare_type(&c.body) {
                    Expr::App { a, .. } => self.eval(a, &child).and_then(|m| show::render(self, &m, true)),
                    _ => Ok(String::new()),
                };
                return match message {
                    Ok(text) => Err(self.failing(&text)),
                    Err(_) => Err(misvalued("this call reaches fail whenever it runs")),
                };
            }
            if let Some(i) = entered {
                return Ok(Some(Step::Val(self.gives(i, &c.body, &child))));
            }
            return Ok(Some(Step::Tail(c.body.clone(), child)));
        }
        Ok(None)
    }

    // ---- code as data

    // A list whose items bind: each item runs as written after the bindings
    // before it, a binding's item is the field it binds ([x = 1, x + 1] is
    // [["x", 1], 2]), and x <- m is m, which binds x only when do runs it.
    // step n code: n levels into code's (last) item, as code: a name goes
    // to what it is defined as, a block to its last statement, a value not
    // computed yet to its code, and anything else computable evaluates one
    // level (step 1 [1 + 2] is [3]); an action stays as written.
    fn step_into(&mut self, count: &V, code: &V) -> Result<V> {
        let n = match &*self.force(count)? {
            Value::Num(Numeric::Int(k), _) if !k.is_negative() => k.to_i64().unwrap_or(i64::MAX),
            _ => return err("step needs a non-negative int count"),
        };
        let code = self.force(code)?;
        let item = if self.is_list(&code)? { self.elements(&code)?.pop() } else { None };
        let Some((mut expr, mut env)) = item.and_then(|i| self.written(&i)) else {
            return Err(runtime("step takes code: a list's items as written").hint("quote what to step into: step 1 [inner]"));
        };
        let mut found: Option<V> = None;
        let mut level = 0;
        while level < n {
            // (Free descents: a name to its value, a block to its last statement.)
            loop {
                match &*expr.clone() {
                    Expr::Var(name) if found.is_none() => {
                        found = Some(env.get(name).unwrap_or_else(nil));
                        break;
                    }
                    Expr::Block { stmts, .. } => match stmts.last() {
                        Some(last) if !matches!(&**last, Expr::StmDef { .. } | Expr::PatDef { .. }) => expr = last.clone(),
                        _ => break,
                    },
                    _ => break,
                }
            }
            // (A value not computed yet is its code.)
            if let Some(v) = found.take() {
                match self.how_written(&v) {
                    Some(w) => {
                        (expr, env) = w;
                        level += 1;
                        continue;
                    }
                    None => {
                        found = Some(v);
                        break;
                    }
                }
            }
            if matches!(&*expr, Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Str(_) | Expr::Char(_)) {
                break;
            }
            let v = self.eval(&expr, &env)?;
            let v = self.force(&v)?;
            if matches!(&*v, Value::Io(_) | Value::Pending(_)) {
                break;
            }
            expr = self.value_expr(&v)?;
            level += 1;
        }
        let expr = match found {
            Some(v) => self.value_expr(&v)?,
            None => expr,
        };
        self.code_list(&[expr], &env)
    }
    // A value as the literal that writes it, for step's levels: lists and
    // records item by item.
    fn value_expr(&mut self, v: &V) -> Result<E> {
        let v = self.force(v)?;
        if self.is_list(&v)? && !matches!(&*v, Value::Str(..)) {
            let mut items = vec![];
            for x in self.elements(&v)? {
                items.push(self.value_expr(&x)?);
            }
            return Ok(rc(Expr::List { v: items, types: false }));
        }
        Ok(match &*v {
            Value::Num(Numeric::Int(k), None) => rc(Expr::Int(k.clone())),
            Value::Num(x, _) => rc(Expr::Numeric(x.clone())),
            Value::Bool(b) => rc(Expr::Bool(*b)),
            Value::Str(..) => rc(Expr::Str(self.text_of(&v)?.as_str().into())),
            Value::Char(c) => rc(Expr::Char(*c)),
            Value::Record(fields) => {
                let mut out = vec![];
                for (k, x) in fields.clone() {
                    out.push((k.clone(), self.value_expr(&x)?));
                }
                rc(Expr::Record { v: out, items: None, declared: None })
            }
            other => var(&format!("<{}>", show::kind_name(other))),
        })
    }
    // The term a value is when a name with no rule stopped it: rewritten as
    // far as the rules go (None for one stopped by anything else).
    pub fn finished(&mut self, v: &V, stopped: &Error) -> Result<Option<E>> {
        if !stopped.unbound() || self.checking.is_some() {
            return Ok(None);
        }
        let mut v = v.clone();
        loop {
            let inner = match &*v {
                Value::Thunk(_, Some(w)) => match w.env() {
                    Some(env) => return self.written_out(&w.expr, env).map(Some),
                    None => return Ok(None),
                },
                Value::Thunk(cell, None) => match &*cell.borrow() {
                    Thunk::Pending(e, env) => Err((e.clone(), env.clone())),
                    Thunk::Tail(x) | Thunk::Done(x) => Ok(x.clone()),
                    _ => return Ok(None),
                },
                _ => return Ok(None),
            };
            match inner {
                Ok(x) => v = x,
                Err((e, env)) => return self.written_out(&e, env).map(Some),
            }
        }
    }
    // (A value a name was given is what the name was given, as far as it is
    // written: z = [1,x] * 2 is the term [1,x] * 2, not z.)
    fn written_out(&mut self, e: &E, env: Env) -> Result<E> {
        let (mut e, mut env, mut within) = (e.clone(), env, vec![]);
        while let Expr::Var(n) = &*e.clone() {
            let Some(v) = env.get(n).filter(|v| !within.iter().any(|w| Rc::ptr_eq(w, v))) else { break };
            let Some((given, at)) = self.how_written(&v) else { break };
            within.push(v);
            (e, env) = (given, at);
        }
        self.rewritten(&e, &env, &mut within)
    }
    // (within: the names being rewritten; one met again stays, x = y + x.)
    fn rewritten(&mut self, e: &E, env: &Env, within: &mut Vec<V>) -> Result<E> {
        let made = self.eval(e, env);
        let stuck = match made.clone().and_then(|v| self.force(&v)) {
            Ok(v) if matches!(&*v, Value::Num(..) | Value::Bool(_) | Value::Str(..) | Value::Char(_)) => return self.value_expr(&v),
            Ok(_) => false,
            Err(error) if error.unbound() => true,
            Err(error) => return Err(error),
        };
        // (A part a call gives back, head [x + 1], is the part.)
        if let (true, Ok(v), false) = (stuck, made, matches!(&**e, Expr::Var(_))) {
            if let Some((given, env)) = self.how_written(&v).filter(|(x, _)| !Rc::ptr_eq(x, e)) {
                return self.rewritten(&given, &env, within);
            }
        }
        match &**e {
            // (Dynamic holds every value: the term is of it as it is.)
            Expr::App { f, a, ascribed: true, .. } if self.eval(f, env).and_then(|t| self.force(&t)).is_ok_and(|t| self.holds_all(&t)) => self.rewritten(a, env, within),
            Expr::Var(n) => {
                let Some(v) = env.get(n) else { return Ok(e.clone()) };
                // (A definition is its name, a parameter what it was given.)
                if within.iter().any(|w| Rc::ptr_eq(w, &v)) || !stuck && !env.parameter_scope(n) {
                    return Ok(e.clone());
                }
                let Some((given, env)) = self.how_written(&v) else { return Ok(e.clone()) };
                within.push(v.clone());
                let term = self.rewritten(&given, &env, within);
                within.pop();
                term
            }
            Expr::Block { stmts, .. } if stmts.len() == 1 && !binds(&stmts[0]) => self.rewritten(&stmts[0], env, within),
            Expr::Lambda { .. } | Expr::PatternLambda { .. } | Expr::Block { .. } | Expr::Record { .. } | Expr::StmDef { .. } | Expr::PatDef { .. } | Expr::TypeDef(_) => Ok(e.clone()),
            Expr::Ternary { cond, then, els } if stuck => match self.eval(cond, env).and_then(|v| self.force(&v)) {
                Ok(v) => self.rewritten(if matches!(&*v, Value::Bool(true)) { then } else { els }, env, within),
                Err(_) => self.rewritten_parts(e, env, within),
            },
            _ => {
                if let Some((body, child)) = stuck.then(|| self.entered(e, env)).flatten() {
                    return self.rewritten(&body, &child, within);
                }
                self.rewritten_parts(e, env, within)
            }
        }
    }
    // Whether every value is of this type.
    fn holds_all(&self, t: &Value) -> bool {
        matches!(t, Value::Type(u) if self.takes_any(u) || u.family.is_none() && &*u.name == "Dynamic")
    }
    fn rewritten_parts(&mut self, e: &E, env: &Env, within: &mut Vec<V>) -> Result<E> {
        let mut failed = Ok(());
        let made = crate::ast::map_children(e, &mut |c| self.rewritten(c, env, within).unwrap_or_else(|error| {
            failed = Err(error);
            c.clone()
        }));
        failed.map(|()| made)
    }
    // The clause a call takes: its body, and the scope of its parameters.
    fn entered(&mut self, e: &E, env: &Env) -> Option<(E, Env)> {
        let mut args = vec![];
        let mut f = e.clone();
        while let Expr::App { f: g, a, ascribed: false, .. } = &*f.clone() {
            args.insert(0, self.argument(a, env).ok()?);
            f = g.clone();
        }
        let f = self.eval(&f, env).and_then(|v| self.force(&v)).ok()?;
        let Value::Clauses(cf, applied) = &*f else { return None };
        let args = [applied.clone(), args].concat();
        match (args.len() == cf.arity).then(|| self.try_clauses(cf, &args).ok().flatten())?? {
            Step::Tail(body, child) => Some((body, child)),
            Step::Val(_) => None,
        }
    }
    fn code_list(&mut self, items: &[E], env: &Env) -> Result<V> {
        let mut values = vec![];
        let mut here = env.clone();
        for x in items {
            let v = self.code_item(x, &mut here)?;
            values.push(v);
        }
        Ok(list_of(values))
    }
    fn code_item(&mut self, x: &E, here: &mut Env) -> Result<V> {
        if let Expr::PatDef { pattern, value, eager: true, .. } = &**x {
            let item = Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Pending(value.clone(), here.clone())), Some(Written::new(x, &here, true, false))));
            // (Its names are bound when the code runs: do joins them.)
            let after = scope(Some(here), false);
            for n in pattern_names(pattern) {
                let shown = n.clone();
                let unbound = deferred(move |_| Err(runtime(format!("'{shown}' is bound when the code runs")).hint("run the list with do, which runs each x <- m in turn")));
                self.running.retain(|w| w.strong_count() > 0);
                self.running.push(Rc::downgrade(&unbound));
                after.set(&n, unbound);
            }
            *here = after;
            return Ok(item);
        }
        // ([..] = r opening a record an x <- m item binds opens it only when
        // the code runs: here it is an item as written.)
        let opens_running = is_use(x).is_some_and(|r| self.mentions_running(r, here));
        if !item_binds(x) || opens_running {
            return Ok(item(x, here));
        }
        let before = here.clone();
        let mut scope_after = scope(Some(here), false);
        // (An item taking a value apart matches when a name it binds is
        // read: parse "x :: xs = ys" reads no ys.)
        if let Expr::PatDef { pattern, value, eager: false, update: None } = &**x {
            if !matches!(pattern, Pattern::Var(_)) {
                let value = thunk(value, here);
                let matched: Rc<std::cell::RefCell<Option<Vec<(Rc<str>, V)>>>> = Default::default();
                let at = here.clone();
                let (p, v, m) = (pattern.clone(), value.clone(), matched.clone());
                let take = Rc::new(move |e: &mut Engine| -> Result<Vec<(Rc<str>, V)>> {
                    if let Some(b) = &*m.borrow() {
                        return Ok(b.clone());
                    }
                    let mut binds = vec![];
                    let forced = e.force(&v)?;
                    if !e.matches(&p, &forced, &at, &mut binds)? {
                        return err(format!("the item {} = ... did not match its value", crate::printer::pattern_source(&p)));
                    }
                    *m.borrow_mut() = Some(binds.clone());
                    Ok(binds)
                });
                let names = pattern_names(pattern);
                for n in &names {
                    let (take, n2) = (take.clone(), n.clone());
                    scope_after.set(n, deferred(move |e| {
                        let binds = take(e)?;
                        Ok(binds.into_iter().rev().find(|(m, _)| *m == n2).map(|(_, v)| v).unwrap_or_else(nil))
                    }));
                }
                *here = scope_after.clone();
                let pairs: Vec<V> = names.iter().map(|n| list_of(vec![string(n), scope_after.get(n).unwrap()])).collect();
                let value = if pairs.len() == 1 { pairs[0].clone() } else { list_of(pairs) };
                return Ok(Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Done(value)), Some(Written::new(x, &before, true, false)))));
            }
        }
        self.run_statement(x, &mut scope_after)?;
        let mut names: Vec<(Rc<str>, V)> = vec![];
        let mut s = Some(scope_after.clone());
        while let Some(sc) = s {
            if Rc::ptr_eq(&sc, here) {
                break;
            }
            for n in sc.order().iter() {
                if !names.iter().any(|(m, _)| m == n) {
                    names.push((n.clone(), scope_after.get(n).unwrap()));
                }
            }
            s = sc.parent.clone();
        }
        // (_ binds nothing.)
        names.retain(|(n, _)| &**n != "_");
        *here = scope_after;
        let value = match names.as_slice() {
            [(n, v)] if matches!(&**x, Expr::StmDef { .. } | Expr::PatDef { .. }) || is_use(x).is_some() => list_of(vec![string(n), v.clone()]),
            _ => list_of(names.iter().map(|(n, v)| list_of(vec![string(n), v.clone()])).collect()),
        };
        Ok(Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Done(value)), Some(Written::new(x, &before, true, false)))))
    }
    // The names bound in here since base, the latest version of each.
    fn bound_since(&self, here: &Env, base: &Env) -> Vec<(Rc<str>, V)> {
        let mut names: Vec<(Rc<str>, V)> = vec![];
        let mut s = Some(here.clone());
        while let Some(sc) = s {
            if Rc::ptr_eq(&sc, base) {
                break;
            }
            for n in sc.order().iter() {
                if !names.iter().any(|(m, _)| m == n) {
                    names.push((n.clone(), here.get(n).unwrap()));
                }
            }
            s = sc.parent.clone();
        }
        names
    }
    // The item of code that binds name last (what the code leaves it as):
    // its position, the value, and whether it binds name alone (x = ...).
    // Only items written as code are walked; x <- m binds x only when do
    // runs the code.
    fn code_binding(&mut self, code: &V, name: &str) -> Result<Option<(usize, V, bool)>> {
        let mut found = None;
        let mut cur = code.clone();
        let mut at = 0;
        while let Some((h, t)) = self.cell(&cur)? {
            let Some((e, _)) = self.written(&h) else { break };
            if item_binds(&e) || matches!(&*e, Expr::PatDef { eager: true, .. }) {
                // (An item opening a record, [..] = r, binds its fields,
                // which its value pairs with their names.)
                let names = match &*e {
                    Expr::StmDef { name: n, .. } => vec![n.clone()],
                    Expr::PatDef { pattern, .. } => pattern_names(pattern),
                    _ => {
                        let value = self.force(&h)?;
                        let items = self.elements(&value)?;
                        let mut names = vec![];
                        if let (2, Ok(n)) = (items.len(), self.text_of(&items[0])) {
                            names.push(n.as_str().into());
                        } else {
                            for p in items {
                                let pair = if self.is_list(&p)? { self.elements(&p)? } else { vec![] };
                                if let Some(Ok(n)) = pair.first().map(|k| self.text_of(k)) {
                                    names.push(n.as_str().into());
                                }
                            }
                        }
                        names
                    }
                };
                if names.iter().any(|n| &**n == name) {
                    if matches!(&*e, Expr::PatDef { eager: true, .. }) {
                        return Err(runtime(format!("code binds {name} only when it runs")).hint("do runs the code: x <- m binds x for the items after it"));
                    }
                    let simple = matches!(&*e, Expr::StmDef { name: n, .. } if &**n == name) || matches!(&*e, Expr::PatDef { pattern: Pattern::Var(_), .. });
                    let value = self.force(&h)?;
                    let pairs = self.elements(&value)?;
                    let single = pairs.len() == 2 && self.text_of(&pairs[0]).ok().as_deref() == Some(name);
                    let value = if simple && pairs.len() == 2 || single {
                        pairs[1].clone()
                    } else {
                        let mut v = None;
                        for p in pairs {
                            let pair = self.elements(&p)?;
                            if pair.len() == 2 && self.text_of(&pair[0]).ok().as_deref() == Some(name) {
                                v = Some(pair[1].clone());
                            }
                        }
                        match v {
                            Some(v) => v,
                            None => break,
                        }
                    };
                    found = Some((at, value, simple));
                }
            }
            at += 1;
            cur = t;
        }
        Ok(found)
    }
    // How an assigned value was written, where it was: its expression and
    // scope, unless it names a value already made.
    fn given(&self, v: &V) -> Option<(E, Env)> {
        self.how_written(v).filter(|(e, _)| !matches!(&**e, Expr::Var(_)))
    }
    // A record given as written, with its scope.
    fn written_record(&self, v: &V) -> Option<(E, Env)> {
        let (e, env) = self.how_written(v)?;
        let e = bare_block(&e);
        matches!(&*e, Expr::Record { items: Some(_), .. }).then_some((e, env))
    }
    // How a value itself was written, where it was.
    fn how_written(&self, v: &V) -> Option<(E, Env)> {
        match &**v {
            Value::Thunk(_, Some(w)) => Some((w.expr.clone(), w.env()?)),
            _ => None,
        }
    }
    // Code with the item at a place replaced by an item as written, which
    // runs as the code's items do; the items after it run again with it.
    fn replace_item(&mut self, code: &V, at: usize, e: &E, env: &Env) -> Result<V> {
        let mut before = vec![];
        let mut cur = code.clone();
        loop {
            let Some((h, t)) = self.cell(&cur)? else { return err(format!("index {at} out of range")) };
            if before.len() == at {
                // (The new item runs after the items before it, as ++ runs
                // them: edited 1 = x * 3 reads the x an earlier item binds.)
                let mut here = env.clone();
                let item = list_of(vec![self.code_item(e, &mut here)?]);
                let earlier = list_of(before);
                let left = match self.append_code(&earlier, &item)? {
                    Some(joined) => joined,
                    None => append(self, earlier, item)?,
                };
                return Ok(match self.append_code(&left, &t)? {
                    Some(joined) => joined,
                    None => append(self, left, t)?,
                });
            }
            before.push(h);
            cur = t;
        }
    }
    // What code yields, item by item (print, reduce): a binding the field of
    // each name it binds, [name, value] (one name's is the item itself), an
    // x <- m item nothing, and an item after one the block of the bindings
    // before it ending in it ([x <- m, f x] yields { x <- m; f x }; run if
    // undecided). An item's own value stays its statement's.
    pub fn code_yields(&mut self, list: V, bindings: Vec<V>) -> V {
        deferred(move |e| {
            let (mut rest, mut bindings) = (list.clone(), bindings.clone());
            loop {
                let Some((h, t)) = e.cell(&rest)? else { return Ok(nil()) };
                rest = t;
                if let Some((x, _)) = e.written(&h) {
                    let runs = matches!(&*x, Expr::PatDef { eager: true, .. });
                    if runs || item_binds(&x) {
                        bindings.push(h.clone());
                        let fields = if runs {
                            vec![]
                        } else {
                            let value = e.force(&h)?;
                            match e.cell(&value)? {
                                None => vec![],
                                Some((first, _)) if !matches!(&*e.force(&first)?, Value::Str(..)) => e.elements(&value)?,
                                Some(_) => vec![h.clone()],
                            }
                        };
                        if fields.is_empty() {
                            continue;
                        }
                        let after = e.code_yields(rest, bindings);
                        return Ok(fields.into_iter().rev().fold(after, |tail, f| cons(f, tail)));
                    }
                }
                let item = e.yielded(h, &bindings);
                return Ok(cons(item, e.code_yields(rest, bindings)));
            }
        })
    }
    fn yielded(&mut self, item: V, bindings: &[V]) -> V {
        let Some((x, env)) = self.written(&item) else { return item };
        let mut stmts: Vec<E> = bindings.iter().filter_map(|b| self.written(b).map(|(e, _)| e)).collect();
        if !stmts.iter().any(|s| matches!(&**s, Expr::PatDef { eager: true, .. })) {
            return item;
        }
        stmts.push(x);
        let block = rc(Expr::Block { stmts, style: '{' });
        // (An undecided block, of returns, is run as the REPL runs it:
        // [x <- return 1, return x] yields 1.)
        deferred(move |e| {
            let v = e.eval(&block, &env)?;
            let v = e.reference(&v)?;
            if matches!(&*v, Value::Pending(_)) { e.run_io(v) } else { Ok(v) }
        })
    }
    // Whether code reads a name an x <- m item binds, which is bound only
    // when the code runs.
    fn mentions_running(&self, e: &E, here: &Env) -> bool {
        let mut names = vec![];
        free_names(e, &mut names);
        names.iter().any(|n| here.get(n).is_some_and(|v| self.running.iter().any(|w| w.upgrade().is_some_and(|r| Rc::ptr_eq(&r, &v)))))
    }
    // isType t v: whether v is of type t.
    fn is_type(&mut self, t: &V, v: &V) -> Result<bool> {
        let t = self.force(t)?;
        if let Value::Type(ty) = &*t {
            // (A named type's values are its own: 5 is no Count.)
            if let Some(f) = ty.family.as_ref().filter(|f| f.base.is_some()) {
                let x = self.force(v)?;
                return Ok(matches!(&*x, Value::Variant { family: Some(g), .. } if Family::same(g, f)));
            }
            // (A union's are each choice's: 4 is no (Positive | String).)
            // (A type of lists, whose choices are list forms, unfolds
            // whole below.)
            let mut types = true;
            for c in ty.choices.clone() {
                types &= matches!(&*self.force(&c)?, Value::Type(_));
            }
            if types && ty.family.is_none() && !ty.choices.is_empty() && ty.refine.is_none() {
                for c in ty.choices.clone() {
                    if self.is_type(&c, v)? {
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
        }
        // (Belonging is decided whole, without casting: a field or an item
        // is read here as membership reads it, 1.0 being no Int and a record
        // no HashMap; a type of lists unfolds along the value, an endless
        // one too.)
        let exact = std::mem::replace(&mut self.exact, true);
        let r = self.item_of(&t, v);
        self.exact = exact;
        r
    }
    // Whether one of code's first items is a binding, in scope after it.
    fn binds_before(&mut self, code: &V, at: usize) -> Result<bool> {
        let mut cur = code.clone();
        for _ in 0..at {
            let Some((h, t)) = self.cell(&cur)? else { return Ok(false) };
            if self.written(&h).is_some_and(|(e, _)| item_binds(&e)) {
                return Ok(true);
            }
            cur = t;
        }
        Ok(false)
    }
    // xs ++ ys where xs is code: the items of ys run again after xs's
    // bindings, each binding of xs in scope for them (not where it would
    // reach a function's parameter).
    fn append_code(&mut self, left: &V, right: &V) -> Result<Option<V>> {
        // (Code is written items, cell by cell: a list made otherwise is none.)
        let mut items = vec![];
        let mut cur = left.clone();
        loop {
            let c = self.force(&cur)?;
            match &*c {
                Value::Nil => break,
                Value::Cons(h, t) if self.written(h).is_some() => {
                    items.push(h.clone());
                    cur = t.clone();
                }
                _ => return Ok(None),
            }
        }
        let mut bindings: Vec<(Rc<str>, V)> = vec![];
        for x in &items {
            if let Some((e, env)) = self.written(x) {
                if item_binds(&e) {
                    let mut sc = scope(Some(&env), false);
                    self.run_statement(&e, &mut sc)?;
                    let mut s = Some(sc.clone());
                    while let Some(scn) = s {
                        if Rc::ptr_eq(&scn, &env) {
                            break;
                        }
                        for n in scn.order().iter() {
                            bindings.retain(|(m, _)| m != n);
                            bindings.push((n.clone(), sc.get(n).unwrap()));
                        }
                        s = scn.parent.clone();
                    }
                }
            }
        }
        if bindings.is_empty() {
            return Ok(None);
        }
        let mut out = items;
        for x in self.elements(right)? {
            let Some((e, env)) = self.written(&x) else {
                out.push(x);
                continue;
            };
            let mut here = scope(Some(&env), false);
            for (n, v) in &bindings {
                if env.parameter_scope(n) {
                    continue;
                }
                here.set(n, v.clone());
            }
            let before = here.clone();
            let v = self.code_item(&e, &mut here)?;
            if item_binds(&e) {
                let mut s = Some(here.clone());
                while let Some(sc) = s {
                    if Rc::ptr_eq(&sc, &before) {
                        break;
                    }
                    for n in sc.order().iter() {
                        bindings.retain(|(m, _)| m != n);
                        bindings.push((n.clone(), here.get(n).unwrap()));
                    }
                    s = sc.parent.clone();
                }
            }
            out.push(v);
        }
        Ok(Some(list_of(out)))
    }

    // How an item was written, through the names it was passed by.
    pub fn written(&mut self, v: &V) -> Option<(E, Env)> {
        let mut v = v.clone();
        for _ in 0..64 {
            let Value::Thunk(cell, Some(w)) = &*v else { return None };
            if w.item.get() || !matches!(&*w.expr, Expr::Var(_)) {
                return if w.item.get() { self.how_written(&v).or_else(|| self.value_code(cell)) } else { None };
            }
            let next = match &*cell.borrow() {
                Thunk::Done(x) => Some(x.clone()),
                _ => None,
            };
            let next = match next {
                Some(x) => x,
                None => {
                    let Expr::Var(n) = &*w.expr else { return None };
                    w.env()?.get(n)?
                }
            };
            v = next;
        }
        None
    }
    // An item whose scope a collection forgot is the code of its value.
    fn value_code(&mut self, cell: &std::cell::RefCell<Thunk>) -> Option<(E, Env)> {
        let x = match &*cell.borrow() {
            Thunk::Done(x) => x.clone(),
            Thunk::Pending(e, env) => return Some((e.clone(), env.clone())),
            _ => return None,
        };
        let here = parameters(&self.prelude, vec![]);
        let name: Rc<str> = format!("<{}>", show::kind_name(&x)).into();
        here.set(&name, x.clone());
        Some((self.field_code(&name, &x).ok()?, here))
    }
    // A value in code: a literal, or the name it has there.
    fn field_code(&mut self, name: &Rc<str>, x: &V) -> Result<E> {
        match &**x {
            Value::Num(..) | Value::Bool(_) | Value::Str(..) | Value::Char(_) => self.value_expr(x),
            _ => Ok(var(name)),
        }
    }
    fn written_list(&mut self, code: &V) -> Result<Option<Vec<(E, Env)>>> {
        let mut out = vec![];
        for x in self.elements(code)? {
            match self.written(&x) {
                Some(w) => out.push(w),
                None => return Ok(None),
            }
        }
        Ok(Some(out))
    }
    pub fn written_text(&mut self, v: &V) -> Result<String> {
        let value = self.force(v)?;
        if !matches!(&*value, Value::Nil | Value::Cons(..)) {
            return show::render(self, &value, false);
        }
        let mut items = vec![];
        for x in self.elements(&value)? {
            items.push(match self.written(&x) {
                Some((e, _)) => crate::printer::item_source(&e),
                None => self.written_text(&x)?,
            });
        }
        Ok(format!("[{}]", show::items_text(&items)))
    }
    fn term_text(&mut self, v: &V) -> Result<String> {
        if let Some((e, _)) = self.written(v) {
            return Ok(crate::printer::item_source(&e));
        }
        // (A part is the term that makes it, whatever has been computed
        // since.)
        if let Value::Thunk(_, Some(w)) = &**v {
            return Ok(crate::printer::item_source(&w.expr));
        }
        self.layer_text(v)
    }
    // A list or record a literal made remembers it: debug shows it as
    // written, its layout and comments kept.
    fn literal(&mut self, e: &E, made: V) -> V {
        if matches!(&*made, Value::Cons(..) | Value::Record(_)) {
            if self.literals.len() >= 64 && self.literals.len().is_power_of_two() {
                self.literals.retain(|_, (w, _)| w.strong_count() > 0);
            }
            self.literals.insert(Rc::as_ptr(&made) as *const u8 as usize, (Rc::downgrade(&made), e.clone()));
        }
        made
    }
    // The source of the literal a value was written as, from its first line's indentation.
    fn literal_text(&self, v: &V) -> Option<String> {
        let (held, e) = self.literals.get(&(Rc::as_ptr(v) as *const u8 as usize))?;
        held.upgrade().filter(|h| Rc::ptr_eq(h, v))?;
        let (start, _, src) = crate::ast::location(e)?;
        let chars: Vec<char> = src.text.chars().collect();
        // (To its closing bracket: strings, characters and comments aside.)
        let (mut depth, mut i) = (0i32, start);
        while i < chars.len() {
            match chars[i] {
                '"' | '\'' => {
                    let q = chars[i];
                    i += 1;
                    while i < chars.len() && chars[i] != q {
                        i += if chars[i] == '\\' { 2 } else { 1 };
                    }
                }
                '#' => {
                    while i < chars.len() && chars[i] != '\n' {
                        i += 1;
                    }
                    continue;
                }
                '[' | '(' | '{' => depth += 1,
                ']' | ')' | '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let line_start = chars[..start].iter().rposition(|c| *c == '\n').map_or(0, |n| n + 1);
        let indent = chars[line_start..start].iter().take_while(|c| **c == ' ').count();
        let text: String = chars[start..(i + 1).min(chars.len())].iter().collect();
        let mut lines = text.split('\n');
        let mut out = vec![lines.next().unwrap_or("").to_string()];
        for line in lines {
            let spaces = line.chars().take_while(|c| *c == ' ').count().min(indent);
            out.push(line[spaces..].to_string());
        }
        Some(out.join("\n"))
    }
    // debug: the outer layer of a value, its parts as the terms that make them.
    pub fn layer_text(&mut self, v: &V) -> Result<String> {
        let value = match self.force(v) {
            Err(error) => return show::term_text(self, v, error),
            Ok(value) => value,
        };
        if let Some(text) = self.literal_text(&value) {
            return Ok(text);
        }
        let part = |text: String| if text.contains(char::is_whitespace) && !text.starts_with(['[', '(', '{', '"', '\'']) { format!("({})", text) } else { text };
        if matches!(&*value, Value::Nil | Value::Cons(..)) {
            let mut heads: Vec<String> = vec![];
            let mut rest = value.clone();
            loop {
                let Some((h, t)) = self.cell(&rest)? else { return Ok(format!("[{}]", show::items_text(&heads))) };
                heads.push(self.term_text(&h)?);
                // (A tail written as a term shows as it, computed or not.)
                let t = match &*t {
                    Value::Thunk(cell, None) => match &*cell.borrow() {
                        Thunk::Tail(x) => x.clone(),
                        _ => t.clone(),
                    },
                    _ => t.clone(),
                };
                let term = matches!(&*t, Value::Thunk(_, Some(w)) if !matches!(&*w.expr, Expr::List { .. }));
                if term {
                    let mut parts: Vec<String> = heads.into_iter().map(|h| if h.contains(char::is_whitespace) { format!("({})", h) } else { h }).collect();
                    let tail = self.term_text(&t)?;
                    parts.push(part(tail));
                    return Ok(parts.join(" :: "));
                }
                rest = t;
            }
        }
        match &*value {
            Value::Variant { tag, fields, .. } if !fields.is_empty() => {
                let mut parts = vec![tag.to_string()];
                for f in fields.clone() {
                    let t = self.term_text(&f)?;
                    parts.push(part(t));
                }
                Ok(parts.join(" "))
            }
            Value::Record(fields) => {
                let mut parts = vec![];
                for (k, x) in fields.clone() {
                    let text = self.term_text(&x)?;
                    // (A function shows a line an alternative, its clauses or
                    // instances: in a record each is a clause of the field,
                    // f = x -> ... being one.)
                    let function = matches!(self.force(&x).as_deref(), Ok(Value::Closure { .. } | Value::Clauses(..) | Value::Native(..)));
                    if function {
                        parts.extend(text.lines().map(|line| format!("{} = {}", k, line)));
                    } else {
                        parts.push(format!("{} = {}", k, text));
                    }
                }
                let line = format!("[{}]", parts.join(", "));
                // (What does not fit a line is written as a record is, a
                // field a line.)
                if line.len() <= 99 && !line.contains('\n') {
                    return Ok(line);
                }
                let lines: Vec<String> = parts.iter().map(|p| format!("    {}", p.replace('\n', "\n    "))).collect();
                Ok(format!("[\n{}\n]", lines.join("\n")))
            }
            _ => show::render(self, &value, false),
        }
    }
    fn sym(&mut self, name: &str) -> Result<V> {
        let f = self.prelude.get("Sym").ok_or_else(|| runtime("Sym is not defined"))?;
        self.apply_value(&f, string(name))
    }
    fn applied_term(&mut self, f: V, args: Vec<V>) -> Result<V> {
        let app = self.prelude.get("App").ok_or_else(|| runtime("App is not defined"))?;
        let mut g = f;
        for a in args {
            let h = self.apply_value(&app, g)?;
            g = self.apply_value(&h, a)?;
        }
        Ok(g)
    }
    fn node(&mut self, head: &str, args: Vec<V>) -> Result<V> {
        let h = self.sym(head)?;
        self.applied_term(h, args)
    }
    // Code as data: a name is Sym name, an application App f a, syntax its
    // name applied to its parts, a literal itself, a list a list of terms.
    pub fn term_of(&mut self, e: &E) -> Result<V> {
        Ok(match &**e {
            Expr::Numeric(n) => num(n.clone()),
            Expr::Int(v) => num(Numeric::Int(v.clone())),
            Expr::Float(v) => num(Numeric::Float(*v)),
            Expr::Bool(b) => boolean(*b),
            Expr::Str(s) => Rc::new(Value::Str(s.clone(), 0)),
            Expr::Char(c) => Rc::new(Value::Char(*c)),
            Expr::Placeholder => self.sym("_")?,
            Expr::Var(n) => self.sym(n)?,
            Expr::Binop { op, l, r, reassociate } => {
                if *reassociate {
                    let fixities = self.fixities.clone();
                    let g = parser::reassociate(e, &|o: &str| fixities.get(o).or_else(|| parser::prelude_fixities().get(o)).copied().unwrap_or(parser::DEFAULT_FIXITY))?;
                    if let Expr::Binop { op, l, r, .. } = &*g {
                        let (a, b) = (self.term_of(l)?, self.term_of(r)?);
                        return self.node(op, vec![a, b]);
                    }
                }
                let (a, b) = (self.term_of(l)?, self.term_of(r)?);
                self.node(op, vec![a, b])?
            }
            Expr::Pipe { f, x } => {
                let (a, b) = (self.term_of(f)?, self.term_of(x)?);
                self.node("$", vec![a, b])?
            }
            Expr::Unop { op, e: x } => {
                let a = self.term_of(x)?;
                self.node(if *op == UnOp::Neg { "negate" } else { "not" }, vec![a])?
            }
            Expr::App { f, a, ascribed: true, .. } => {
                let t = match &**f {
                    Expr::PatternLambda { params, .. } => match &params[0] {
                        Pattern::Schema { type_, .. } => type_.clone(),
                        _ => f.clone(),
                    },
                    _ => f.clone(),
                };
                let (x, y) = (self.term_of(a)?, self.term_of(&t)?);
                self.node(":", vec![x, y])?
            }
            Expr::App { f, a, .. } => {
                let (x, y) = (self.term_of(f)?, self.term_of(a)?);
                self.applied_term(x, vec![y])?
            }
            Expr::Lambda { params, body } => {
                let own = |x: &Expr, p: &str| matches!(x, Expr::Var(n) if &**n == p);
                let section = match &**body {
                    Expr::Binop { op, l, r, .. } => Some((op.to_string(), l.clone(), r.clone())),
                    Expr::Pipe { f, x } => Some(("$".to_string(), f.clone(), x.clone())),
                    _ => None,
                };
                if let Some((op, l, r)) = section.filter(|_| params.len() == 1 && &*params[0] == "$S") {
                    if own(&l, "$S") {
                        let o = self.sym(&op)?;
                        let rt = self.term_of(&r)?;
                        return self.node("()", vec![o, rt]);
                    }
                    if own(&r, "$S") {
                        let lt = self.term_of(&l)?;
                        return self.node(&op, vec![lt]);
                    }
                }
                let mut names = vec![];
                for p in params.iter() {
                    names.push(self.sym(p)?);
                }
                let b = self.term_of(body)?;
                self.node("->", vec![list_of(names), b])?
            }
            Expr::PatternLambda { params, body, guard } => {
                let b = match guard {
                    Some(g) => {
                        let (gt, bt) = (self.term_of(g)?, self.term_of(body)?);
                        self.node("|", vec![gt, bt])?
                    }
                    None => self.term_of(body)?,
                };
                let mut ps = vec![];
                for p in params {
                    ps.push(self.pattern_term(p)?);
                }
                self.node("->", vec![list_of(ps), b])?
            }
            Expr::Ternary { cond, then, els } => {
                let (c, t, f) = (self.term_of(cond)?, self.term_of(then)?, self.term_of(els)?);
                self.node("?:", vec![c, t, f])?
            }
            Expr::List { v, .. } => {
                let mut items = vec![];
                for x in v {
                    items.push(self.term_of(x)?);
                }
                list_of(items)
            }
            Expr::Record { v, .. } => {
                let mut items = vec![];
                for (k, x) in v {
                    let key = self.sym(&show::key_source(k))?;
                    let value = self.term_of(x)?;
                    items.push(self.node("=", vec![key, value])?);
                }
                list_of(items)
            }
            Expr::RecordAccess { rec, field, argument, scoped } => {
                let r = self.term_of(rec)?;
                let k = match argument.as_ref().filter(|_| *scoped) {
                    Some(a) => {
                        let stmts: Vec<E> = match &**a {
                            Expr::Block { stmts, .. } => stmts.clone(),
                            _ => vec![a.clone()],
                        };
                        let mut ts = vec![];
                        for st in &stmts {
                            ts.push(self.term_of(st)?);
                        }
                        self.node("{}", vec![list_of(ts)])?
                    }
                    None => self.sym(&show::key_source(field))?,
                };
                self.node(".", vec![r, k])?
            }
            Expr::Pluck { rec, entries, values, .. } => {
                let r = self.term_of(rec)?;
                let k = match values {
                    Some(v) => self.term_of(v)?,
                    None => {
                        let mut items = vec![];
                        for x in entries {
                            items.push(match x {
                                Entry::Key(k) => self.sym(k)?,
                                Entry::Renamed(a, b) => {
                                    let (ka, kb) = (self.sym(&show::key_source(a))?, self.sym(b)?);
                                    self.node("=", vec![ka, kb])?
                                }
                            });
                        }
                        list_of(items)
                    }
                };
                self.node(".", vec![r, k])?
            }
            Expr::Range { lo, second, hi } => {
                let l = self.term_of(lo)?;
                let h = match hi {
                    Some(h) => self.term_of(h)?,
                    None => nil(),
                };
                let mut args = vec![l, h];
                if let Some(s) = second {
                    args.push(self.term_of(s)?);
                }
                self.node("..", args)?
            }
            Expr::Block { stmts, style } => {
                if stmts.len() == 1 && *style == '(' {
                    return self.term_of(&stmts[0]);
                }
                let mut ts = vec![];
                for st in stmts {
                    match &**st {
                        Expr::StmDef { name, clauses, .. } => ts.extend(self.clause_terms(name, clauses)?),
                        _ => ts.push(self.term_of(st)?),
                    }
                }
                self.node("{}", vec![list_of(ts)])?
            }
            Expr::StmDef { name, clauses, .. } => {
                let mut binds = self.clause_terms(name, clauses)?;
                if binds.len() == 1 { binds.pop().unwrap() } else { self.node("{}", vec![list_of(binds)])? }
            }
            Expr::TypeDef(_) => return err("a type declaration has no form as code"),
            Expr::PatDef { pattern, value, eager, .. } => {
                if matches!(&**value, Expr::SetItem { .. } | Expr::SetFields { .. }) {
                    return self.term_of(value);
                }
                let (p, v) = (self.pattern_term(pattern)?, self.term_of(value)?);
                self.node(if *eager { "<-" } else { "=" }, vec![p, v])?
            }
            Expr::SetItem { rec, index, value } => {
                let (r, i, v) = (self.term_of(rec)?, self.term_of(index)?, self.term_of(value)?);
                let target = self.applied_term(r, vec![i])?;
                self.node("=", vec![target, v])?
            }
            Expr::SetFields { rec, entries, value, path, aliases } => {
                let mut r = self.term_of(rec)?;
                for key in path.clone().unwrap_or_default() {
                    let k = self.sym(&show::key_source(&key))?;
                    r = self.node(".", vec![r, k])?;
                }
                let target = if entries.len() == 1 && aliases.is_none() {
                    let k = self.sym(&show::key_source(&entries[0]))?;
                    self.node(".", vec![r, k])?
                } else {
                    let mut ks = vec![];
                    for k in entries {
                        ks.push(self.sym(k)?);
                    }
                    self.node(".", vec![r, list_of(ks)])?
                };
                let v = self.term_of(value)?;
                self.node("=", vec![target, v])?
            }
        })
    }
    fn clause_terms(&mut self, name: &str, clauses: &[Clause]) -> Result<Vec<V>> {
        let mut out = vec![];
        for c in clauses {
            let head = self.sym(name)?;
            let mut ps = vec![];
            for p in &c.params {
                ps.push(self.pattern_term(p)?);
            }
            let left = self.applied_term(head, ps)?;
            let body = self.term_of(&c.body)?;
            out.push(self.node("=", vec![left, body])?);
        }
        Ok(out)
    }
    fn pattern_term(&mut self, p: &Pattern) -> Result<V> {
        Ok(match p {
            Pattern::Var(n) => self.sym(n)?,
            Pattern::Wildcard => self.sym("_")?,
            Pattern::Int(v) => num(Numeric::Int(v.clone())),
            Pattern::Float(v) => num(Numeric::Float(*v)),
            Pattern::Str(s) => Rc::new(Value::Str(s.clone(), 0)),
            Pattern::Char(c) => Rc::new(Value::Char(*c)),
            Pattern::Bool(b) => boolean(*b),
            Pattern::List(v) => {
                let mut items = vec![];
                for q in v {
                    items.push(self.pattern_term(q)?);
                }
                list_of(items)
            }
            Pattern::Cons { head, tail, op } => {
                let (h, t) = (self.pattern_term(head)?, self.pattern_term(tail)?);
                self.node(op.as_deref().unwrap_or("::"), vec![h, t])?
            }
            Pattern::Constr { tag, args, typed, .. } => {
                if !typed {
                    let head = self.sym(tag)?;
                    let mut ps = vec![];
                    for q in args {
                        ps.push(self.pattern_term(q)?);
                    }
                    self.applied_term(head, ps)?
                } else {
                    let value = self.pattern_term(&args[args.len() - 1])?;
                    let head = self.sym(tag)?;
                    let mut ts = vec![];
                    for q in &args[..args.len() - 1] {
                        ts.push(self.pattern_term(q)?);
                    }
                    let t = self.applied_term(head, ts)?;
                    self.node(":", vec![value, t])?
                }
            }
            Pattern::TypeBind { name, value } => {
                let (v, t) = (self.pattern_term(value)?, self.sym(name)?);
                self.node(":", vec![v, t])?
            }
            Pattern::Schema { type_, value, .. } => {
                let (v, t) = (self.pattern_term(value)?, self.term_of(type_)?);
                self.node(":", vec![v, t])?
            }
            Pattern::As { left, right } => {
                let (l, r) = (self.pattern_term(left)?, self.pattern_term(right)?);
                self.node(".", vec![l, r])?
            }
            Pattern::RecPat(v) => {
                let mut items = vec![];
                for (k, b) in v {
                    let bound = self.sym(b)?;
                    let key = self.sym(&if &**k == "_" { k.to_string() } else { show::key_source(k) })?;
                    items.push(self.node("=", vec![bound, key])?);
                }
                list_of(items)
            }
            Pattern::Range { lo, hi } => {
                let (l, h) = (num(Numeric::Int(lo.clone())), num(Numeric::Int(hi.clone())));
                self.node("..", vec![l, h])?
            }
            Pattern::Guarded { value, guard } => {
                let (v, g) = (self.pattern_term(value)?, self.term_of(guard)?);
                self.node("|", vec![v, g])?
            }
        })
    }

    fn known_arity(&self, v: &V) -> Option<usize> {
        match &**v {
            Value::Native(n, applied) => Some(n.arity - applied.len()),
            Value::Clauses(f, applied) => Some(f.arity - applied.len()),
            Value::Closure { params, at, .. } => Some(params.len() - at),
            _ => None,
        }
    }

    // pattern = value: a dotted one whose root is bound updates it instead
    // (v.x = 1 sets v's field), as the parser's update says.
    fn pattern_binding(&mut self, pattern: &Pattern, value: &E, eager: bool, env: &mut Env, update: Option<&Update>) -> Result<V> {
        if let Some(u) = update {
            if env.get(&u.name).is_some() {
                if let Some(message) = &u.error {
                    return err(message.clone());
                }
                let name: Rc<str> = u.name.as_str().into();
                return self.pattern_binding(&Pattern::Var(name), &u.value, false, env, None);
            }
        }
        let here = env.clone();
        // (A pattern's value is computed where it is read, the pattern
        // reading only what it takes apart: v.x = missing : Dynamic binds
        // names. An update, binding the name it changes, converts at once:
        // v.x = .2 for an Int field fails there.)
        let mut v = if eager || matches!(pattern, Pattern::Var(_)) { self.eval(value, &here)? } else { thunk(value, &here) };
        if eager {
            // (A Dynamic action a static run skipped gives a value it skips
            // too, run where [..] reads its names.)
            let met = if self.checking.is_some() { self.force(&v).err() } else { None };
            if let Some(real) = met.and_then(|e| self.skipped_real(&e)) {
                let ran = deferred(move |e: &mut Engine| {
                    e.force(&real)?;
                    e.run_stmt(real)
                });
                v = self.skipped(ran);
                if let Pattern::Var(name) = pattern {
                    self.bind_names(env, vec![(name.clone(), v.clone())]);
                    return Ok(v);
                }
                return Err(self.unknown());
            }
            // (The result's outer value is evaluated now: x <- return (x + 1)
            // reads the old x, and a cell made there is one cell.)
            let action = self.force(&v)?;
            if !matches!(&*action, Value::Io(_) | Value::Pending(_)) {
                return Err(runtime(format!("<- runs an action, not {}", self.type_name(&action))).hint("bind a value with `=`"));
            }
            v = self.run_stmt(v)?;
            // (A value only the run knows, of a type the static run does,
            // stays that: line <- readStdin binds a String.)
            v = match self.reference(&v) {
                Err(e) if e.kind == Kind::Unknown && e.typed.is_some() => v,
                r => r?,
            };
        }
        if let Pattern::Var(name) = pattern {
            self.bind_names(env, vec![(name.clone(), v.clone())]);
            return Ok(v);
        }
        // (A value the pattern refuses fails where the value is written.)
        let mut binds = vec![];
        let refused = match self.matches(pattern, &v, &here, &mut binds) {
            Ok(true) => None,
            Ok(false) if self.checking.is_some() => match self.mismatch_reason(pattern, &v, &here) {
                Ok(reason) => Some(reason.unwrap_or_else(|| mistyped("this pattern can never match its value"))),
                Err(e) => return Err(placed(e, value)),
            },
            Ok(false) => Some(runtime("binding pattern did not match its value")),
            Err(e) => return Err(placed(e, value)),
        };
        if let Some(refused) = refused {
            return Err(placed(refused, value));
        }
        self.bind_names(env, binds);
        Ok(v)
    }

    fn open(&mut self, opened: &E, env: &mut Env) -> Result<()> {
        let here = env.clone();
        let v = self.eval(opened, &here)?;
        let v = self.force_names(&v)?;
        // (Code is spliced where [..] stands: its statements run here.)
        if matches!(&*v, Value::Cons(..)) {
            let items = self.elements(&v)?;
            let written: Vec<Option<(E, Env)>> = items.iter().map(|x| self.written(x)).collect();
            // (Code: items as written, one at least a definition.)
            let defines = written.iter().flatten().any(|(e, _)| matches!(&**e, Expr::StmDef { .. } | Expr::PatDef { .. } | Expr::TypeDef(_)));
            if defines && written.iter().all(|w| w.is_some()) {
                for (e, _) in written.into_iter().flatten() {
                    self.run_statement(&e, env)?;
                }
                return Ok(());
            }
        }
        // (A list of records opens each: [..] = std.[option,text].)
        let records = if self.is_list(&v)? { self.elements(&v)? } else { vec![v] };
        let mut binds = vec![];
        for r in records {
            let r = self.force_names(&r)?;
            let Value::Record(fields) = &*r else {
                // (A static run words it as the checker does.)
                if self.checking.is_some() {
                    return Err(mistyped("[..] needs a statically known record or list of records; use Dynamic for runtime exports"));
                }
                return err("[..] opens a record, code, or a list of records");
            };
            binds.extend(fields.iter().cloned());
        }
        self.bind_names(env, binds);
        Ok(())
    }

    // What a name in X = A | B is bound to here: nothing or a constructor of
    // X (new), a constructor declared alone, another type's constructor, a
    // type; a name bound to any other value is new, the declaration
    // shadowing it.
    fn alternative(&mut self, name: &Rc<str>, declared: &Rc<str>, env: &Env) -> Result<Alternative> {
        let Some(bound) = env.get(name) else { return Ok(Alternative::New) };
        let value = self.force(&bound)?;
        let (family, shared) = match &*value {
            Value::Native(Native { kind: NativeKind::Constructor { family, .. }, .. }, _) => (family.clone(), false),
            Value::Variant { family, fields, tag } => (family.clone(), fields.is_empty() && family.as_ref().is_some_and(|f| f.name == *tag)),
            _ => return Ok(if self.is_type_value(&value)? { Alternative::Type } else { Alternative::New }),
        };
        let Some(f) = family else { return Ok(Alternative::New) };
        if f.name == *declared {
            return Ok(Alternative::New);
        }
        if f.def.variants.len() == 1 && f.def.name == *name && !f.def.extends {
            return Ok(Alternative::Declared);
        }
        Ok(if shared { Alternative::Type } else { Alternative::Constructor })
    }

    // A type declaration: new constructors, or a union of existing types.
    fn declare_in(&mut self, def: &DataDef, env: &Env) -> Result<Option<V>> {
        // (An alternative naming a list's own constructor, by its name or
        // another bound to it (Nil, Cons), is that constructor.)
        let mut list_tags = vec![];
        for v in &def.variants {
            let own = &*v.tag == "[]" || &*v.tag == "::" || match env.get(&v.tag) {
                Some(b) => match &*self.force(&b)? {
                    Value::Nil => v.arity == 0,
                    Value::Native(Native { kind: NativeKind::Named(n), .. }, a) => &**n == "intrinsics.cons" && a.is_empty() && v.arity == 2,
                    _ => false,
                },
                None => false,
            };
            list_tags.push(own);
        }
        let mut kinds = vec![];
        for (v, own) in def.variants.iter().zip(&list_tags) {
            kinds.push(if def.extends || &*v.tag == &*def.name {
                Alternative::New
            } else if *own {
                if v.result.is_some() { Alternative::New } else { Alternative::Type }
            } else {
                self.alternative(&v.tag, &def.name, env)?
            });
        }
        let fresh = kinds.iter().zip(&list_tags).all(|(k, own)| *own || *k == Alternative::New);
        if list_tags.iter().any(|x| *x) && def.variants.iter().any(|v| v.result.is_some()) {
            // A family of lists (Vect n a): its index counts the items, each
            // step adding as many as its :: holds before its tail.
            // (a :: a :: Pairs k a adds two: the items before its tail,
            // however the :: nest.)
            let step = def.variants.iter().map(|v| {
                let mut count = v.arity.saturating_sub(1);
                let mut tail = v.fields.last().cloned();
                while let Some(t) = tail {
                    match &*parser::bare_type(&t) {
                        Expr::Binop { op, r, .. } if &**op == "::" => {
                            count += 1;
                            tail = Some(r.clone());
                        }
                        _ => tail = None,
                    }
                }
                count
            }).max().unwrap_or(1).max(1);
            env.root().set(&def.name, list_family(&def.name, step));
            return Ok(None);
        }
        if list_tags.iter().any(|x| *x) && list_tags.iter().all(|x| *x) {
            // (X a = [] | a :: X a is the list's own type, List.)
            let is_var = |e: &E, n: &str| matches!(&*parser::bare_type(e), Expr::Var(m) if &**m == n);
            let list_union = def.parameters.len() == 1 && def.variants.len() == 2 && def.variants.iter().all(|v| v.result.is_none())
                && def.variants.iter().any(|v| v.arity == 0)
                && def.variants.iter().any(|v| v.arity == 2 && is_var(&v.fields[0], &def.parameters[0]) && matches!(&*parser::bare_type(&v.fields[1]), Expr::App { f, a, .. } if is_var(f, &def.name) && is_var(a, &def.parameters[0])));
            if list_union {
                env.root().set(&def.name, type_named("List"));
                return Ok(None);
            }
            // A union of list types (Pairs a = [] | a :: a :: Pairs a): a
            // type of lists whose alternatives unfold as a value is read.
            let alternatives: Vec<E> = def.variants.iter().map(|v| if v.arity == 0 {
                list(vec![])
            } else {
                binop("::", v.fields[0].clone(), v.fields[1].clone())
            }).collect();
            let made = scope(Some(env), false);
            made.set("$listShape", Rc::new(Value::Native(Native { kind: NativeKind::Named("$listShape".into()), arity: 3 }, vec![])));
            let params: Vec<E> = def.parameters.iter().map(|p| var(p)).collect();
            let body = app(app(app(var("$listShape"), rc(Expr::Str(def.name.clone()))), list(params)), list(alternatives));
            let bound = if def.parameters.is_empty() {
                thunk(&body, &made)
            } else {
                let clause = Clause { params: def.parameters.iter().map(|p| Pattern::Var(p.clone())).collect(), body, guard: None };
                Rc::new(Value::Clauses(Rc::new(ClauseFn { name: def.name.clone(), clauses: vec![clause], arity: def.parameters.len(), env: made, fallback: None, shape: Default::default() }), vec![]))
            };
            env.root().set(&def.name, bound);
            return Ok(None);
        }
        if def.variants.is_empty() || fresh {
            // (A constructor belongs to one type in its scope.)
            for name in std::iter::once(&def.name).chain(def.variants.iter().map(|v| &v.tag)) {
                let owner = env.root().vars.borrow().get(name).and_then(|b| match &**b {
                    Value::Native(Native { kind: NativeKind::Constructor { family: Some(f), .. }, .. }, _) | Value::Variant { family: Some(f), .. } => Some(f.name.clone()),
                    _ => None,
                });
                if let Some(owner) = owner.filter(|o| *o != def.name) {
                    return Err(mistyped(format!("cannot redeclare value constructor {name}; it belongs to {owner}")));
                }
            }
            // (Declarations naming one type make one type: in one source the
            // parser joins them, and one an earlier input declared is added to
            // here.)
            let earlier = Engine::scope_binding(env, &def.name).filter(|_| def.extends).and_then(|t| match &*t {
                Value::Type(t) if t.arguments.is_empty() => t.family.clone().filter(|f| f.base.is_none()),
                _ => None,
            });
            let def = &match &earlier {
                Some(f) => parser::extended_declaration(&f.def, def)?,
                None => def.clone(),
            };
            let family = Rc::new(Family { name: def.name.clone(), def: def.clone(), env: scope(Some(env), false), base: None, earlier });
            let t = Rc::new(Value::Type(Rc::new(TypeV { name: def.name.clone(), arguments: vec![], family: Some(family.clone()), choices: vec![], refine: None, counts: None, description: None, read: false })));
            env.root().set(&def.name, t.clone());
            family.env.set(&def.name, t);
            for v in &def.variants {
                let value = if v.arity == 0 {
                    Rc::new(Value::Variant { tag: v.tag.clone(), fields: vec![], family: Some(family.clone()) })
                } else {
                    let logic = v.logic.as_ref().map(|l| Rc::new(Value::Clauses(Rc::new(ClauseFn { name: v.tag.clone(), clauses: l.clauses.clone(), arity: v.arity, env: family.env.clone(), fallback: None, shape: Default::default() }), vec![])));
                    Rc::new(Value::Native(Native { kind: NativeKind::Constructor { tag: v.tag.clone(), family: Some(family.clone()), logic }, arity: v.arity }, vec![]))
                };
                env.root().set(&v.tag, value.clone());
                family.env.set(&v.tag, value);
            }
            // (An enumeration has to Int by declaration: each constructor its
            // position, to Int East is 1.)
            if enumeration(&def) {
                let clauses: Vec<Clause> = def.variants.iter().enumerate().map(|(n, v)| Clause {
                    params: vec![Pattern::Constr { tag: "Int".into(), args: vec![], typed: false, head: false }, Pattern::Constr { tag: v.tag.clone(), args: vec![], typed: false, head: false }],
                    body: rc(Expr::Int(BigInt::from_i64(n as i64))),
                    guard: None,
                }).collect();
                let f = Rc::new(Value::Clauses(Rc::new(ClauseFn { name: "to".into(), clauses, arity: 2, env: family.env.clone(), fallback: None, shape: Default::default() }), vec![]));
                let written = Rc::as_ptr(&env.root()) as usize;
                // (Given by declaration, it yields to an instance the program
                // writes, before or after: to Int West = 9 wins. Instances are
                // tried newest first, so it goes first, under the type's name,
                // so no clause the program writes joins it.)
                self.attachments.entry(FnKey::Native("to".into())).or_default().insert(0, (f, written, def.name.clone()));
            }
            return Ok(None);
        }
        // (A constructor declared alone is its own type's, declared into
        // another by naming it there; types joined without parentheses
        // declare nothing.)
        if let Some(v) = def.variants.iter().zip(&kinds).find(|(_, k)| **k == Alternative::Declared).map(|(v, _)| v) {
            let head = std::iter::once(def.name.to_string()).chain(def.parameters.iter().map(|p| p.to_string())).collect::<Vec<_>>().join(" ");
            return err(format!("{} = ... declares {}, and {} is declared already; declare it into {} where it is: {} ... : {} = _", def.name, v.tag, v.tag, def.name, v.tag, head));
        }
        if kinds.iter().all(|k| *k == Alternative::Type) && !list_tags.iter().all(|x| *x) {
            if kinds.len() == 1 {
                let tag = &def.variants[0].tag;
                return err(format!("{} = | {} declares a constructor, and {} is a type already (a built-in type cannot be replaced)", def.name, tag, tag));
            }
            let tags: Vec<String> = def.variants.iter().map(|v| v.tag.to_string()).collect();
            let typed = def.variants.iter().zip(&list_tags).find(|(_, own)| !**own).map(|(v, _)| v.tag.to_string()).unwrap_or_default();
            let params: String = def.parameters.iter().map(|p| format!(" {}", p)).collect();
            return err(format!("{} = {} declares constructors, and {} is a type already; their union is written in parentheses: {}{} = ({})", def.name, tags.join(" | "), typed, def.name, params, tags.join(" | ")));
        }
        if let Some(v) = def.variants.iter().zip(&kinds).find(|(_, k)| **k == Alternative::Constructor).map(|(v, _)| v) {
            return err(format!("{}'s alternative {} is a constructor of another type; a union lists types", def.name, v.tag));
        }
        // A union of existing types (List a = Nil | Cons a (List a)): its
        // alternatives' values; the list's own constructors make the list type.
        let mut members = vec![];
        let mut list_parts = 0;
        if let Some(v) = def.variants.iter().zip(&kinds).find(|(_, k)| **k == Alternative::New).map(|(v, _)| v) {
            let typed = def.variants.iter().zip(&kinds).find(|(_, k)| **k == Alternative::Type).map(|(w, _)| w.tag.to_string()).unwrap_or_default();
            return err(format!("{} mixes a type ({}) and a new constructor ({}): its alternatives are all types (a union) or all new (a declaration)", def.name, typed, v.tag));
        }
        for v in &def.variants {
            let Some(bound) = env.get(&v.tag) else { return Err(crate::error::unbound(&v.tag)) };
            let bound = self.force(&bound)?;
            match &*bound {
                Value::Nil => list_parts += 1,
                Value::Native(Native { kind: NativeKind::Named(n), .. }, a) if &**n == "intrinsics.cons" && a.is_empty() => list_parts += 1,
                _ => members.push(bound.clone()),
            }
        }
        let t = if list_parts == def.variants.len() {
            type_named("List")
        } else {
            Rc::new(Value::Type(Rc::new(TypeV { name: def.name.clone(), arguments: vec![], family: None, choices: members, refine: None, counts: None, description: None, read: false })))
        };
        env.root().set(&def.name, t);
        Ok(None)
    }

    // ---- evaluation

    // A value read as data: a Mutable cell's contents.
    #[inline]
    pub fn force(&mut self, v: &V) -> Result<V> {
        match already(v) {
            Some(x) if !matches!(&*x, Value::Mutable(_)) => Ok(x),
            _ => self.forced(v),
        }
    }
    fn forced(&mut self, v: &V) -> Result<V> {
        let mut v = match self.reference(v) {
            // (A union's value is the member this path takes it as.)
            Err(e) if e.kind == Kind::Unknown => match self.checking.as_ref().and_then(|c| c.members.iter().find(|(t, ..)| e.term.as_ref() == Some(t))).cloned() {
                Some((_, one, choice)) => {
                    self.relies(choice);
                    return self.reference(&one);
                }
                None => return Err(e),
            },
            r => r?,
        };
        while let Value::Mutable(cell) = &*v {
            let inner = self.cell_value(cell);
            v = self.reference(&inner)?;
        }
        Ok(v)
    }

    // A value computed (its thunks), a Mutable cell kept as the cell.
    #[inline]
    pub fn reference(&mut self, v: &V) -> Result<V> {
        match self.made(v) {
            Some(x) => Ok(x),
            None => self.computed(v),
        }
    }
    // A value already computed, which the code being checked so reads.
    #[inline]
    fn made(&mut self, v: &V) -> Option<V> {
        let x = already(v)?;
        if let Some(c) = &mut self.checking {
            c.together.read(v);
        }
        Some(x)
    }
    fn computed(&mut self, v: &V) -> Result<V> {
        let mut v = v.clone();
        loop {
            // (A C function of no arguments is called where it is read, again
            // at each read: c.tick + c.tick calls it twice; one declared IO T
            // is an action there, calling C each time it runs.)
            if let Value::Native(Native { kind: NativeKind::Foreign(foreign), arity: 0 }, _) = &*v {
                let Foreign { symbol, address, result, owner, action, .. } = &**foreign;
                let (symbol, address, result, owner) = (symbol.clone(), *address, result.clone(), owner.clone());
                if *action {
                    return Ok(Rc::new(Value::Io(Rc::new(move |e: &mut Engine| Ok(IoStep::Done(crate::ffi::invoke(e, &symbol, address, &[], &result, &owner, &[])?))))));
                }
                v = crate::ffi::invoke(self, &symbol, address, &[], &result, &owner, &[])?;
                continue;
            }
            let Value::Thunk(cell, _) = &*v else { return Ok(v) };
            if self.depth > STACK_LIMIT {
                return Err(runtime("call stack overflow").of(Fault::TooDeep).of_run());
            }
            if !self.failed.is_empty() {
                if let Some((_, error)) = self.failed.get(&(Rc::as_ptr(&v) as *const u8 as usize)) {
                    return Err(error.clone());
                }
            }
            let state = std::mem::replace(&mut *cell.borrow_mut(), Thunk::Busy);
            let computed = match state {
                Thunk::Done(x) => {
                    *cell.borrow_mut() = Thunk::Done(x.clone());
                    v = x;
                    continue;
                }
                // (A value that needs itself, x = x, never finishes: that is
                // its meaning, so it runs until interrupted.)
                Thunk::Busy => {
                    *cell.borrow_mut() = Thunk::Busy;
                    loop {
                        self.tick()?;
                    }
                }
                Thunk::Pending(e, env) => match {
                    let started = self.budget;
                    let exact = std::mem::replace(&mut self.exact, false);
                    let outer = self.checking.as_mut().map(|c| c.together.enter());
                    let r = self.eval(&e, &env).map(|x| (self.reference(&x), x));
                    self.exact = exact;
                    if let Some(outer) = outer {
                        self.left(outer, &e, &env, Some(&v), r.as_ref().map_or_else(Err, |(x, _)| x.as_ref()));
                    }
                    // (What a path of the check computes after a choice may
                    // come of it: the next path computes it afresh.)
                    // (And what it computes of an earlier input's values, whose
                    // run is over, the run after it does.)
                    if let Some(c) = &mut self.checking {
                        let held = !c.earlier.is_empty() && (c.earlier.contains(&Rc::as_ptr(&env)) || matches!(&r, Err(e) | Ok((Err(e), _)) if e.kind == Kind::Unknown));
                        if held || !c.path.is_empty() {
                            let same = matches!(&*v, Value::Thunk(_, Some(w)) if Rc::ptr_eq(&w.expr, &e) && w.env().is_some_and(|at| Rc::ptr_eq(&at, &env)));
                            let code = if same { None } else { Some((e.clone(), env.clone())) };
                            if held {
                                c.held.push((Rc::downgrade(&v), code.clone()));
                            }
                            if !c.path.is_empty() {
                                c.chosen.push((Rc::downgrade(&v), code));
                            }
                        }
                    }
                    (r, started)
                } {
                    (Ok((Ok(x), _)), _) => x,
                    // (One that is a value only the run knows stays that
                    // value, the same each time it is read: xs read twice is
                    // one list.)
                    (Ok((Err(error), x)), _) if error.kind == Kind::Unknown && error.typed.is_some() => {
                        *cell.borrow_mut() = Thunk::Done(x);
                        return Err(error);
                    }
                    (Err(error), _) if error.kind == Kind::Unknown && error.typed.is_some() => {
                        *cell.borrow_mut() = failed_thunk(&error);
                        return Err(error);
                    }
                    // (The value whose computing spent the check's budget is
                    // one only the run knows, of a type of its own.)
                    (Err(error), started) if spent(&error) && self.took_most(started) => {
                        let t = self.fresh_var();
                        let error = typed::unknown_of(t);
                        *cell.borrow_mut() = failed_thunk(&error);
                        return Err(error);
                    }
                    (Ok((Err(error), _)) | Err(error), _) => {
                        *cell.borrow_mut() = Thunk::Pending(e, env);
                        // (It fails the same each time it is read until an
                        // action or a statement runs: computed anew by each
                        // of the places that ask, a failure n calls deep
                        // would take 2^n of them. An interrupt is no failure
                        // of its own, and a check's budget is not either.)
                        if self.checking.is_none() && error.fault != Fault::Interrupted {
                            self.failed.insert(Rc::as_ptr(&v) as *const u8 as usize, (v.clone(), error.clone()));
                        }
                        return Err(error);
                    }
                },
                Thunk::Tail(t) => match self.listy_tail(&t) {
                    Ok(x) => x,
                    Err(error) => {
                        *cell.borrow_mut() = Thunk::Tail(t);
                        return Err(error);
                    }
                },
                state @ (Thunk::Deferred(_) | Thunk::Tree(..) | Thunk::Read(..) | Thunk::As(..)) => match {
                    // (A value computed once is no part of the look that asks
                    // for it: it is computed on the statement's budget, as
                    // reading it would, so a small budget running out cannot
                    // leave it failing for good.)
                    let lifted = self.checking.as_mut().filter(|c| !c.outer.is_empty()).map(|c| {
                        let held = (c.bounded, c.looking, c.outer[0]);
                        c.bounded = 0;
                        c.looking = false;
                        held
                    });
                    let inner = self.budget;
                    if let Some((_, _, outer)) = lifted {
                        self.budget = outer;
                    }
                    let r = self.turns(state);
                    if let (Some((bounded, looking, _)), Some(c)) = (lifted, &mut self.checking) {
                        c.bounded = bounded;
                        c.looking = looking;
                        c.outer[0] = self.budget;
                        self.budget = inner;
                    }
                    r
                } {
                    Ok(x) => x,
                    Err(error) => {
                        *cell.borrow_mut() = failed_thunk(&error);
                        return Err(error);
                    }
                },
            };
            *cell.borrow_mut() = Thunk::Done(computed.clone());
            return Ok(computed);
        }
    }

    // What a deferred value or a tree's comes to. One giving another is
    // followed here, so a loop in tail position (--sk) takes no more stack at
    // each turn; an undecided value is read as the last expression met, then
    // as the first, as eval reads one.
    fn turns(&mut self, mut state: Thunk) -> Result<V> {
        let mut waiting: Vec<V> = vec![];
        let (mut first, mut last) = (None, None);
        self.depth += 1;
        let mut r = loop {
            let next = match state {
                Thunk::Read(x, e, env) => {
                    if first.is_none() { first = Some((e, env)) } else { last = Some((e, env)) }
                    x
                }
                Thunk::Deferred(f) => match f(self) {
                    Ok(x) => x,
                    Err(error) => break Err(error),
                },
                Thunk::Tree(head, args, _) => match self.tree_step(head, *args) {
                    Ok(x) => x,
                    Err(error) => break Err(error),
                },
                Thunk::As(t, x) => match self.ascribe(&t, x) {
                    Ok(x) => x,
                    Err(error) => break Err(error),
                },
                _ => unreachable!("only these are followed"),
            };
            match &*next {
                Value::Thunk(cell, _) if matches!(&*cell.borrow(), Thunk::Deferred(_) | Thunk::Tree(..) | Thunk::Read(..) | Thunk::As(..)) => {
                    state = std::mem::replace(&mut *cell.borrow_mut(), Thunk::Busy);
                }
                _ => break self.reference(&next),
            }
            // (One nothing else holds is never read again.)
            if Rc::strong_count(&next) > 1 {
                waiting.push(next);
            }
        };
        self.depth -= 1;
        for (e, names) in [last, first].into_iter().flatten() {
            r = match r {
                Ok(x) if matches!(&*x, Value::Pending(_)) => match self.decided(x.clone(), &e, &names) {
                    // (Best effort: a description the tree's scope cannot
                    // give decides nothing.)
                    Err(e) if matches!(e.kind, Kind::Runtime | Kind::Type) => Ok(x),
                    r => r,
                },
                r => r,
            };
        }
        for w in waiting {
            if let Value::Thunk(cell, _) = &*w {
                *cell.borrow_mut() = match &r {
                    Ok(x) => Thunk::Done(x.clone()),
                    Err(error) => failed_thunk(error),
                };
            }
        }
        r
    }

    fn lookup(&self, name: &str, env: &Env) -> Result<V> {
        match env.get(name) {
            Some(v) => Ok(v),
            None => {
                let e = crate::error::unbound(name);
                Err(match near(name, env, |_| true) {
                    Some(hint) => e.hint(hint),
                    None => e,
                })
            }
        }
    }

    // An argument: held as written, computed when needed.
    fn argument(&mut self, a: &E, env: &Env) -> Result<V> {
        Ok(match &**a {
            Expr::Int(_) | Expr::Float(_) | Expr::Numeric(_) | Expr::Bool(_) | Expr::Str(_) | Expr::Char(_) => self.eval(a, env)?,
            // (A name passes the value it names: an item it names stays the item.)
            // (It keeps the term it was written as: debug (0 :: xs) shows
            // 0 :: xs.)
            Expr::Var(n) => match env.get(n) {
                Some(v) if matches!(&*v, Value::Thunk(..)) => Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Pending(a.clone(), env.clone())), Some(Written::new(a, &env, false, false)))),
                Some(v) => crate::value::known(v, a, env),
                None => thunk(a, env),
            },
            _ => match self.counted(a, env) {
                Some(n) => {
                    if self.checking.is_some() {
                        let mut names = vec![];
                        free_names(a, &mut names);
                        names.iter().filter_map(|n| env.get(n)).for_each(|v| _ = self.made(&v));
                    }
                    crate::value::known(int(n), a, env)
                }
                None => call_thunk(a, env),
            },
        })
    }
    // Arithmetic on whole numbers already computed, which costs less than the
    // thunk that would wait to do it, and which nothing can tell was done: it
    // neither fails nor runs on. So a loop's counter and sum (go (n - 1)
    // (acc + n)) hold numbers, not one thunk inside another.
    fn counted(&self, e: &E, env: &Env) -> Option<i64> {
        match &**e {
            Expr::Int(n) => n.to_i64(),
            Expr::Var(x) => {
                let mut v = env.get(x)?;
                loop {
                    let next = match &*v {
                        Value::Num(Numeric::Int(n), None) => return n.to_i64(),
                        Value::Thunk(cell, _) => match &*cell.borrow() {
                            Thunk::Done(x) => x.clone(),
                            _ => return None,
                        },
                        _ => return None,
                    };
                    v = next;
                }
            }
            Expr::Block { stmts, .. } => match stmts.as_slice() {
                [one] if matches!(&**one, Expr::Binop { .. }) => self.counted(one, env),
                _ => None,
            },
            Expr::Binop { op, l, r, reassociate: false } => {
                if !matches!(&**op, "+" | "-" | "*") {
                    return None;
                }
                // (With what the operator means here.)
                let mut f = env.get(op)?;
                while let Value::Thunk(cell, _) = &*f.clone() {
                    let Thunk::Done(g) = &*cell.borrow() else { return None };
                    f = g.clone();
                }
                let compute = self.counts(&f)?;
                compute(self.counted(l, env)?, self.counted(r, env)?)
            }
            _ => None,
        }
    }
    // The arithmetic a function is: the prelude's +, - or *, given no clauses
    // of a program's.
    fn counts(&self, f: &V) -> Option<fn(i64, i64) -> Option<i64>> {
        let Value::Native(Native { kind: NativeKind::Named(name), .. }, applied) = &**f else { return None };
        let compute = match &**name {
            "intrinsics.add" => i64::checked_add,
            "intrinsics.sub" => i64::checked_sub,
            "intrinsics.mul" => i64::checked_mul,
            _ => return None,
        };
        let own = applied.is_empty() && (self.attachments.is_empty() || !self.attachments.contains_key(&FnKey::Native(name.clone())));
        own.then_some(compute)
    }
    // One step of a tree applied to arguments (the last first): S, K and what
    // else needs no value as far as they go, then what is left, the run's.
    fn tree_step(&mut self, head: Part, mut args: Vec<Part>) -> Result<V> {
        use crate::sk::Tree;
        self.turn()?;
        let head = self.reduced(head, &mut args, &mut REDUCTIONS.clone());
        let (t, here) = match head {
            Part::Tree(t, here) => (t, here),
            Part::Value(f) if args.is_empty() => return Ok(f),
            Part::Value(f) => {
                let f = self.force(&f)?;
                // (Given as many as it takes at once, else one, as any call.)
                let takes = match &*f {
                    Value::Native(Native { kind: NativeKind::Tree(..), .. }, _) => return Ok(tree(Part::Value(f), args)),
                    Value::Native(n, applied) => n.arity - applied.len(),
                    Value::Clauses(cf, applied) => cf.arity - applied.len(),
                    _ => 1,
                };
                let mut left = REDUCTIONS;
                let given: Vec<V> = (0..takes.max(1).min(args.len())).map(|_| self.settled(args.pop().unwrap(), &mut left)).collect();
                // (Its code is no part of a look at its value, isType's.)
                let exact = std::mem::replace(&mut self.exact, false);
                let r = self.applied_to(&f, given);
                self.exact = exact;
                return Ok(if args.is_empty() { r? } else { tree(Part::Value(r?), args) });
            }
        };
        let arity = t.arity();
        if args.len() < arity {
            return Ok(Rc::new(Value::Native(Native { kind: NativeKind::Tree(t, here), arity }, args.into_iter().rev().map(part_value).collect())));
        }
        let given = |args: &mut Vec<Part>, n: usize| -> Vec<V> { args.split_off(args.len() - n).into_iter().rev().map(part_value).collect() };
        let r = match &*t {
            // (A name's value is the value it names.)
            Tree::Quote(code, _) if matches!(&**code, Expr::Var(_)) => part_value(args.pop().unwrap()),
            Tree::Quote(code, names) => quoted(code, names, given(&mut args, arity), &here),
            Tree::Elaborate(code, names) => {
                let of = given(&mut args, arity - 1);
                let x = part_value(args.pop().unwrap());
                elaborated(x, code, &bound(names, of, &here))
            }
            Tree::Run(f) => {
                let given = given(&mut args, arity);
                self.run_given(f, given, &here)?
            }
            _ => return Ok(tree(Part::Tree(t, here), args)),
        };
        Ok(if args.is_empty() { r } else { tree(Part::Value(r), args) })
    }
    fn applied_to(&mut self, f: &V, args: Vec<V>) -> Result<V> {
        let takes = match &**f {
            Value::Native(n, applied) => applied.len() + args.len() == n.arity,
            Value::Clauses(cf, applied) => applied.len() + args.len() == cf.arity,
            _ => false,
        };
        if !takes {
            return args.into_iter().try_fold(f.clone(), |f, x| self.apply_value(&f, x));
        }
        let (Value::Native(_, applied) | Value::Clauses(_, applied)) = &**f else { unreachable!() };
        let args = if applied.is_empty() { args } else { applied.iter().cloned().chain(args).collect() };
        match self.complete(f, args)? {
            Step::Val(v) => Ok(v),
            Step::Tail(e, env) => self.eval(&e, &env),
        }
    }
    // What is applied, and to what (the last first), once S and K have gone as
    // far as they do in the steps left: what they did stays done.
    fn reduced(&self, mut head: Part, args: &mut Vec<Part>, left: &mut usize) -> Part {
        use crate::sk::Tree;
        loop {
            head = match &head {
                Part::Tree(t, here) => match &**t {
                    Tree::App(f, a) => {
                        args.push(Part::Tree(a.clone(), here.clone()));
                        Part::Tree(f.clone(), here.clone())
                    }
                    Tree::Leaf(e) => Part::Value(literal_value(e).unwrap_or_else(|| thunk(e, here))),
                    Tree::Name(n) => unreachable!("{n} is bound"),
                    Tree::S | Tree::K if args.len() < t.arity() || *left == 0 => return head,
                    // S f g x is f x (g x), and K x y is x.
                    Tree::S => {
                        *left -= 1;
                        let (f, g, x) = (args.pop().unwrap(), args.pop().unwrap(), read_twice(args.pop().unwrap()));
                        args.push(given_to(g, &x));
                        args.push(x);
                        f
                    }
                    Tree::K => {
                        *left -= 1;
                        let k = args.pop().unwrap();
                        args.pop();
                        k
                    }
                    Tree::Elaborate(..) | Tree::Quote(..) | Tree::Run(_) => return head,
                },
                Part::Value(v) => match &**v {
                    Value::Native(Native { kind: NativeKind::Tree(t, here), .. }, applied) => {
                        args.extend(applied.iter().rev().cloned().map(Part::Value));
                        Part::Tree(t.clone(), here.clone())
                    }
                    Value::Thunk(cell, _) if *left > 0 => {
                        let mut state = cell.borrow_mut();
                        match &mut *state {
                            Thunk::Done(x) => Part::Value(x.clone()),
                            Thunk::Tree(..) => {
                                *left -= 1;
                                let Thunk::Tree(f, mut of, settled) = std::mem::replace(&mut *state, Thunk::Busy) else { unreachable!() };
                                drop(state);
                                // (One nothing else holds goes on from here;
                                // what others read too is reduced once, and
                                // only a function given fewer arguments than it
                                // takes is applied from there.)
                                if Rc::strong_count(v) == 1 {
                                    args.append(&mut of);
                                    f
                                } else {
                                    let f = self.reduced(f, &mut of, left);
                                    let partial = matches!(&f, Part::Tree(t, _) if of.len() < t.arity());
                                    let next = partial.then(|| {
                                        args.extend(of.iter().cloned());
                                        f.clone()
                                    });
                                    let end = matches!(&f, Part::Value(_)) && of.is_empty();
                                    *cell.borrow_mut() = Thunk::Tree(f, of, settled);
                                    match next {
                                        Some(f) => f,
                                        None if end => {
                                            let Thunk::Tree(f, ..) = std::mem::replace(&mut *cell.borrow_mut(), Thunk::Busy) else { unreachable!() };
                                            let x = part_value(f);
                                            *cell.borrow_mut() = Thunk::Done(x.clone());
                                            Part::Value(x)
                                        }
                                        None => return head,
                                    }
                                }
                            }
                            _ => {
                                drop(state);
                                return head;
                            }
                        }
                    }
                    _ => return head,
                },
            };
        }
    }
    // A call's argument, reduced before the call as far as S, K, and
    // arithmetic on whole numbers already computed go: a loop's next turn
    // holds what it needs, not what the turns before it held.
    fn settled(&self, x: Part, left: &mut usize) -> V {
        use crate::sk::Tree;
        let mut v = part_value(x);
        loop {
            let Value::Thunk(cell, None) = &*v else { return v };
            let next = match &*cell.borrow() {
                Thunk::Done(x) => Some(x.clone()),
                Thunk::Tree(_, _, false) if *left > 0 => None,
                _ => return v.clone(),
            };
            if let Some(x) = next {
                v = x;
                continue;
            }
            let Thunk::Tree(head, mut args, _) = cell.replace(Thunk::Busy) else { unreachable!() };
            let head = self.reduced(head, &mut args, left);
            let whole = match &head {
                Part::Tree(t, here) if args.len() == t.arity() => match &**t {
                    Tree::Elaborate(code, names) => {
                        let of = args.split_off(1).into_iter().rev().map(|x| self.settled(x, left)).collect();
                        let x = self.settled(args.pop().unwrap(), left);
                        Some(elaborated(x, code, &bound(names, of, here)))
                    }
                    Tree::Quote(code, names) => Some(quoted(code, names, args.drain(..).rev().map(|x| self.settled(x, left)).collect(), here)),
                    _ => None,
                },
                Part::Value(x) if args.is_empty() => Some(x.clone()),
                Part::Value(f) => self.arithmetic(f, &args, left).map(int),
                _ => None,
            };
            let state = match whole {
                Some(x) => Thunk::Done(x),
                None => {
                    if !matches!(&head, Part::Tree(t, _) if matches!(&**t, Tree::Run(_))) {
                        for x in args.iter_mut() {
                            if let Part::Value(v) = x {
                                *x = Part::Value(self.settled(Part::Value(v.clone()), left));
                            }
                        }
                    }
                    Thunk::Tree(head, args, *left > 0)
                }
            };
            cell.replace(state);
        }
    }
    // Arithmetic on whole numbers already computed: its operator as a leaf
    // names it, or already given its first operand there.
    fn arithmetic(&self, f: &V, args: &[Part], left: &mut usize) -> Option<i64> {
        let Value::Thunk(cell, _) = &**f else { return None };
        let state = cell.borrow();
        let Thunk::Pending(e, env) = &*state else { return None };
        let operator = |e: &E| {
            let Expr::Var(op) = &**e else { return None };
            let mut f = env.get(op)?;
            while let Value::Thunk(cell, _) = &*f.clone() {
                let Thunk::Done(g) = &*cell.borrow() else { return None };
                f = g.clone();
            }
            self.counts(&f)
        };
        match (&**e, args) {
            (Expr::Var(_), [r, l]) => {
                let compute = operator(e)?;
                compute(self.whole(l, left)?, self.whole(r, left)?)
            }
            (Expr::App { f, a, ascribed: false, types: false, .. }, [r]) => {
                let compute = operator(f)?;
                compute(self.counted(a, env)?, self.whole(r, left)?)
            }
            _ => None,
        }
    }
    fn whole(&self, x: &Part, left: &mut usize) -> Option<i64> {
        let mut v = self.settled(x.clone(), left);
        let mut named = false;
        loop {
            let next = match &*v {
                Value::Num(Numeric::Int(n), None) => return n.to_i64(),
                Value::Thunk(cell, _) => match &*cell.borrow() {
                    Thunk::Done(x) => x.clone(),
                    // (A name's is what it is already: a program's own
                    // definition is computed where it is read.)
                    Thunk::Pending(e, env) => match &**e {
                        Expr::Var(n) if !named => {
                            named = true;
                            env.get(n)?
                        }
                        Expr::Var(_) => return None,
                        _ => return self.counted(e, env),
                    },
                    _ => return None,
                },
                _ => return None,
            };
            v = next;
        }
    }


    // Work nested in what asked for it, which the stack bounds.
    pub fn nested<T>(&mut self, work: impl FnOnce(&mut Engine) -> Result<T>) -> Result<T> {
        if self.depth > STACK_LIMIT {
            return Err(runtime("call stack overflow").of(Fault::TooDeep).of_run());
        }
        self.depth += 1;
        let r = work(self);
        self.depth -= 1;
        r
    }
    pub fn eval(&mut self, e: &E, env: &Env) -> Result<V> {
        self.depth += 1;
        if self.depth > STACK_LIMIT {
            self.depth -= 1;
            return Err(runtime("call stack overflow").of(Fault::TooDeep).of_run());
        }
        let mut tail = Tail::default();
        let mut at = e.clone();
        // (A failure is where the loop had come to, a called function's body.)
        let mut r = self.eval_loop(&mut at, env.clone(), &mut tail).map_err(|error| placed(error, &at));
        if let Some((s, scope)) = &tail.last {
            // (A block's value as it is: a Mutable cell stays the cell.)
            r = r.and_then(|v| self.reference(&v));
            r = self.read_in(r, s, scope);
            for (t, at) in tail.results.iter().rev() {
                r = r.and_then(|v| self.ascribe(t, v)).map_err(|error| placed(error, at));
            }
        }
        self.depth -= 1;
        self.read_in(r, e, env)
    }
    // An expression whose value is applied, or a field of it read: a value
    // only the run knows is one, so what it gives is not taken for it
    // ((head rs).a, for rs a List Record, is no Record).
    fn applied(&mut self, e: &E, env: &Env) -> Result<V> {
        match self.eval(e, env) {
            Err(error) if error.kind == Kind::Unknown && error.typed.is_some() => Ok(deferred(move |_| Err(error))),
            r => r,
        }
    }
    // (The innermost expression the program wrote places a failure. An
    // undecided value from code inferred to be in a monad is in that
    // monad: c ? return x : Err e is a Result.)
    fn read_in(&mut self, r: Result<V>, e: &E, env: &Env) -> Result<V> {
        match r.map_err(|error| placed(error, e)) {
            Ok(v) if matches!(&*v, Value::Pending(_)) => self.decided(v, e, env),
            r => r,
        }
    }
    // The head of an expression's inferred type, kept by its code while the
    // names it reads hold the same values, or plain ones of the same type: a
    // loop's when (n == 9) (print n) is inferred once, not at each turn.
    fn inferred_head(&mut self, e: &E, env: &Env) -> Option<Rc<str>> {
        let site = Rc::as_ptr(e) as *const u8 as usize;
        if let Some((_, reads, head)) = self.heads.get(&site) {
            if reads.iter().all(|(n, v)| match (env.get(n), v) {
                (Some(x), Some(v)) => same_typed(&x, v),
                (x, v) => x.is_none() && v.is_none(),
            }) {
                return head.clone();
            }
        }
        let head = crate::describe::expr_head(self, e, env);
        let mut names = vec![];
        names_read(e, &mut names);
        // (One it binds itself is bound nowhere here.)
        let reads: Vec<_> = names.into_iter().map(|n| { let v = env.get(&n); (n, v) }).collect();
        // (No head yet, for a value whose code tells nothing until it is
        // computed, may be one later.)
        let later = |v: &V| matches!(&**v, Value::Thunk(cell, _) if matches!(&*cell.borrow(), Thunk::Deferred(_) | Thunk::Tree(..) | Thunk::Busy));
        if head.is_none() && reads.iter().any(|(_, v)| v.as_ref().is_some_and(later)) {
            return None;
        }
        if self.heads.len() >= 1024 {
            self.heads.clear();
        }
        self.heads.insert(site, (e.clone(), reads, head.clone()));
        head
    }
    // An undecided value made in the monad its expression is inferred to be
    // in, where that is one with instances (or IO or a list); else as it is.
    fn decided(&mut self, v: V, e: &E, env: &Env) -> Result<V> {
        if matches!(&*v, Value::Pending(p) if matches!(&**p, Pending::Call(..))) {
            return Ok(v);
        }
        let Some(head) = self.inferred_head(e, env) else { return Ok(v) };
        let known = matches!(&*head, "IO" | "List") || {
            let fns: Vec<V> = ["return", "throw"].iter().flat_map(|m| self.instances.get(m).cloned().unwrap_or_default()).collect();
            let mut found = false;
            for f in &fns {
                if self.instance_head(f)?.as_deref() == Some(&*head) {
                    found = true;
                    break;
                }
            }
            found
        };
        if known { self.realize(&v, &head) } else { Ok(v) }
    }

    // Whether two types are written alike: one name given the same types.
    fn same_type(&mut self, a: &V, b: &V) -> Result<bool> {
        let (a, b) = (self.force(a)?, self.force(b)?);
        Ok(Rc::ptr_eq(&a, &b) || match (&*a, &*b) {
            (Value::Type(x), Value::Type(y)) => {
                let family = match (&x.family, &y.family) {
                    (Some(f), Some(g)) => Family::same(f, g),
                    (None, None) => x.choices.is_empty() && y.choices.is_empty(),
                    _ => false,
                };
                let same = family && x.name == y.name && x.refine.is_none() && y.refine.is_none() && x.arguments.len() == y.arguments.len();
                let mut pairs = x.arguments.iter().zip(&y.arguments);
                same && pairs.try_fold(true, |same, (p, q)| Ok(same && self.same_type(p, q)?))?
            }
            (Value::Num(Numeric::Int(m), _), Value::Num(Numeric::Int(n), _)) => m == n,
            _ => false,
        })
    }

    fn eval_loop(&mut self, at: &mut E, mut env: Env, tail: &mut Tail) -> Result<V> {
        let mut e = at.clone();
        'run: loop {
            if !Rc::ptr_eq(at, &e) {
                *at = e.clone();
            }
            self.turn()?;
            let step = match &*e {
                Expr::Int(_) | Expr::Float(_) | Expr::Numeric(_) | Expr::Bool(_) | Expr::Str(_) | Expr::Char(_) => return Ok(literal_value(&e).unwrap()),
                Expr::Placeholder => {
                    return Err(runtime("_ stands for nothing here: it is data as a definition's body, any as a type's argument, any value in a pattern").hint("code still to write is fail \"todo\""))
                }
                Expr::Var(n) => Step::Val(self.lookup(n, &env)?),
                Expr::Binop { op, l, r, reassociate } => {
                    if let (false, Some(v)) = (*reassociate, self.direct(op, l, r, &env)?) {
                        return Ok(v);
                    }
                    if *reassociate {
                        let fixities = self.fixities.clone();
                        let regrouped = parser::reassociate(&e, &|o: &str| -> Fixity {
                            fixities.get(o).or_else(|| parser::prelude_fixities().get(o)).copied().unwrap_or(parser::DEFAULT_FIXITY)
                        })?;
                        let Expr::Binop { op, l, r, .. } = &*regrouped else { e = regrouped; continue };
                        self.one_type(op, l, r, &env)?;
                        self.call2(op, l, r, &env)?
                    } else {
                        self.one_type(op, l, r, &env)?;
                        self.call2(op, l, r, &env)?
                    }
                }
                Expr::Pipe { x, f } => self.call2("$", f, x, &env)?,
                Expr::Unop { op, e: x } => {
                    let f = self.lookup(if *op == UnOp::Not { "not" } else { "negate" }, &env)?;
                    let a = self.argument(x, &env)?;
                    self.apply(&f, a)?
                }
                Expr::Ternary { cond, then, els } => {
                    let truthy = self.lookup("truthy", &env)?;
                    let t = if self.own_native(&truthy).is_some_and(|name| &*name == "intrinsics.truthy") {
                        let c = self.operand(cond, &env)?;
                        self.truthy(&c).map(boolean)
                    } else {
                        let c = self.argument(cond, &env)?;
                        self.apply_value(&truthy, c).and_then(|t| self.force(&t))
                    };
                    // (A static run that cannot decide a condition cannot
                    // establish the types that follow from it.)
                    let t = match t {
                        // (One it cannot know is taken both ways; past the
                        // ways it takes, the conditional is not known, of no
                        // type the condition's tells.)
                        Err(mut e) if e.kind == Kind::Unknown => match self.decide_truth(&e, Some((Rc::as_ptr(cond) as usize, code_site(cond, Some(env.clone()), 3)))) {
                            Some(truth) => boolean(truth),
                            None => {
                                e.typed = None;
                                return Err(e);
                            }
                        },
                        other => other?,
                    };
                    match self.chosen(&t, &env)? {
                        Some(holds) => Step::Tail(if holds { then } else { els }.clone(), env.clone()),
                        None => self.apply(&t, handlers(thunk(then, &env), thunk(els, &env)))?,
                    }
                }
                // (| and & written where a type goes join types: [Int] |
                // [Int,Int] there is a union, elsewhere the greater list.)
                Expr::App { f, a, types: true, .. } => {
                    let head = self.applied(f, &env)?;
                    let arg = self.argument(a, &env)?;
                    let was = std::mem::replace(&mut self.type_operands, true);
                    let r = self.apply(&head, arg);
                    self.type_operands = was;
                    r?
                }
                Expr::App { f, a, ascribed, .. } => {
                    let head = self.applied(f, &env)?;
                    // (A result's type waits for the call it ends in, once
                    // for calls that each give it: a loop f : Int -> Int
                    // calling itself last nests none.)
                    if *ascribed && self.checking.is_none() {
                        let t = self.force(&head)?;
                        if matches!(&*t, Value::Type(ty) if &*ty.name != "->") {
                            let given = match tail.results.last() {
                                Some((u, _)) => self.same_type(u, &t)?,
                                None => false,
                            };
                            if !given {
                                tail.results.push((t, e.clone()));
                            }
                            let s = a.clone();
                            tail.last = Some((s.clone(), env.clone()));
                            e = s;
                            continue;
                        }
                    }
                    // (_ given to a type, or a constructor, is any: List _.)
                    let takes_types = matches!(&**a, Expr::Placeholder) && {
                        let h = self.force(&head)?;
                        matches!(&*h, Value::Type(_) | Value::Native(Native { kind: NativeKind::Constructor { .. }, .. }, _))
                    };
                    let arg = if takes_types { type_named("_") } else { self.argument(a, &env)? };
                    if *ascribed {
                        // (What a static run computes for Dynamic is the run's
                        // to judge: its failure there is not known before it.)
                        // (It is not computed: a value of type Dynamic, whose
                        // names [..] still reads, scope being known before the
                        // run.)
                        let dynamic = self.checking.is_some() && matches!(&*self.force(&head)?, Value::Type(t) if &*t.name == "Dynamic" && t.family.is_none());
                        if dynamic {
                            let real = deferred(move |e: &mut Engine| match e.ascribe(&head, arg) {
                                Ok(v) => match e.force(&v) {
                                    Ok(_) => Ok(v),
                                    Err(failure) if failure.kind == Kind::Runtime => Err(e.unknown()),
                                    Err(failure) => Err(failure),
                                },
                                Err(failure) if failure.kind == Kind::Runtime => Err(e.unknown()),
                                Err(failure) => Err(failure),
                            });
                            return Ok(self.skipped(real));
                        }
                        Step::Val(self.ascribe(&head, arg)?)
                    } else {
                        self.apply(&head, arg)?
                    }
                }
                Expr::Lambda { params, body } => {
                    return Ok(Rc::new(Value::Closure { params: params.clone().into(), at: 0, body: body.clone(), env: env.clone(), applied: vec![] }))
                }
                Expr::PatternLambda { params, body, guard } => {
                    let clause = Clause { params: params.clone(), body: body.clone(), guard: guard.clone() };
                    return Ok(Rc::new(Value::Clauses(Rc::new(ClauseFn { name: "<lambda>".into(), clauses: vec![clause], arity: params.len(), env: env.clone(), fallback: None, shape: Default::default() }), vec![])));
                }
                Expr::List { v, .. } => {
                    if v.iter().any(|x| item_binds(x) || matches!(&**x, Expr::PatDef { eager: true, .. })) {
                        let made = self.code_list(v, &env)?;
                        return Ok(self.literal(&e, made));
                    }
                    // (A written list is its expansion, a :: b :: [], read
                    // through the :: bound here: a program's own makes its own.)
                    if !v.is_empty() && !self.prelude_cons(&env)? {
                        e = v.iter().rev().fold(rc(Expr::List { v: vec![], types: false }), |tail, x| binop("::", x.clone(), tail));
                        continue;
                    }
                    let mut l = nil();
                    for x in v.iter().rev() {
                        l = cons(item(x, &env), l);
                    }
                    return Ok(self.literal(&e, l));
                }
                Expr::Range { lo, second, hi } => {
                    let name = match (second.is_some(), hi.is_some()) {
                        (false, false) => "enumFrom",
                        (true, false) => "enumFromThen",
                        (false, true) => "enumFromTo",
                        (true, true) => "enumFromThenTo",
                    };
                    let mut f = self.lookup(name, &env)?;
                    for x in [Some(lo), second.as_ref(), hi.as_ref()].into_iter().flatten() {
                        let a = self.argument(x, &env)?;
                        f = self.apply_value(&f, a)?;
                    }
                    return Ok(f);
                }
                Expr::Record { v, items, declared } => {
                    if items.is_some() || declared.is_some() || v.iter().any(|(k, _)| &**k == "_") {
                        let made = self.record_block(v, items.as_deref(), declared.as_deref(), &env)?;
                        return Ok(self.literal(&e, made));
                    }
                    let mut fields = vec![];
                    for (k, x) in v {
                        fields.push((k.clone(), self.argument(x, &env)?));
                    }
                    let keys = fields.iter().map(|(k, _)| k.clone()).collect();
                    let r = Rc::new(Value::Record(fields));
                    self.mark_bound(&r, keys);
                    return Ok(self.literal(&e, r));
                }
                Expr::RecordAccess { rec, field, argument, scoped } => {
                    if *scoped {
                        let block = rc(Expr::Block { stmts: vec![opening(rec.clone()), argument.clone().unwrap()], style: '{' });
                        e = block;
                        continue;
                    }
                    let r = self.applied(rec, &env)?;
                    self.apply(&r, string(field))?
                }
                Expr::Pluck { rec, entries, quoted, .. } => {
                    if !quoted {
                        let r = self.applied(rec, &env)?;
                        let r = self.force(&r)?;
                        if self.is_list(&r)? {
                            return Err(runtime("a list has no fields").hint(LIST_FIELDS));
                        }
                        return err("record selection expects literal field names");
                    }
                    let r = self.applied(rec, &env)?;
                    let all_keys = entries.iter().all(|x| matches!(x, Entry::Key(_)));
                    if all_keys {
                        let mut items = vec![];
                        for x in entries {
                            if let Entry::Key(k) = x {
                                items.push(self.apply_value(&r, string(k))?);
                            }
                        }
                        return Ok(list_of(items));
                    }
                    let mut fields = vec![];
                    for x in entries {
                        if let Entry::Renamed(key, name) = x {
                            fields.push((Rc::<str>::from(name.as_str()), self.apply_value(&r, string(key))?));
                        }
                    }
                    return Ok(Rc::new(Value::Record(fields)));
                }
                Expr::Block { stmts, .. } => {
                    if let Some(done) = self.do_expansion(&e) {
                        e = done;
                        continue;
                    }
                    if stmts.is_empty() {
                        return Ok(nil());
                    }
                    if stmts.len() == 1 && !binds(&stmts[0]) {
                        let s = stmts[0].clone();
                        tail.last = Some((s.clone(), env.clone()));
                        e = s;
                        continue;
                    }
                    let mut child = scope(Some(&env), false);
                    let mut result = None;
                    for (n, s) in stmts.iter().enumerate() {
                        let last = n == stmts.len() - 1;
                        if last && !binds(s) && self.checking.is_none() {
                            let s = s.clone();
                            tail.last = Some((s.clone(), child.clone()));
                            e = s;
                            env = child;
                            continue 'run;
                        }
                        if last && !binds(s) {
                            // (The values bound are typed whatever the last
                            // statement's is: one only the run knows too.)
                            let v = self.eval(s, &child).and_then(|v| self.reference(&v));
                            if v.is_err() {
                                self.check_unforced(&child, &env)?;
                            }
                            result = Some(v?);
                            break;
                        }
                        // (A definition last gives what it binds, as code's
                        // item does: { x = 1 } is ["x", 1].)
                        if last && matches!(&**s, Expr::StmDef { .. } | Expr::PatDef { eager: false, .. }) {
                            let mut after = scope(Some(&child), false);
                            self.run_statement(s, &mut after)?;
                            let names: Vec<(Rc<str>, V)> = self.bound_since(&after, &child).into_iter().filter(|(n, _)| &**n != "_").collect();
                            result = Some(match names.as_slice() {
                                [(n, v)] => list_of(vec![string(n), v.clone()]),
                                _ => list_of(names.iter().map(|(n, v)| list_of(vec![string(n), v.clone()])).collect()),
                            });
                            break;
                        }
                        self.run_statement(s, &mut child)?;
                    }
                    self.check_unforced(&child, &env)?;
                    return Ok(result.unwrap_or_else(nil));
                }
                Expr::StmDef { .. } | Expr::TypeDef(_) => return err("internal error: a definition used as an expression"),
                Expr::PatDef { pattern, value, eager, update } => {
                    let mut child = env.clone();
                    return self.pattern_binding(pattern, value, *eager, &mut child, update.as_ref());
                }
                Expr::SetItem { rec, index, value } => {
                    let (r, k) = (self.eval(rec, &env)?, self.argument(index, &env)?);
                    let v = thunk(value, &env);
                    return self.assign(&r, &k, v);
                }
                Expr::SetFields { rec, entries, value, path, aliases } => {
                    let merge = entries.len() == 1 && entries[0] == "_";
                    let path = path.clone().unwrap_or_default();
                    if merge && path.is_empty() {
                        let r = self.applied(rec, &env)?;
                        let r = self.force(&r)?;
                        let spread = match &**value {
                            Expr::List { v, .. } if v.len() == 1 => self.eval(&v[0], &env)?,
                            _ => self.eval(value, &env)?,
                        };
                        let spread = self.force(&spread)?;
                        let (Value::Record(base), Value::Record(more)) = (&*r, &*spread) else { return err("record flattening expects a record") };
                        let mut out = base.clone();
                        for (k, x) in more.clone() {
                            match out.iter_mut().find(|(f, _)| *f == k) {
                                Some(f) => f.1 = x.clone(),
                                None => {
                                    self.new_field(&r, &k)?;
                                    out.push((k.clone(), x.clone()))
                                }
                            }
                        }
                        return Ok(Rc::new(Value::Record(out)));
                    }
                    // (The path is read now: obj.missing.x = 1 fails here.)
                    let mut cur = self.eval(rec, &env)?;
                    for k in &path {
                        let x = self.force(&cur)?;
                        let Value::Record(fields) = &*x else { break };
                        match fields.iter().rev().find(|(n, _)| **n == **k) {
                            Some((_, f)) => cur = f.clone(),
                            None => return Err(self.no_field(k)),
                        }
                    }
                    e = self.update_expansion(&e, rec, entries, value, &path, aliases.as_deref(), merge);
                    continue;
                }
            };
            match step {
                // (A call's argument given back, and held nowhere else, is
                // what the call runs last: seq x (loop y), and f y of f x = x.)
                Step::Val(v) => {
                    drop(env);
                    let last = match &*v {
                        Value::Thunk(cell, Some(w)) if w.call && Rc::strong_count(&v) == 1 && Rc::weak_count(&v) == 0 => matches!(&*cell.borrow(), Thunk::Pending(..)),
                        _ => false,
                    };
                    let (true, Value::Thunk(cell, _)) = (last, &*v) else { return Ok(v) };
                    let Thunk::Pending(body, scope) = cell.replace(Thunk::Busy) else { unreachable!() };
                    e = body;
                    env = scope;
                }
                Step::Tail(body, scope) => {
                    e = body;
                    env = scope;
                }
            }
        }
    }

    // A block's statement that binds (or runs, in a do-block's expansion).
    fn run_statement(&mut self, s: &E, env: &mut Env) -> Result<()> {
        match &**s {
            // (A field declared with type _ holds any: [x : _].)
            Expr::StmDef { name, clauses, declared: true } if matches!(&*clauses[0].body, Expr::Placeholder) => {
                self.bind_names(env, vec![(name.clone(), type_named("_"))]);
            }
            Expr::StmDef { name, clauses, .. } => {
                self.eval_def(name, clauses, env)?;
            }
            Expr::TypeDef(def) => {
                self.declare(def, env)?;
            }
            Expr::PatDef { pattern, value, eager, update } => {
                self.pattern_binding(pattern, value, *eager, env, update.as_ref())?;
            }
            _ => {
                if let Some(opened) = is_use(s) {
                    return self.open(opened, env);
                }
                let here = env.clone();
                let v = self.eval(s, &here)?;
                self.force(&v)?;
            }
        }
        Ok(())
    }

    // A written record is a block of its items, its fields the names they
    // bind, each where first bound and its newest value.
    fn record_block(&mut self, fields: &[(Rc<str>, E)], items: Option<&[E]>, declared: Option<&[Rc<str>]>, env: &Env) -> Result<V> {
        // (A field declared with only its type is a slot, x : Float; one
        // ascribed a value, x : Int = 1, and any other is bound.)
        let mut slots: Vec<Rc<str>> = declared.unwrap_or_default().iter().filter(|k| !fields.iter().any(|(f, x)| f == *k && matches!(&**x, Expr::App { ascribed: true, .. }))).cloned().collect();
        let Some(items) = items else {
            // (Fields an expansion made: each in scope for those after it.)
            let mut out: Vec<(Rc<str>, V)> = vec![];
            let mut here = scope(Some(env), false);
            for (k, x) in fields {
                if &**k == "_" {
                    let spread = self.eval(x, &here)?;
                    let spread = self.force(&spread)?;
                    let Value::Record(fs) = &*spread else { return err("[..] opens a record") };
                    let bound = self.bound_keys(&spread);
                    for (name, v) in fs {
                        // (A key given again keeps its place, its value the later.)
                        match out.iter_mut().find(|(n, _)| n == name) {
                            Some(f) => f.1 = v.clone(),
                            None => out.push((name.clone(), v.clone())),
                        }
                        slots.retain(|n| n != name);
                        if !bound.contains(name) {
                            slots.push(name.clone());
                        }
                        here = scope(Some(&here), false);
                        here.set(name, v.clone());
                    }
                    continue;
                }
                let v = if literal(x) { self.eval(x, &here)? } else { thunk(x, &here) };
                match out.iter_mut().find(|(n, _)| n == k) {
                    Some(f) => f.1 = v.clone(),
                    None => out.push((k.clone(), v.clone())),
                }
                here = scope(Some(&here), false);
                here.set(k, v);
            }
            let keys = out.iter().map(|(k, _)| k.clone()).filter(|k| !slots.contains(k)).collect();
            let r = Rc::new(Value::Record(out));
            self.mark_bound(&r, keys);
            return Ok(r);
        };
        let outer = env.clone();
        let mut here = scope(Some(env), false);
        let mut order: Vec<Rc<str>> = vec![];
        for item in items {
            // (A spread record's slots stay slots: [[..] = [x : Int], y = 1].)
            if let Some(opened) = is_use(item) {
                let spread = self.eval(opened, &here)?;
                let spread = self.force(&spread)?;
                if let Value::Record(fs) = &*spread {
                    let bound = self.bound_keys(&spread);
                    for (name, _) in fs {
                        if !bound.contains(name) && !slots.contains(name) {
                            slots.push(name.clone());
                        }
                    }
                }
            }
            self.run_statement(item, &mut here)?;
            let mut chain = vec![];
            let mut s = Some(here.clone());
            while let Some(sc) = s {
                if Rc::ptr_eq(&sc, &outer) {
                    break;
                }
                chain.push(sc.clone());
                s = sc.parent.clone();
            }
            for sc in chain.iter().rev() {
                for name in sc.order().iter() {
                    if !order.contains(name) {
                        order.push(name.clone());
                    }
                }
            }
        }
        let fields: Vec<(Rc<str>, V)> = order.into_iter().filter_map(|n| here.get(&n).map(|v| (n, v))).collect();
        let keys = fields.iter().map(|(k, _)| k.clone()).filter(|k| !slots.contains(k)).collect();
        let record = Rc::new(Value::Record(fields));
        self.mark_bound(&record, keys);
        // (Records no longer held are dropped as the table grows.)
        if self.record_code.len() >= self.record_code_kept {
            self.record_code.retain(|_, (r, _, _)| r.strong_count() > 0);
            self.record_code_kept = 2 * self.record_code.len().max(32);
        }
        self.record_code.insert(Rc::as_ptr(&record) as *const u8 as usize, (Rc::downgrade(&record), items.to_vec(), outer));
        Ok(record)
    }
    // A list with each item converted to a type as it is read; a tail already
    // converted to the list's type kept as it is.
    fn converted_list(&mut self, element: V, xs: V, list_type: V) -> V {
        deferred(move |e| {
            let given = e.force(&xs)?;
            let key = Rc::as_ptr(&given) as *const u8 as usize;
            let done = e.converted.get(&key).filter(|(held, _)| held.upgrade().is_some_and(|h| Rc::ptr_eq(&h, &given))).map(|(_, t)| t.clone());
            if let Some(t) = done {
                if e.equal(&t, &list_type)? {
                    return Ok(given);
                }
            }
            let Some((h, t)) = e.cell(&given)? else { return Ok(nil()) };
            let el = element.clone();
            let head = deferred(move |e| e.conform(&el, h.clone()));
            let tail = e.converted_list(element.clone(), t, list_type.clone());
            let out = cons(head, tail);
            if e.converted.len() >= e.converted_kept {
                e.converted.retain(|_, (r, _)| r.strong_count() > 0);
                e.converted_kept = 2 * e.converted.len().max(32);
            }
            e.converted.insert(Rc::as_ptr(&out) as *const u8 as usize, (Rc::downgrade(&out), list_type.clone()));
            Ok(out)
        })
    }
    // Marks which of a record's fields are bound to their value (see bound_fields).
    pub fn mark_bound(&mut self, r: &V, keys: Vec<Rc<str>>) {
        if keys.is_empty() {
            return;
        }
        if self.bound_fields.len() >= self.bound_fields_kept {
            self.bound_fields.retain(|_, (r, _)| r.strong_count() > 0);
            self.bound_fields_kept = 2 * self.bound_fields.len().max(32);
        }
        self.bound_fields.insert(Rc::as_ptr(r) as *const u8 as usize, (Rc::downgrade(r), Rc::new(keys)));
    }
    // The fields of a record bound to their value.
    pub fn bound_keys(&self, r: &V) -> Vec<Rc<str>> {
        let key = Rc::as_ptr(r) as *const u8 as usize;
        match self.bound_fields.get(&key) {
            Some((held, keys)) if held.upgrade().is_some_and(|h| Rc::ptr_eq(&h, r)) => (**keys).clone(),
            _ => vec![],
        }
    }
    pub fn is_bound(&self, r: &V, field: &str) -> bool {
        self.bound_keys(r).iter().any(|k| &**k == field)
    }
    // A record's field that is a slot, holding a type it was not bound to,
    // shows as its declaration (x : Float); a record whose fields are all
    // slots is a type too.
    pub fn slot_field(&mut self, record: &V, key: &str, field: &V, depth: usize) -> Result<bool> {
        if self.is_bound(record, key) {
            return Ok(false);
        }
        let v = self.force(field)?;
        Ok(match &*v {
            Value::Type(_) => true,
            Value::Record(fields) if !fields.is_empty() && depth < 8 => {
                for (k, x) in fields.clone() {
                    if !self.slot_field(&v, &k, &x, depth + 1)? {
                        return Ok(false);
                    }
                }
                true
            }
            _ => false,
        })
    }
    // A list named String where it is read: the String it is (an empty one
    // the empty String).
    pub fn named_string(&mut self, xs: V) -> V {
        deferred(move |e| {
            let x = e.force(&xs)?;
            Ok(match &*x {
                Value::Nil => string(""),
                Value::Cons(..) => {
                    if e.strings.len() > 4096 {
                        e.strings.retain(|_, w| w.strong_count() > 0);
                    }
                    e.strings.insert(Rc::as_ptr(&x) as *const u8 as usize, Rc::downgrade(&x));
                    x
                }
                _ => x,
            })
        })
    }
    // The type of a String's items, as a type variable reads it off text:
    // Char, remembered as text's, and the name that text had (see text_name).
    fn text_char(&mut self, text: &V) -> Result<V> {
        let name = self.subtype_name(text)?;
        self.text_chars.retain(|(w, _)| w.strong_count() > 0);
        // (Text of one name shares its Char: what a static run keeps of
        // many texts' types is as many as their names.)
        let same = |n: &Option<V>| match (n, &name) {
            (None, None) => true,
            (Some(a), Some(b)) => match (&**a, &**b) {
                (Value::Type(x), Value::Type(y)) => x.name == y.name && match (&x.family, &y.family) {
                    (Some(f), Some(g)) => Family::same(f, g),
                    (None, None) => true,
                    _ => false,
                },
                _ => Rc::ptr_eq(a, b),
            },
            _ => false,
        };
        if let Some(t) = self.text_chars.iter().find(|(_, n)| same(n)).and_then(|(w, _)| w.upgrade()) {
            return Ok(t);
        }
        let t = Rc::new(Value::Type(Rc::new(TypeV { name: "Char".into(), arguments: vec![], family: None, choices: vec![], refine: None, counts: None, description: None, read: true })));
        self.text_chars.push((Rc::downgrade(&t), name));
        Ok(t)
    }
    // A type text's Chars were read as: the name of the text it came from
    // (Name for Name = String), if any.
    fn text_name(&mut self, t: &V) -> Result<Option<Option<V>>> {
        let t = self.force(t)?;
        Ok(self.text_chars.iter().find(|(w, _)| w.upgrade().is_some_and(|h| Rc::ptr_eq(&h, &t))).map(|(_, n)| n.clone()))
    }
    fn is_text_char(&mut self, t: &V) -> Result<bool> {
        Ok(self.text_name(t)?.is_some())
    }
    // The name for text a value is of (Name for n : Name = "abc", with
    // Name = String), if any.
    fn subtype_name(&mut self, v: &V) -> Result<Option<V>> {
        let x = self.force(v)?;
        let t = match &*x {
            Value::Variant { family: Some(f), .. } if f.base.is_some() => Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments: vec![], family: Some(f.clone()), choices: vec![], refine: None, counts: None, description: None, read: false }))),
            _ => match self.declared_of(&x) {
                Some(t) => t,
                None => return Ok(None),
            },
        };
        let Value::Type(tv) = &*t else { return Ok(None) };
        let Some(base) = tv.family.as_ref().and_then(|f| f.base.clone()) else { return Ok(None) };
        let base = self.force(&base)?;
        Ok(matches!(&*base, Value::Type(b) if &*b.name == "String" && b.family.is_none()).then_some(t.clone()))
    }
    // A list of text's Chars: text again, with the name that text had.
    fn named_text(&mut self, made: V, name: Option<V>) -> Result<V> {
        match name {
            Some(t) => {
                let m = self.force(&made)?;
                self.ascribe(&t, m)
            }
            None => Ok(self.named_string(made)),
        }
    }
    // What a function makes of a list, named String where that list is
    // text: decided when it is read (a non-empty result has read its
    // source; an empty one reads it only if it is known already).
    // (Made from a named list, it has its name: take 2 n is a Name for
    // Name = String.)
    fn text_like(&mut self, source: V, made: V) -> V {
        deferred(move |e| {
            let m = e.force(&made)?;
            if matches!(&*m, Value::Cons(..) | Value::Nil | Value::Str(..)) && (ready(&source, 0) || !matches!(&*m, Value::Nil)) {
                // (Text a named subtype made keeps its name: take 2 n is a Name.)
                if let Some(t) = e.subtype_name(&source)? {
                    return e.ascribe(&t, m);
                }
            }
            let text = match &*m {
                Value::Cons(..) => e.textual(&source)?,
                Value::Nil => ready(&source, 0) && e.textual(&source)?,
                _ => false,
            };
            if !text {
                return Ok(m);
            }
            let named = e.named_string(m);
            e.force(&named)
        })
    }
    // An empty list made from one whose items were of type t: of t still.
    fn empty_of(&mut self, item_type: V) -> V {
        let made = nil();
        self.empty_items.retain(|_, (w, _)| w.strong_count() > 0);
        self.empty_items.insert(Rc::as_ptr(&made) as *const u8 as usize, (Rc::downgrade(&made), item_type));
        made
    }
    // The item type an empty list was made with, if it was.
    fn empty_item_type(&self, v: &V) -> Option<V> {
        self.empty_items.get(&(Rc::as_ptr(v) as *const u8 as usize)).filter(|(w, _)| w.upgrade().is_some_and(|h| Rc::ptr_eq(&h, v))).map(|(_, t)| t.clone())
    }
    // A list's result where it may be empty: an empty one keeps the item
    // type of the list it came from (that list's first item's).
    fn keep_item_type(&mut self, source: V, made: V) -> V {
        deferred(move |e| {
            let m = e.force(&made)?;
            // (A list written there is read for it: its items still wait.)
            let written = matches!(&*source, Value::Thunk(_, Some(w)) if matches!(&*w.expr, Expr::List { .. }));
            if !matches!(&*m, Value::Nil) || !ready(&source, 0) && !written {
                return Ok(m);
            }
            let src = e.force(&source)?;
            if let Some(t) = e.empty_item_type(&src) {
                return Ok(e.empty_of(t));
            }
            match e.cell(&src)? {
                // (Only an item evaluated or written as a literal: take 0
                // [fail 1] is [].)
                Some((h, _)) if known_now(&h) => {
                    let t = e.type_of(&h)?;
                    Ok(e.empty_of(t))
                }
                _ => Ok(m),
            }
        })
    }
    // Whether a list cell is one a String's type named.
    pub fn is_named_string(&self, v: &V) -> bool {
        self.strings.get(&(Rc::as_ptr(v) as *const u8 as usize)).and_then(|w| w.upgrade()).is_some_and(|h| Rc::ptr_eq(&h, v))
    }
    // Whether a value is text: a String, or a list named one.
    fn textual(&mut self, v: &V) -> Result<bool> {
        let x = self.force(v)?;
        if let Value::Variant { family: Some(f), fields, .. } = &*x {
            // (A named subtype's text is text: n : Name = "abc".)
            if f.base.is_some() && fields.len() == 1 {
                return self.textual(&fields[0].clone());
            }
        }
        Ok(matches!(&*x, Value::Str(..)) || self.is_named_string(&x))
    }
    // The type a value was made as, if ascription made it.
    fn declared_of(&self, v: &V) -> Option<V> {
        let (held, t) = self.declared.get(&(Rc::as_ptr(v) as *const u8 as usize))?;
        held.upgrade().filter(|h| Rc::ptr_eq(h, v))?;
        Some(t.clone())
    }
    // Remembers the type a value was made as (see declared).
    fn remember_type(&mut self, v: &V, t: V) {
        if self.declared.len() >= self.declared_kept {
            self.declared.retain(|_, (r, _)| r.strong_count() > 0);
            self.declared_kept = 2 * self.declared.len().max(32);
        }
        self.declared.insert(Rc::as_ptr(v) as *const u8 as usize, (Rc::downgrade(v), t));
    }
    // The code a record is: as it was written, or, of one made otherwise (an
    // update, a join, to Record), each field given its value.
    fn record_code_of(&mut self, v: &V) -> Result<Option<V>> {
        let Value::Record(fields) = &**v else { return Ok(None) };
        let key = Rc::as_ptr(v) as *const u8 as usize;
        if let Some((r, items, env)) = self.record_code.get(&key).cloned() {
            if r.upgrade().is_some_and(|r| Rc::ptr_eq(&r, v)) {
                return Ok(Some(self.code_list(&items, &env)?));
            }
        }
        // (Given, as parameters are: code joined before it rebinds none.)
        let here = parameters(&self.prelude, vec![]);
        fields.iter().for_each(|(k, x)| here.set(k, x.clone()));
        let mut items = vec![];
        for (k, x) in fields {
            let body = self.field_code(k, x)?;
            let item = rc(Expr::StmDef { name: k.clone(), clauses: vec![Clause { params: vec![], body, guard: None }], declared: false });
            let pair = list_of(vec![string(k), x.clone()]);
            items.push(Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Done(pair)), Some(Written::new(&item, &here, true, false)))));
        }
        Ok(Some(list_of(items)))
    }

    fn expansion(&self, e: &E) -> Option<E> {
        let (held, done) = self.do_blocks.get(&Rc::as_ptr(e))?;
        held.upgrade().filter(|h| Rc::ptr_eq(h, e))?;
        Some(done.clone())
    }
    fn remember_expansion(&mut self, e: &E, done: E) {
        if self.do_blocks.len() >= 64 && self.do_blocks.len().is_power_of_two() {
            self.do_blocks.retain(|_, (w, _)| w.strong_count() > 0);
        }
        self.do_blocks.insert(Rc::as_ptr(e), (Rc::downgrade(e), done));
    }
    // do-block expansion: { s1; e; rest } is { s1; e >>= _ -> { rest } }.
    fn do_expansion(&mut self, e: &E) -> Option<E> {
        let Expr::Block { stmts, .. } = &**e else { return None };
        let runs = |stmts: &[E]| stmts.iter().enumerate().position(|(n, s)| match &**s {
            Expr::PatDef { eager, .. } => *eager,
            _ => !binds(s) && n < stmts.len() - 1,
        });
        runs(stmts)?;
        if let Some(done) = self.expansion(e) {
            return Some(done);
        }
        fn chain(stmts: &[E], runs: &dyn Fn(&[E]) -> Option<usize>) -> E {
            let Some(first) = runs(stmts) else { return rc(Expr::Block { stmts: stmts.to_vec(), style: '{' }) };
            let s = &stmts[first];
            let rest = &stmts[first + 1..];
            let call = |m: E, k: E| app(app(var(">>="), m), k);
            let step = match &**s {
                Expr::PatDef { pattern, value, .. } => {
                    if rest.is_empty() {
                        value.clone()
                    } else {
                        let k = chain(rest, runs);
                        let lambda = match pattern {
                            Pattern::Var(_) | Pattern::Wildcard => rc(Expr::PatternLambda { params: vec![pattern.clone()], body: k, guard: None }),
                            _ => rc(Expr::PatternLambda {
                                params: vec![Pattern::Var("$bound".into())],
                                body: binop("~", var("$bound"), list(vec![
                                    rc(Expr::PatternLambda { params: vec![pattern.clone()], body: k, guard: None }),
                                    rc(Expr::PatternLambda { params: vec![Pattern::Wildcard], body: app(var("throw"), rc(Expr::Str("pattern match failure in a do-block's <-".into()))), guard: None }),
                                ])),
                                guard: None,
                            }),
                        };
                        call(value.clone(), lambda)
                    }
                }
                _ => call(s.clone(), rc(Expr::PatternLambda { params: vec![Pattern::Wildcard], body: chain(rest, runs), guard: None })),
            };
            let mut out = stmts[..first].to_vec();
            out.push(step);
            rc(Expr::Block { stmts: out, style: '{' })
        }
        let done = chain(stmts, &runs);
        self.remember_expansion(e, done.clone());
        Some(done)
    }

    // v.x = y is v "x" = y, v.[x,y] = vs those in turn (vs read once), and a
    // path's records are updated outward: v.a.x = y is v "a" = (v.a "x" = y).
    #[allow(clippy::too_many_arguments)]
    fn update_expansion(&mut self, e: &E, rec: &E, entries: &[String], value: &E, path: &[String], aliases: Option<&[String]>, merge: bool) -> E {
        if let Some(done) = self.expansion(e) {
            return done;
        }
        let key = |r: E, name: &str| rc(Expr::App { f: r, a: rc(Expr::Str(name.into())), ascribed: false, types: false, field: true });
        let literal = match (&**value, aliases) {
            (Expr::List { v, .. }, None) => Some(v.clone()),
            _ => None,
        };
        let held = var("$assigned");
        let given = |n: usize| -> E {
            match (aliases, &literal) {
                (Some(a), _) => key(held.clone(), &a[n]),
                (None, Some(l)) => l[n].clone(),
                (None, None) => app(held.clone(), rc(Expr::Int(BigInt::from_i64(n as i64)))),
            }
        };
        let at = path.iter().fold(rec.clone(), |r, k| key(r, k));
        let mut updated = if merge {
            rc(Expr::SetFields { rec: at, entries: vec!["_".into()], value: value.clone(), path: None, aliases: None })
        } else {
            entries.iter().enumerate().fold(at, |r, (n, name)| rc(Expr::SetItem { rec: r, index: rc(Expr::Str(name.as_str().into())), value: given(n) }))
        };
        for n in (0..path.len()).rev() {
            let base = path[..n].iter().fold(rec.clone(), |r, k| key(r, k));
            updated = rc(Expr::SetItem { rec: base, index: rc(Expr::Str(path[n].as_str().into())), value: updated });
        }
        let core = if literal.is_some() || merge {
            updated
        } else {
            rc(Expr::Block { stmts: vec![rc(Expr::StmDef { name: "$assigned".into(), clauses: vec![Clause { params: vec![], body: value.clone(), guard: None }], declared: false }), updated], style: '{' })
        };
        self.remember_expansion(e, core.clone());
        core
    }

    // An operator that reads both its operands first, meaning what the prelude
    // has it mean (see whole): they are computed here, with no thunks between, and plain
    // whole numbers combined; any others are given to it as they are.
    fn direct(&mut self, op: &str, l: &E, r: &E, env: &Env) -> Result<Option<V>> {
        let Some(f) = env.get(op) else { return Ok(None) };
        let Some(name) = self.own_native(&f).filter(|name| whole(name).is_some()) else { return Ok(None) };
        let (a, b) = (self.operand(l, env)?, self.operand(r, env)?);
        if let Some(v) = self.whole_pair(&name, &a, &b) {
            return Ok(Some(v));
        }
        match self.apply2(&f, a, b)? {
            Step::Val(v) => Ok(Some(v)),
            Step::Tail(e, env) => self.eval(&e, &env).map(Some),
        }
    }
    // The native a function is, given nothing yet, where the run may compute it
    // as it likes: with no clauses joined to it, and no check to follow it.
    fn own_native(&self, f: &V) -> Option<Rc<str>> {
        if self.checking.is_some() || self.sk {
            return None;
        }
        let f = already(f)?;
        let Value::Native(Native { kind: NativeKind::Named(name), .. }, applied) = &*f else { return None };
        let joined = !self.attachments.is_empty() && self.attachments.contains_key(&FnKey::Native(name.clone()));
        (applied.is_empty() && !joined).then(|| name.clone())
    }
    // What a native operator makes of two whole numbers already computed (not
    // where clauses joined to it, or a value marked Dynamic, may have a say).
    fn whole_pair(&mut self, name: &Rc<str>, a: &V, b: &V) -> Option<V> {
        let combine = whole(name)?;
        let (Value::Num(Numeric::Int(x), None), Value::Num(Numeric::Int(y), None)) = (&*self.made(a)?, &*self.made(b)?) else { return None };
        if self.checking.as_ref().is_some_and(|c| !c.dynamic.is_empty()) || (!self.attachments.is_empty() && self.attachments.contains_key(&FnKey::Native(name.clone()))) {
            return None;
        }
        combine(x.to_i64()?, y.to_i64()?)
    }
    // An argument a native reads first, computed as its thunk would be.
    fn operand(&mut self, e: &E, env: &Env) -> Result<V> {
        if let Some(v) = literal_value(e) {
            return Ok(v);
        }
        let exact = std::mem::replace(&mut self.exact, false);
        let named = if let Expr::Var(n) = &**e { env.get(n) } else { None };
        let r = named.map_or_else(|| self.eval(e, env), Ok).and_then(|v| self.force(&v));
        self.exact = exact;
        r
    }
    fn call2(&mut self, op: &str, l: &E, r: &E, env: &Env) -> Result<Step> {
        let f = self.lookup(op, env)?;
        let a = self.argument(l, env)?;
        let b = self.argument(r, env)?;
        self.apply2(&f, a, b)
    }

    // f applied to arg, computed to a value.
    pub fn apply_value(&mut self, f: &V, arg: V) -> Result<V> {
        match self.apply(f, arg)? {
            Step::Val(v) => Ok(v),
            Step::Tail(e, env) => self.eval(&e, &env),
        }
    }

    // A function given all the arguments it takes (as many as its arity,
    // with those applied before): its clauses or its native run.
    fn complete(&mut self, f: &V, args: Vec<V>) -> Result<Step> {
        let f = f.clone();
        match &*f {
            Value::Clauses(cf, _) => {
                // (As a tree: clauses of one arity, not joined to others nor
                // extending a meaning, chosen by their arguments, not by the
                // result's type; a type function gives its type as written.)
                if self.sk && self.checking.is_none() && cf.fallback.is_none() && !upper(&cf.name) && !self.attachments.contains_key(&FnKey::Clauses(Rc::as_ptr(cf) as usize)) {
                    let shape = self.shape(cf)?;
                    if shape.tree.get().is_none() {
                        let simple = cf.clauses.iter().all(|c| c.params.len() == cf.arity) && shape.overloads.iter().all(|o| o.is_empty());
                        let tree = if simple { self.tree_of(&cf.clauses[0].body, &cf.clauses, cf.arity, &cf.name, &cf.env) } else { None };
                        let _ = shape.tree.set(tree);
                    }
                    if let Some(Some(tree)) = shape.tree.get() {
                        return Ok(Step::Val(tree_applied(tree, &cf.env, args)));
                    }
                }
                if let Some(step) = self.joined_call(&f, &args)? {
                    return Ok(step);
                }
                if let Some(step) = self.try_clauses(cf, &args)? {
                    // (A capitalized function giving a type gives it as
                    // written: Pairs 2 Int.)
                    if upper(&cf.name) {
                        let v = match step {
                            Step::Val(v) => v,
                            Step::Tail(e, env) => self.eval(&e, &env)?,
                        };
                        let v = self.force(&v)?;
                        if self.is_type_value(&v)? {
                            // (One only the run knows is written as it is.)
                            let args: Vec<V> = args.iter().map(|a| match self.force(a) {
                                Err(e) if e.kind == Kind::Unknown => Ok(a.clone()),
                                r => r,
                            }).collect::<Result<_>>()?;
                            return Ok(Step::Val(self.remembered(&cf.name, args, v)?));
                        }
                        return Ok(Step::Val(v));
                    }
                    return Ok(step);
                }
                if let Some(fallback) = &cf.fallback {
                    let mut g = fallback.clone();
                    for a in args {
                        g = self.apply_value(&g, a)?;
                    }
                    return Ok(Step::Val(g));
                }
                if self.checking.is_some() {
                    if let Some(refused) = self.length_mismatch(cf, &args)? {
                        return Err(refused);
                    }
                    // (Every clause refused for one reason: that reason.)
                    let mut reasons = vec![];
                    for c in cf.clauses.clone() {
                        // (A parameter refusing its argument does so given
                        // what those before it bound: h (_ : Vect n a) (_ :
                        // Vect n a) given [1,2] and [3] wants 2 items.)
                        let mut found = None;
                        let mut binds = vec![];
                        for (p, a) in c.params.iter().zip(&args) {
                            let mut taken = binds.clone();
                            // (A type past the budget is no reason: of_a_type.)
                            let fits = match self.matches(p, a, &cf.env, &mut taken) {
                                Err(e) if e.fault == Fault::TooDeep => return Err(e),
                                fits => fits.unwrap_or(false),
                            };
                            if fits {
                                binds = taken;
                                continue;
                            }
                            let here = scope(Some(&cf.env), false);
                            for (n, x) in &binds {
                                here.put(n.clone(), x.clone());
                            }
                            found = self.mismatch_reason(p, a, &here)?;
                            break;
                        }
                        reasons.push(found);
                    }
                    if let Some(Some(first)) = reasons.first() {
                        if reasons.iter().all(|r| r.as_ref().is_some_and(|r| r.message == first.message)) {
                            return Err(self.refused(first.clone(), &args));
                        }
                    }
                    // (Overloads, each clause choosing by a parameter's type:
                    // the argument at the first such place none accepts.)
                    let typed = |p: &Pattern| matches!(p, Pattern::Schema { .. } | Pattern::TypeBind { .. } | Pattern::Constr { typed: true, .. });
                    if cf.clauses.len() > 1 {
                        if let Some(at) = (0..args.len()).find(|i| cf.clauses.iter().all(|c| c.params.get(*i).is_some_and(typed))) {
                            let given = self.force(&args[at])?;
                            let t = self.checker_type(&given)?;
                            return Err(mistyped(format!("no overload accepts {t}")));
                        }
                    }
                    // (One type written, and not the argument's: [a] given 5.)
                    if let ([Clause { params, .. }], [x]) = (cf.clauses.as_slice(), args.as_slice()) {
                        if let [Pattern::Schema { type_, value, .. }] = params.as_slice() {
                            if matches!(&**value, Pattern::Var(_)) {
                                let given = self.checker_type(x)?;
                                return Err(self.refused(unfit(&given, &crate::printer::source(type_)), &args));
                            }
                        }
                    }
                    return Err(misvalued(format!("no clause of '{}' matches these arguments", cf.name)));
                }
                Err(runtime(format!("no clause of '{}' matches the given arguments", cf.name)).hint("the definition's patterns don't cover this input"))
                        }
            Value::Native(n, _) => {
                match self.joined_call(&f, &args) {
                    Ok(Some(step)) => return Ok(step),
                    Ok(None) => {}
                    // (Clauses a program adds that cannot decide on a value
                    // only the run knows leave it to the native's signature:
                    // what it needs is needed, while a type it does not list
                    // may be one the clauses take.)
                    Err(e) if e.kind == Kind::Unknown && !spent(&e) && self.checking.is_some() => {
                        if let NativeKind::Named(name) = &n.kind {
                            let name = name.clone();
                            let met = self.typed_argument(&name, &args)?.unwrap_or_else(|| e.clone());
                            return match self.typed_call(&name, &args, met) {
                                Err(r) if r.kind == Kind::Runtime && r.fault != Fault::Unshown => Err(untyped(e)),
                                other => other,
                            };
                        }
                        return Err(e);
                    }
                    Err(e) => return Err(e),
                }
                match &n.kind {
                    // (In a static run, a native given a value only the run
                    // knows gives one of its signature's type.)
                    NativeKind::Named(name) if self.checking.is_some() => {
                        if let Some(v) = args.get(1).and_then(|b| self.whole_pair(name, &args[0], b)) {
                            return Ok(Step::Val(v));
                        }
                        if let Some(e) = self.typed_argument(name, &args)? {
                            return self.typed_call(name, &args, e);
                        }
                        // (Its numbers are computed now.)
                        if let Some(v) = args.get(1).and_then(|b| self.whole_pair(name, &args[0], b)) {
                            return Ok(Step::Val(v));
                        }
                        match self.call_native(name, args.clone()).map_err(|e| self.stopped_by_symbol(name, &args, e)) {
                            Err(e) if e.kind == Kind::Unknown && !spent(&e) => self.typed_call(name, &args, e),
                            // (A native refusing values the check knows, of
                            // types its signature does not take, is the type
                            // error: length (n -> n) fails before any run.)
                            Err(e) if e.kind == Kind::Runtime && !e.shown() => match self.typed_call(name, &args, e.clone()) {
                                Err(m) if m.kind == Kind::Runtime && m.message != e.message && m.fault != Fault::Unshown => Err(m),
                                _ => Err(e),
                            },
                            r => r,
                        }
                    }
                    NativeKind::Named(name) => {
                        if let Some(v) = args.get(1).and_then(|b| self.whole_pair(name, &args[0], b)) {
                            return Ok(Step::Val(v));
                        }
                        // (Kept for the failure's sake only where numbers are
                        // taken: a list given is let go of as it is read.)
                        let given = (0..args.len()).any(|i| Engine::takes_number(name, i)).then(|| args.clone());
                        self.call_native(name, args).map_err(|e| match given {
                            Some(args) => self.stopped_by_symbol(name, &args, e),
                            None => e,
                        })
                    }
                    // (A p5 method: an action asking the page.)
                    NativeKind::Host { target, method, call } => {
                        let (target, method, call) = (target.clone(), method.clone(), *call);
                        Ok(self.action(move |e| Ok(IoStep::Done(crate::p5::ask(e, &target, &method, &args, call)?))))
                    }
                    NativeKind::Tree(t, here) => Ok(Step::Val(tree_applied(t, here, args))),
                    NativeKind::Foreign(foreign) => {
                        let Foreign { symbol, address, parameters, result, owner, action } = &**foreign;
                        let (symbol, address, parameters, result, owner) = (symbol.clone(), *address, parameters.clone(), result.clone(), owner.clone());
                        if *action {
                            return Ok(self.action(move |e| Ok(IoStep::Done(crate::ffi::invoke(e, &symbol, address, &parameters, &result, &owner, &args)?))));
                        }
                        Ok(Step::Val(crate::ffi::invoke(self, &symbol, address, &parameters, &result, &owner, &args)?))
                    }
                    NativeKind::Contract { target, from, to } => {
                        let (target, from, written) = (target.clone(), from.clone(), to.clone());
                        let mut to = written.clone();
                        let input = self.conform(&from, args[0].clone())?;
                        // (Each call decides the contract's type variable from
                        // its argument: with a -> a, 1 makes a Int, so the
                        // result must be one.)
                        if let Value::Type(v) = &*self.force(&from)? {
                            if typed::is_variable(v) && v.arguments.is_empty() {
                                let t = match self.force(&input) {
                                    Err(e) if e.kind == Kind::Unknown => e.0.typed,
                                    r => {
                                        let x = r?;
                                        let decides = !matches!(&*x, Value::Nil | Value::Cons(..) | Value::Range(..) | Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) | Value::Io(_) | Value::Pending(_));
                                        if decides { Some(self.type_of(&x)?) } else { None }
                                    }
                                };
                                if let Some(t) = t {
                                    to = self.substituted(&to, &v.name, &t)?;
                                }
                            }
                        }
                        let result = self.apply_value(&target, input)?;
                        match self.conform(&to, result) {
                            Ok(x) => Ok(Step::Val(x)),
                            // (A function contract names itself when its result fails.)
                            Err(e) if e.kind == Kind::Runtime => {
                                let t = Rc::new(Value::Type(Rc::new(TypeV { name: "->".into(), arguments: vec![from, written], family: None, choices: vec![], refine: None, counts: None, description: None, read: false })));
                                let (whole, result) = (show::render(self, &t, false)?, show::render(self, &to, false)?);
                                Err(runtime(format!("function contract {whole}: the result is not {result} ({})", e.message)).of(if e.of_value() { e.fault } else { Fault::Type }))
                            }
                            Err(e) => Err(e),
                        }
                    }
                    // (A constructor given a type for each field is the type
                    // of the values it makes: Box Int.)
                    NativeKind::Constructor { tag, family, .. } if {
                        // (Only arguments already known are read: a field
                        // waits until it is needed.)
                        let mut all = true;
                        for a in &args {
                            let known = match &**a {
                                Value::Thunk(c, _) => match &*c.borrow() {
                                    Thunk::Done(x) => Some(x.clone()),
                                    _ => None,
                                },
                                _ => Some(a.clone()),
                            };
                            if !matches!(known, Some(k) if self.is_type_value(&k)?) {
                                all = false;
                                break;
                            }
                        }
                        all
                    } => {
                        let mut forced = vec![];
                        for a in &args {
                            forced.push(self.force(a)?);
                        }
                        Ok(Step::Val(Rc::new(Value::Type(Rc::new(TypeV { name: tag.clone(), arguments: forced, family: family.clone(), choices: vec![], refine: None, counts: None, description: None, read: false })))))
                    }
                    NativeKind::Constructor { tag, family, logic } => match logic {
                        Some(l) => {
                            let mut g = l.clone();
                            for a in args {
                                g = self.apply_value(&g, a)?;
                            }
                            if let (Some(f), true, Value::Clauses(cf, _)) = (family, self.checking.is_some(), &**l) {
                                if cf.clauses.len() == 1 {
                                    self.makes(f, &g)?;
                                }
                            }
                            Ok(Step::Val(g))
                        }
                        None => {
                            let fields = match family {
                                Some(f) => self.typed_fields(f, tag, args),
                                None => args,
                            };
                            Ok(Step::Val(Rc::new(Value::Variant { tag: tag.clone(), fields, family: family.clone() })))
                        }
                    },
                }
                        }
            _ => unreachable!(),
        }
    }

    // A constructor's fields, each converted to the type its declaration
    // gives it when read (Circle 1 holds 1.0 for Circle Float); one naming a
    // parameter, or an index of an indexed family, takes its value as given.
    fn typed_fields(&mut self, family: &Rc<Family>, tag: &Rc<str>, args: Vec<V>) -> Vec<V> {
        let Some(variant) = family.def.variants.iter().find(|v| v.tag == *tag) else { return args };
        let indexed = family.def.variants.iter().any(|v| v.result.is_some());
        args.into_iter().enumerate().map(|(n, value)| {
            let Some(spec) = variant.fields.get(n).map(parser::bare_type) else { return value };
            let open = match &*spec {
                Expr::Var(x) => lower(x),
                Expr::Placeholder => true,
                _ => indexed,
            };
            if open {
                return value;
            }
            // (The family's parameters, not given, are any type: [a,a] is [_,_].)
            let env = scope(Some(&family.env), false);
            for p in &family.def.parameters {
                env.set(p, type_named("_"));
            }
            if let Some(x) = self.converted_now(&spec, &env, &value) {
                return x;
            }
            // (The value and not its name, whose scope may hold the one this
            // is made from.)
            let (value, held) = self.held_as(&value);
            if let Some(held) = held {
                if self.eval(&spec, &env).and_then(|t| self.already(&held, &t)).unwrap_or(false) {
                    return value;
                }
            }
            let tag = tag.clone();
            deferred(move |e| {
                let t = e.eval(&spec, &env)?;
                let t = match e.function_type(&t)? {
                    Some(ft) => ft,
                    None => t,
                };
                if !e.is_type_value(&t)? {
                    return err(format!("constructor {tag} field must describe a type"));
                }
                // (Given a type for a field of values, the constructor makes
                // the type of the values it makes: UserId Int.)
                if e.is_type_value(&value)? {
                    return e.force(&value);
                }
                // (A static run leaves a field's refinement to the run: the
                // checker decides a refinement only where it is ascribed.)
                let refined = match &*e.force(&t)? {
                    Value::Type(u) => u.refine.is_some() || u.family.as_ref().and_then(|f| f.base.clone()).is_some_and(|b| matches!(&*b, Value::Type(bt) if bt.refine.is_some())),
                    _ => false,
                };
                if e.checking.is_some() && refined {
                    return e.force(&value);
                }
                e.conform(&t, value.clone())
            })
        }).collect()
    }

    // A number, a text or a Bool already computed, as a built-in type the
    // spec names: nothing of the program runs to tell. (Put off until it is
    // read, a field never read would hold every one it was made from.)
    fn converted_now(&mut self, spec: &E, env: &Env, value: &V) -> Option<V> {
        if self.checking.is_some() || !matches!(&**spec, Expr::Var(_)) || !ready(value, 0) {
            return None;
        }
        let x = self.reference(value).ok()?;
        if !matches!(&*x, Value::Num(..) | Value::Str(..) | Value::Bool(_) | Value::Char(_)) {
            return None;
        }
        let t = self.eval(spec, env).and_then(|t| self.force(&t)).ok()?;
        let Value::Type(u) = &*t else { return None };
        let plain = u.family.is_none() && u.refine.is_none() && u.choices.is_empty() && u.arguments.is_empty();
        plain.then(|| self.conform(&t, x).ok()).flatten()
    }

    // f given two arguments at once (an operator's call), no partial
    // application made between them where f takes both.
    fn apply2(&mut self, f: &V, a: V, b: V) -> Result<Step> {
        let f = self.force(f)?;
        let take = match &*f {
            Value::Clauses(cf, applied) => cf.arity == applied.len() + 2,
            Value::Native(n, applied) => n.arity == applied.len() + 2,
            _ => false,
        };
        if take {
            let mut args = match &*f {
                Value::Clauses(_, applied) | Value::Native(_, applied) => applied.clone(),
                _ => unreachable!(),
            };
            args.push(a);
            args.push(b);
            return self.complete(&f, args);
        }
        let g = self.apply_value(&f, a)?;
        self.apply(&g, b)
    }

    pub fn apply(&mut self, f: &V, arg: V) -> Result<Step> {
        // (What applying a value only the run knows gives, a field of a
        // record or a function parameter's result, is of a type of its own,
        // not the applied value's.)
        let f = self.force(f);
        if let (Err(e), true) = (&f, self.checking.is_some()) {
            if e.kind == Kind::Unknown {
                if let Some(refused) = self.untakable(e, &arg)? {
                    return Err(refused);
                }
            }
        }
        let f = match f {
            // (A Bool given its handlers is a choice between them, taken each
            // way as a condition is: not x is truthy x [True = False, ...].)
            Err(e) if e.kind == Kind::Unknown && self.checking.is_some() && e.typed.as_ref().is_some_and(|t| self.is_bool_type(t)) => match self.decide_truth(&e, None) {
                Some(truth) => boolean(truth),
                None => return Err(untyped(e)),
            },
            Err(e) if e.kind == Kind::Unknown && e.typed.is_some() && self.checking.is_some() => {
                return Ok(Step::Val(self.typed_application(&e, &arg)?));
            }
            r => r?,
        };
        match &*f {
            Value::Closure { params, at, body, env, applied } => {
                if let Some(c) = &mut self.checking {
                    c.called.insert(Rc::as_ptr(body) as usize);
                }
                // (Given its last argument, a function runs as its tree, given
                // all of them: given fewer, it is the run's, as written.)
                if self.sk && self.checking.is_none() && at + 1 == params.len() {
                    let mut written = env.clone();
                    for _ in 0..*at {
                        written = written.parent.clone().unwrap();
                    }
                    let clause = Clause { params: params.iter().map(|n| Pattern::Var(n.clone())).collect(), body: body.clone(), guard: None };
                    if let Some(tree) = self.tree_of(body, &[clause], params.len(), "<lambda>", &written) {
                        return Ok(Step::Val(tree_applied(&tree, &written, applied.iter().cloned().chain([arg]).collect())));
                    }
                }
                let child = parameters(env, vec![(params[*at].clone(), arg.clone())]);
                if at + 1 == params.len() {
                    return Ok(Step::Tail(body.clone(), child));
                }
                let mut applied = applied.clone();
                applied.push(arg);
                Ok(Step::Val(Rc::new(Value::Closure { params: params.clone(), at: at + 1, body: body.clone(), env: child, applied })))
            }
            Value::Clauses(cf, applied) => {
                let mut args = applied.clone();
                args.push(arg);
                if args.len() < cf.arity {
                    return Ok(Step::Val(Rc::new(Value::Clauses(cf.clone(), args))));
                }
                self.complete(&f, args)
            }
            Value::Native(n, applied) => {
                let mut args = applied.clone();
                args.push(arg);
                if args.len() < n.arity {
                    return Ok(Step::Val(Rc::new(Value::Native(n.clone(), args))));
                }
                self.complete(&f, args)
            }
            // (A Mutable is made from a value: Mutable 0 is a cell holding 0.)
            Value::Type(t) if &*t.name == "Mutable" && t.family.is_none() => {
                let v = self.force(&arg)?;
                Ok(Step::Val(Rc::new(Value::Mutable(std::cell::RefCell::new(v)))))
            }
            Value::Type(t) => {
                // (A type takes types, and a family's length or indices; a
                // value is made a member by ascription, (x : Int32), so Int32 5
                // is an error.)
                let indexed = t.counts.is_some() || t.family.as_ref().is_some_and(|f| f.def.variants.iter().any(|w| w.result.is_some()));
                // ([] written as a type is the empty list's: IO [].)
                if !indexed && !self.is_type_value(&arg)? && !matches!(&*self.force(&arg)?, Value::Nil) {
                    let written = show::render(self, &f, false)?;
                    let takes = match &t.family {
                        Some(fam) => fam.def.parameters.len(),
                        None => match &*t.name {
                            "List" | "IO" => 1,
                            "HashMap" => 2,
                            _ => 0,
                        },
                    };
                    let missing = takes.saturating_sub(t.arguments.len());
                    let full = format!("{written}{}", " _".repeat(missing));
                    let convert = if &*t.name == "Dynamic" { String::new() } else { format!(", or convert it (to {} x)", if full.contains(' ') { format!("({full})") } else { full.clone() }) };
                    return Err(runtime(format!("{written} is a type, not a function")).hint(format!("ascribe a value (x : {full}){convert}")));
                }
                let mut arguments = t.arguments.clone();
                // (The type and not its name, whose scope, a call's, each value
                // remembering its type would hold.)
                arguments.push(self.held_as(&arg).0);
                Ok(Step::Val(Rc::new(Value::Type(Rc::new(TypeV { name: t.name.clone(), arguments, family: t.family.clone(), choices: t.choices.clone(), refine: t.refine.clone(), counts: t.counts, description: None, read: false })))))
            }
            Value::Mutable(cell) => {
                let inner = self.cell_value(cell);
                self.apply(&inner, arg)
            }
            Value::Io(_) => err("cannot call a non-function (io)"),
            // (A value that is no function applies as get gives it; clauses
            // for get, beside a type, take its values first.)
            _ => {
                if let Some(get) = self.prelude.get("get") {
                    let get = self.force(&get)?;
                    if !self.attachments.is_empty() {
                        if let Some(step) = self.joined_call(&get, &[f.clone(), arg.clone()])? {
                            return Ok(step);
                        }
                    }
                    // (A program's get extending the prelude's, get x k = ...,
                    // is what applying a value gives.)
                    let program = self.program.clone();
                    if let Some(own) = self.extended("get", &program)? {
                        return self.apply2(&own, f.clone(), arg);
                    }
                }
                Ok(Step::Val(self.builtin_get(&f, arg)?))
            }
        }
    }

    // A value that is not a function, applied: a Bool or a constructed value
    // given a record of handlers is taken apart by them; a list, string or
    // record given an index or key is indexed.
    fn builtin_get(&mut self, v: &V, arg: V) -> Result<V> {
        let k = self.force(&arg)?;
        if let Value::Record(handlers) = &*k {
            let tag: Option<(Rc<str>, Vec<V>)> = match &**v {
                Value::Bool(b) => Some((if *b { "True" } else { "False" }.into(), vec![])),
                Value::Variant { tag, fields, .. } => Some((tag.clone(), fields.clone())),
                Value::Nil => Some(("Nil".into(), vec![])),
                Value::Cons(h, t) => Some(("Cons".into(), vec![h.clone(), t.clone()])),
                // (A natural number is Z or S k, read as (n : UInt) converts.)
                Value::Num(n, _) => match numbers::cast_numeric("UInt", n, false) {
                    Ok(Numeric::Int(k)) if k.is_zero() => Some(("Z".into(), vec![])),
                    Ok(Numeric::Int(k)) => Some(("S".into(), vec![typed_num(Numeric::Int(k.sub(&BigInt::from_i64(1))), Some("UInt".into()))])),
                    _ => None,
                },
                _ => None,
            };
            if let Some((tag, fields)) = tag {
                if let Some((_, h)) = handlers.iter().find(|(name, _)| *name == tag) {
                    let mut g = h.clone();
                    for f in fields {
                        g = self.apply_value(&g, f)?;
                    }
                    return Ok(g);
                }
                return err(format!("no handler for {}", tag));
            }
        }
        if let Value::Map(pairs) = &**v {
            return match self.map_position(pairs, &k)? {
                Some(n) => Ok(pairs[n].1.clone()),
                None => err("HashMap key not found"),
            };
        }
        let listy = matches!(&**v, Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..));
        let k = match (listy, self.enumeration_index(&k)?) {
            (true, Some(i)) => int(i),
            _ => k,
        };
        if listy {
            if let Value::Str(..) = &*k {
                let key = self.text_of(&k)?;
                // (Code given a name is the value its binding of it gives:
                // [x = 1, x + 1] "x" is 1.)
                if let Some((_, value, _)) = self.code_binding(v, &key)? {
                    return Ok(value);
                }
                return self.association(v, &key);
            }
            if matches!(&*k, Value::Nil | Value::Cons(..) | Value::Range(..)) {
                return Ok(select_list(v.clone(), k.clone()));
            }
        }
        // (A record given fields, by name or all in order, is a copy with
        // them: [x = 0] [x = 1].)
        if let Value::Record(fields) = &**v {
            let given: Option<Vec<(Rc<str>, V)>> = match &*k {
                Value::Record(g) => Some(g.clone()),
                Value::Nil | Value::Cons(..) => {
                    let items = self.elements(&k)?;
                    if !items.is_empty() && items.len() != fields.len() {
                        return err(format!("field count ({}) does not match list size ({})", fields.len(), items.len()));
                    }
                    Some(fields.iter().zip(items).map(|((n, _), x)| (n.clone(), x)).collect())
                }
                _ => None,
            };
            if let Some(given) = given {
                let mut out = v.clone();
                for (n, x) in given {
                    out = self.with(&out, &string(&n), x)?;
                }
                return Ok(out);
            }
        }
        if let (Value::Record(fields), Value::Num(Numeric::Int(i), _)) = (&**v, &*k) {
            let n = fields.len() as i64;
            let at = i.to_i64().map(|i| if i < 0 { i + n } else { i }).filter(|i| *i >= 0 && *i < n);
            return match at {
                Some(i) => Ok(list_of(vec![string(&fields[i as usize].0), fields[i as usize].1.clone()])),
                None => err(format!("index {} out of range (len {})", i, n)),
            };
        }
        match (&**v, &*k) {
            // (A static run words it as the checker does: a number is no function.)
            (Value::Num(_, _), _) if self.checking.is_some() => {
                let t = self.checker_type(v)?;
                let e = unfit(&t, "a -> b");
                // (x -1 gives x the argument -1.)
                let negative = matches!(&*k, Value::Num(n, _) if numbers::compare(n, &Numeric::Int(BigInt::from_i64(0)))? == Some(std::cmp::Ordering::Less));
                return Err(if negative { e.hint("to subtract, space the '-' on both sides (x - 1)") } else { e });
            }
            (Value::Num(_, _), _) => return Err(runtime("cannot apply a number").hint("use a type constructor such as `Int`, or replace a default inside a template")),
            (Value::Char(_), _) => return Err(runtime("cannot apply a char").hint("use a type constructor or replace a default inside a template")),
            _ => {}
        }
        match (&**v, &*k) {
            (Value::Record(fields), Value::Str(..)) => {
                let key = self.text_of(&k)?;
                match fields.iter().rev().find(|(name, _)| **name == *key) {
                    Some((_, x)) => Ok(x.clone()),
                    None => {
                        let keys: Vec<String> = fields.iter().map(|(k, _)| k.to_string()).collect();
                        let e = self.no_field(&key);
                        Err(match crate::error::did_you_mean(&key, &keys) {
                            Some(near) => e.hint(format!("did you mean '{near}'?")),
                            None => e,
                        })
                    }
                }
            }
            (_, Value::Num(n, _)) => {
                let Some(i) = (match n {
                    Numeric::Int(i) => i.to_i64(),
                    _ => None,
                }) else {
                    return Err(mistyped("indexing a list needs an integer, enumeration value, list of indices, or association string key; use .[...] for list templates"));
                };
                let i = if i < 0 { self.elements(v)?.len() as i64 + i } else { i };
                let mut cur = v.clone();
                let mut k = 0;
                while let Some((h, t)) = if i >= 0 { self.cell(&cur)? } else { None } {
                    if k == i {
                        return Ok(h);
                    }
                    k += 1;
                    cur = t;
                }
                err(format!("index {} out of range", n_text(n)))
            }
            (Value::Nil | Value::Cons(..) | Value::Range(..), _) => {
                // (A value of a type the program declares indexes as its to
                // instance makes it: [10,20,30] (Level 2).)
                let n = self.arithmetic_value(&k)?;
                if matches!(&*n, Value::Num(..)) {
                    return self.builtin_get(v, n);
                }
                Err(mistyped("indexing a list needs an integer, enumeration value, list of indices, or association string key; use .[...] for list templates"))
            }
            // (Data, a value with no other meaning applied, takes only handlers.)
            (Value::Variant { tag, .. }, _) => {
                let tag = tag.clone();
                let (f, a) = (show::render(self, v, false)?, show::render(self, &k, false)?);
                Err(runtime(format!("{f} takes a record of functions by constructor, not {a}")).hint(format!("write [{tag} = ...] with a function for each constructor")))
            }
            (Value::Bool(b), _) => {
                let a = show::render(self, &k, false)?;
                let tag = if *b { "True" } else { "False" };
                Err(runtime(format!("{tag} takes a record of functions by constructor, not {a}")).hint(format!("write [{tag} = ...] with a function for each constructor")))
            }
            _ => err(format!("cannot call a non-function ({})", self.type_name(v))),
        }
    }

    // A constructor with no fields as an index: its place among its type's
    // (North is 0 in Direction = North | East | ...).
    fn enumeration_index(&mut self, k: &V) -> Result<Option<i64>> {
        let k = self.force(k)?;
        // (An enumeration's value: its type's constructors all take nothing.)
        if let Value::Variant { tag, fields, family: Some(f) } = &*k {
            if fields.is_empty() && enumeration(&f.def) {
                return Ok(f.def.variants.iter().position(|v| v.tag == *tag).map(|i| i as i64));
            }
        }
        Ok(None)
    }

    // The value an association list pairs with a key (the last pair's).
    fn association(&mut self, entries: &V, key: &str) -> Result<V> {
        let mut found = None;
        for entry in self.elements(entries)? {
            let pair = self.force(&entry)?;
            let items = if self.is_list(&pair)? { self.elements(&pair)? } else { vec![] };
            if items.len() != 2 {
                return Err(if self.checking.is_some() {
                    mistyped("association lookup requires a list of pairs")
                } else {
                    mistyped(format!("a list has no field {}: association lookup expects [string,value] pairs", crate::json::quote(key))).hint(LIST_FIELDS)
                });
            }
            let candidate = self.text_of(&items[0]).map_err(|_| runtime("association lookup expects string keys"))?;
            if candidate == key {
                found = Some(items[1].clone());
            }
        }
        found.ok_or_else(|| runtime(format!("association list has no key {}", crate::json::quote(key))))
    }

    // A copy of a collection with one key set: a list's item (or several,
    // given a list of indices), an association list's or a record's field, a
    // HashMap's key.
    // A slot's new value, as its old one requires: a type's member where
    // it holds a type, else a value of the old one's type (a number
    // converted losslessly to its numeric type, text, a Bool, a function).
    fn no_type<T>(&mut self, t: &V) -> Result<T> {
        let shown = show::render(self, t, false)?;
        err(format!("{shown} is not a type"))
    }
    fn assign_slot(&mut self, slot: &V, value: V) -> Result<V> {
        self.assign_field(slot, value, false)
    }
    // A slot's new value; a field bound to a type (x = Float) is replaced as
    // any value is.
    fn assign_field(&mut self, slot: &V, value: V, bound: bool) -> Result<V> {
        let was = std::mem::replace(&mut self.implicit, true);
        let r = self.assign_field_of(slot, value, bound);
        self.implicit = was;
        r
    }
    fn assign_field_of(&mut self, slot: &V, value: V, bound: bool) -> Result<V> {
        let slot = self.force(slot)?;
        if !bound && self.is_type_value(&slot)? {
            return if self.is_type_value(&value)? { Ok(value) } else { self.fill(&slot, &value) };
        }
        let mismatch = |e: &mut Engine, v: &V| -> Result<V> {
            let (a, b) = (e.type_of(v)?, e.type_of(&slot)?);
            let (a, b) = (show::render(e, &a, false)?, show::render(e, &b, false)?);
            Err(unfit(&a, &b))
        };
        let data = match self.force(&value) {
            // (One only the run knows is of the slot's type as any is of the
            // type it is given.)
            Err(e) if e.kind == Kind::Unknown && matches!(&*slot, Value::Bool(_) | Value::Str(..) | Value::Num(..) | Value::Char(_)) => {
                let t = self.type_of(&slot)?;
                return self.ascribe(&t, value).and_then(|x| self.force(&x));
            }
            r => r?,
        };
        match &*slot {
            Value::Bool(_) if !matches!(&*data, Value::Bool(_)) => mismatch(self, &data),
            Value::Str(..) => match &*data {
                Value::Str(..) => Ok(data.clone()),
                _ if self.is_list(&data)? => Ok(string(&self.text_of(&data)?)),
                _ => mismatch(self, &data),
            },
            Value::Num(n, t) => match &*data {
                Value::Num(..) | Value::Char(_) => {
                    let name = numbers::numeric_type(n, t.as_deref()).to_string();
                    self.cast(&name, &data)
                }
                _ => mismatch(self, &data),
            },
            Value::Char(_) => match &*data {
                Value::Num(..) | Value::Char(_) => self.cast("Char", &data),
                _ => mismatch(self, &data),
            },
            Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) if !Engine::callable(&data) => mismatch(self, &data),
            Value::Io(_) | Value::Pending(_) if !matches!(&*data, Value::Io(_) | Value::Pending(_)) => mismatch(self, &data),
            Value::Variant { family: Some(f), .. } => {
                let t = Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments: vec![], family: Some(f.clone()), choices: vec![], refine: None, counts: None, description: None, read: false })));
                self.ascribe(&t, data)
            }
            // (One given a type holds that type's: Mutable ([] : List Int).)
            _ => match self.declared_of(&slot) {
                Some(t) => self.ascribe(&t, data),
                None => Ok(value),
            },
        }
    }

    // A type with a type variable replaced: a in List a, a -> a.
    fn substituted(&mut self, t: &V, name: &str, with: &V) -> Result<V> {
        let x = self.force(t)?;
        let Value::Type(u) = &*x else { return Ok(x) };
        if &*u.name == name && u.arguments.is_empty() && u.family.is_none() {
            return Ok(with.clone());
        }
        if u.arguments.is_empty() {
            return Ok(x);
        }
        let mut arguments = vec![];
        for a in u.arguments.clone() {
            arguments.push(self.substituted(&a, name, with)?);
        }
        Ok(Rc::new(Value::Type(Rc::new(TypeV { arguments, ..clone_type(u) }))))
    }
    // name as a scope extends the prelude's: other than the prelude's own,
    // clauses defined on it. A function merely named so (get url = ...)
    // extends nothing.
    // Whether a record's field is what it holds: no clause extends get.
    fn selects(&mut self) -> Result<bool> {
        let program = self.program.clone();
        let Some(get) = self.prelude.get("get") else { return Ok(false) };
        let get = self.force(&get)?;
        let joined = Engine::function_key(&get).is_some_and(|key| self.attachments.contains_key(&key));
        Ok(!joined && self.extended("get", &program)?.is_none())
    }
    fn extended(&mut self, name: &str, scope: &Env) -> Result<Option<V>> {
        let (Some(own), Some(base)) = (scope.get(name), self.prelude.get(name)) else { return Ok(None) };
        let (own, base) = (self.force(&own)?, self.force(&base)?);
        Ok((!Rc::ptr_eq(&own, &base) && self.extends(&own, &base)?).then_some(own))
    }
    // The way a conditional takes on a condition's truth, unless clauses a
    // program adds to get may take a Bool given its handlers.
    fn chosen(&mut self, t: &V, env: &Env) -> Result<Option<bool>> {
        Ok(match &**t {
            Value::Bool(b) if self.extended("get", env)?.is_none() => Some(*b),
            _ => None,
        })
    }
    // Whether f extends base: clauses joining or falling back to it, however many.
    fn extends(&mut self, f: &V, base: &V) -> Result<bool> {
        let mut g = f.clone();
        for _ in 0..64 {
            let next = self.extensions.get(&(Rc::as_ptr(&g) as usize)).filter(|(w, _)| w.upgrade().is_some_and(|h| Rc::ptr_eq(&h, &g))).map(|(_, b)| b.clone());
            let Some(next) = next else { return Ok(false) };
            g = self.force(&next)?;
            if Rc::ptr_eq(&g, base) {
                return Ok(true);
            }
        }
        Ok(false)
    }
    // xs k = v: a copy of xs with k set to v, as clauses for with beside
    // xs's type give it, or the builtin does.
    // A collection with an item set: a copy keeping the type that made it
    // (v = [1,2] : Vect 2 Int; v 0 = 3 is still a Vect 2 Int).
    fn assign(&mut self, collection: &V, key: &V, value: V) -> Result<V> {
        let c = self.force(collection)?;
        let declared = self.declared_of(&c);
        let made = self.assign_item(collection, key, value)?;
        if let Some(t) = declared {
            let m = self.force(&made)?;
            if matches!(&*m, Value::Nil | Value::Cons(..)) && self.declared_of(&m).is_none() {
                self.remember_type(&m, t);
                return Ok(m);
            }
        }
        Ok(made)
    }
    fn assign_item(&mut self, collection: &V, key: &V, value: V) -> Result<V> {
        if !self.attachments.is_empty() {
            let with = Rc::new(Value::Native(Native { kind: NativeKind::Named("intrinsics.with".into()), arity: 3 }, vec![]));
            let c = self.force(collection)?;
            if let Some(step) = self.joined_call(&with, &[c, key.clone(), value.clone()])? {
                return match step {
                    Step::Val(v) => Ok(v),
                    Step::Tail(e, env) => self.eval(&e, &env),
                };
            }
        }
        self.with(collection, key, value)
    }
    // A field added to a record: refused where a record type made it, which
    // keeps that type's fields.
    fn new_field(&mut self, record: &V, name: &str) -> Result<()> {
        let Some(t) = self.declared_of(record) else { return Ok(()) };
        let Value::Record(slots) = &*t else { return Ok(()) };
        let Value::Record(fields) = &**record else { return Ok(()) };
        // (Its fields as declared, not the name it was written by.)
        let mut parts = vec![];
        for (k, x) in slots.clone() {
            parts.push(format!("{} : {}", show::key_source(&k), show::render(self, &x, false)?));
        }
        let shown = format!("[{}]", parts.join(", "));
        let keys: Vec<String> = fields.iter().map(|(k, _)| k.to_string()).collect();
        let hint = match crate::error::did_you_mean(name, &keys) {
            Some(near) => format!("did you mean '{near}'?"),
            None => format!("a record its type made keeps its fields; copy it to add one: [_: record, {name}: value]"),
        };
        Err(mistyped(format!("{shown} has no field '{name}'")).hint(hint))
    }
    pub fn with(&mut self, collection: &V, key: &V, value: V) -> Result<V> {
        let c = self.force(collection)?;
        let k = match self.force(key) {
            // (Changed where only the run knows, it is of the collection's
            // type still, not of the key's.)
            Err(e) if e.kind == Kind::Unknown && !spent(&e) => {
                return Err(if matches!(&*c, Value::Map(_)) || self.is_list(&c)? { typed::unknown_of(self.type_of(&c)?) } else { untyped(e) });
            }
            k => k?,
        };
        if let Value::Map(pairs) = &*c {
            let at = self.map_position(pairs, &k)?;
            let mut out = pairs.clone();
            match at {
                Some(i) => out.set(i, (pairs[i].0.clone(), self.assign_slot(&pairs[i].1, value)?)),
                None => out.push((k, value)),
            }
            return Ok(Rc::new(Value::Map(out)));
        }
        if let Value::Record(fields) = &*c {
            // (v 0 = ["x1", 22]: entry n replaced by a [key,value] pair, as v 0
            // reads it; a negative n counts from the end.)
            if let Value::Num(Numeric::Int(i), _) = &*self.force(&k)? {
                let len = fields.len() as i64;
                let i = i.to_i64().unwrap_or(i64::MAX);
                let n = if i < 0 { i + len } else { i };
                if n < 0 || n >= len {
                    return Err(mistyped(format!("the record has no entry {i}")).hint(format!("it has {len}")));
                }
                let n = n as usize;
                // (A static run words it as the checker does: the key is
                // written in the pair, a field no check could know else.)
                if self.checking.is_some() {
                    let written = match &*value {
                        Value::Thunk(_, Some(w)) => Some(bare_block(&w.expr)),
                        _ => None,
                    };
                    let literal = written.as_ref().is_some_and(|e| matches!(&**e, Expr::List { v, .. } if v.len() == 2 && matches!(&*v[0], Expr::Str(_))));
                    if !literal {
                        let x = self.force(&value)?;
                        let other_list = self.is_list(&x)? && self.elements(&x)?.len() != 2;
                        if !matches!(&*x, Value::Record(_)) && !other_list {
                            return Err(mistyped("a record's entry is replaced by a pair whose key is written here, as in [\"x1\", 22]").hint("write the key, or use a HashMap for keys known only when it runs"));
                        }
                        let given = self.checker_type(&x)?;
                        return Err(mistyped(format!("an entry is a [key,value] pair, as reading it gives: [\"x1\", 22], not {given}")));
                    }
                }
                let pair = if self.is_list(&value)? { self.elements(&value)? } else { vec![] };
                let key = match pair.first() {
                    Some(x) if pair.len() == 2 => match &*self.force(x)? {
                        Value::Str(..) => Some(self.text_of(x)?),
                        _ => None,
                    },
                    _ => None,
                };
                let Some(key) = key else {
                    return err("an entry is a [key,value] pair, as reading it gives: [\"x1\", 22]");
                };
                if let Some(other) = fields.iter().enumerate().position(|(j, (f, _))| j != n && **f == *key) {
                    return err(format!("the record already has a field '{key}' (entry {other})"));
                }
                let mut out = fields.clone();
                let mut bound = self.bound_keys(&c);
                let (old, held) = out[n].clone();
                if *old == *key {
                    let is_bound = bound.contains(&old);
                    out[n].1 = self.assign_field(&held, pair[1].clone(), is_bound)?;
                } else {
                    // (A record its type made keeps that type's fields.)
                    self.new_field(&c, &key)?;
                    out[n] = (key.as_str().into(), pair[1].clone());
                    bound.retain(|b| *b != old);
                    bound.push(key.as_str().into());
                }
                let made = Rc::new(Value::Record(out));
                self.mark_bound(&made, bound);
                if let Some(t) = self.declared_of(&c) {
                    self.remember_type(&made, t);
                }
                return Ok(made);
            }
            let name = self.text_of(&k).map_err(|_| runtime("a record's field is set by its name"))?;
            let mut out = fields.clone();
            // (A copy keeps which fields are bound; a new field is bound, as
            // assignment binds.)
            let mut bound = self.bound_keys(&c);
            let declared = self.declared_of(&c);
            match out.iter().position(|(f, _)| **f == *name) {
                Some(i) => {
                    let slot = out[i].1.clone();
                    let held = bound.iter().any(|k| **k == *name);
                    out[i].1 = self.assign_field(&slot, value, held)?;
                }
                None => {
                    self.new_field(&c, &name)?;
                    out.push((name.as_str().into(), value));
                    bound.push(name.as_str().into());
                }
            }
            let made = Rc::new(Value::Record(out));
            self.mark_bound(&made, bound);
            // (A copy keeps the type that made the record.)
            if let Some(t) = declared {
                self.remember_type(&made, t);
            }
            return Ok(made);
        }
        if !self.is_list(&c)? {
            return err("indexed assignment expects an existing list or record");
        }
        let text = matches!(&*c, Value::Str(..));
        let k = match self.enumeration_index(&k)? {
            Some(i) => int(i),
            None => k,
        };
        // (Code given a name it binds replaces that item with name = value,
        // code.x = v: the items after it see it.)
        if let (false, Value::Str(..)) = (text, &*k) {
            let name = self.text_of(&k)?;
            if let (Some((at, _, simple)), Some((e, env))) = (self.code_binding(&c, &name)?, self.given(&value)) {
                if !simple {
                    return err(format!("code binds {name} with a pattern; replace the item: code {at} = (...)"));
                }
                let item = rc(Expr::StmDef { name: name.as_str().into(), clauses: vec![Clause { params: vec![], body: e, guard: None }], declared: false });
                return self.replace_item(&c, at, &item, &env);
            }
        }
        // (An item replaced by a binding, code 0 = (x = 10), runs as the
        // code's items do, and the items after it run again.)
        // (So does any item replacing one after a binding, which it may read:
        // edited 1 = x * 3 after x = 10.)
        if let (false, Value::Num(Numeric::Int(i), _), Some((e, env))) = (text, &*k, self.given(&value)) {
            if let Some(at) = i.to_i64().filter(|i| *i >= 0) {
                if item_binds(&bare_block(&e)) || self.binds_before(&c, at as usize)? {
                    return self.replace_item(&c, at as usize, &bare_block(&e), &env);
                }
            }
        }
        // (A list's item at a place from its start: the cells before it
        // copied, the rest shared, so an endless list is read no further.)
        if let (false, Value::Num(Numeric::Int(i), _)) = (text, &*k) {
            if let Some(at) = i.to_i64().filter(|i| *i >= 0) {
                let mut before = vec![];
                let mut cur = c.clone();
                loop {
                    let Some((h, t)) = self.cell(&cur)? else { return err(format!("index {} out of range", i)) };
                    if before.len() as i64 == at {
                        let item = self.assign_slot(&h, value)?;
                        let mut out = cons(item, t);
                        for x in before.into_iter().rev() {
                            out = cons(x, out);
                        }
                        return Ok(out);
                    }
                    before.push(h);
                    cur = t;
                }
            }
        }
        // (Several places, given a list of them: each set in turn.)
        if let (false, Value::Nil | Value::Cons(..)) = (text, &*k) {
            let indices = self.elements(&k)?;
            for i in &indices {
                let i = self.force(i)?;
                if !matches!(&*i, Value::Num(Numeric::Int(_), _)) && self.enumeration_index(&i)?.is_none() {
                    return err("list assignment needs integer indices or enumeration values");
                }
            }
            if !self.is_list(&value)? {
                return err("multi-index assignment needs a list of values");
            }
            let values = self.elements(&value)?;
            if indices.len() != values.len() {
                return err("index count does not match value count");
            }
            let mut out = c.clone();
            for (i, v) in indices.into_iter().zip(values) {
                out = self.with(&out, &i, v)?;
            }
            return Ok(out);
        }
        let mut items = self.elements(&c)?;
        match &*k {
            Value::Num(Numeric::Int(i), _) => {
                let n = items.len() as i64;
                let at = i.to_i64().map(|i| if i < 0 { i + n } else { i }).filter(|i| *i >= 0 && *i < n);
                let Some(at) = at else { return err(format!("index {} out of range", i)) };
                let slot = items[at as usize].clone();
                items[at as usize] = self.assign_slot(&slot, value)?;
            }
            Value::Str(..) => {
                let name = self.text_of(&k)?;
                if items.is_empty() {
                    return Ok(Rc::new(Value::Record(vec![(name.as_str().into(), value)])));
                }
                let mut last = None;
                for (n, item) in items.iter().enumerate() {
                    let item = self.force(item)?;
                    let pair = if self.is_list(&item)? { self.elements(&item)? } else { vec![] };
                    if pair.len() != 2 {
                        return err("association assignment expects [string,value] pairs");
                    }
                    if self.text_of(&pair[0])? == name {
                        last = Some((n, pair[0].clone(), pair[1].clone()));
                    }
                }
                // (The pair's value keeps its slot's type, as an item does.)
                match last {
                    Some((n, key, old)) => items[n] = list_of(vec![key, self.assign_slot(&old, value)?]),
                    None => items.push(list_of(vec![k.clone(), value])),
                }
            }
            Value::Nil | Value::Cons(..) => {
                let indices = self.elements(&k)?;
                let values = self.elements(&value)?;
                if indices.len() != values.len() {
                    return err(format!("{} indices need {} values (got {})", indices.len(), indices.len(), values.len()));
                }
                let n = items.len() as i64;
                for (i, v) in indices.iter().zip(values) {
                    let Value::Num(Numeric::Int(i), _) = &*self.force(i)? else { return err("list assignment needs integer indices or enumeration values") };
                    let at = i.to_i64().map(|i| if i < 0 { i + n } else { i }).filter(|i| *i >= 0 && *i < n);
                    let Some(at) = at else { return err(format!("index {} out of range", i)) };
                    let slot = items[at as usize].clone();
                    items[at as usize] = self.assign_slot(&slot, v)?;
                }
            }
            _ => return err("list assignment needs an integer index or a nullary variant from an enumeration"),
        }
        if text {
            let mut s = String::new();
            let mut all = true;
            for x in &items {
                match &*self.force(x)? {
                    Value::Char(ch) => s.push(*ch),
                    _ => all = false,
                }
            }
            if all {
                return Ok(string(&s));
            }
        }
        Ok(list_of(items))
    }

    // ---- lists and text

    // A step of a run, where what no scope reaches any more is freed.
    fn turn(&mut self) -> Result<()> {
        self.tick()?;
        if crate::collect::due() {
            let selects = self.selects()?;
            crate::collect::collect(self.checking.is_none(), selects, &mut self.record_code);
        }
        Ok(())
    }
    // One step of the run's budget, if it has one.
    fn tick(&mut self) -> Result<()> {
        // (Ctrl+C in a REPL's evaluation stops it there, the static check
        // before it as well as the run: the flag stays until the REPL takes it.)
        if INTERRUPTED.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(interrupted());
        }
        if let Some(b) = &mut self.budget {
            if *b == 0 || self.stdout.len() > 1 << 22 {
                // (Past the check's budget, the value being computed is one
                // only the run knows, of a type of its own: what uses it is
                // checked on, once a statement; past that, it is not known.)
                if let Some(c) = &mut self.checking {
                    if c.bounded == 0 && !c.spent && *b == 0 {
                        c.spent = true;
                        *b = check_steps().unwrap_or(0) / 10;
                        return Err(Error::new(Kind::Unknown, "the check's budget is spent here", None).of(Fault::Spent));
                    }
                    return Err(self.unknown());
                }
                return Err(runtime("the run's step budget is spent").of(Fault::Spent));
            }
            *b -= 1;
        }
        Ok(())
    }

    // A list's first cell: its head and tail, or None when it is empty.
    pub fn cell(&mut self, v: &V) -> Result<Option<(V, V)>> {
        self.tick()?;
        // (A named subtype's value is its base's list: Name = String.)
        let v = self.base_value(v)?;
        Ok(match &*v {
            Value::Nil => None,
            Value::Cons(h, t) => Some((h.clone(), t.clone())),
            Value::Str(s, at) => {
                let rest = &s[*at..];
                match rest.chars().next() {
                    None => None,
                    Some(c) => Some((Rc::new(Value::Char(c)), Rc::new(Value::Str(s.clone(), at + c.len_utf8())))),
                }
            }
            Value::Range(lo, step, n) => Some((num(range_item(lo, step, *n)?), Rc::new(Value::Range(lo.clone(), step.clone(), n + 1)))),
            // (A record is the list of its [key, value] pairs, as a HashMap is.)
            Value::Map(pairs) => return self.cell(&list_of(pairs.iter().map(|(k, x)| list_of(vec![k.clone(), x.clone()])).collect())),
            Value::Record(fields) => fields.split_first().map(|((k, x), rest)| (list_of(vec![string(k), x.clone()]), Rc::new(Value::Record(rest.to_vec())))),
            _ => return err(format!("expected a list, got {}", self.type_name(&v))),
        })
    }
    // A cons's tail: a list (a String, a record, a HashMap, a named one), or
    // a type of lists.
    fn listy_tail(&mut self, tail: &V) -> Result<V> {
        self.tail_list(tail)?.map_err(|v| self.no_tail(&v))
    }
    fn no_tail(&mut self, v: &V) -> Error {
        runtime(format!("cons tail expected a list, got {}", self.type_name(v)))
    }
    // (Err: the value, no list.)
    fn tail_list(&mut self, tail: &V) -> Result<std::result::Result<V, V>> {
        let v = self.force(tail)?;
        if matches!(&*v, Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..) | Value::Record(_) | Value::Map(_) | Value::Type(_)) || self.is_list(&v)? {
            return Ok(Ok(v));
        }
        Ok(Err(v))
    }
    // Whether :: here is the list's own constructor (or not bound yet), so a
    // written list is the list it writes rather than its expansion.
    fn prelude_cons(&mut self, env: &Env) -> Result<bool> {
        let Some(b) = env.get("::") else { return Ok(true) };
        Ok(matches!(&*self.force(&b)?, Value::Native(Native { kind: NativeKind::Named(n), .. }, a) if a.is_empty() && &**n == "intrinsics.cons"))
    }
    pub fn is_list(&mut self, v: &V) -> Result<bool> {
        let v = self.base_value(v)?;
        Ok(matches!(&*v, Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..)))
    }
    pub fn elements(&mut self, v: &V) -> Result<Vec<V>> {
        let mut out = vec![];
        let mut cur = v.clone();
        while let Some((h, t)) = self.cell(&cur)? {
            out.push(h);
            cur = t;
        }
        Ok(out)
    }
    // A value's text, when it is text or a list of Chars no longer than a
    // bound (one longer, or endless, stays a list).
    pub fn short_text(&mut self, v: &V) -> Result<Option<String>> {
        let mut out = String::new();
        let mut cur = v.clone();
        for _ in 0..100_000 {
            let c = self.force(&cur)?;
            match &*c {
                Value::Nil => return Ok(Some(out)),
                // (A String, or what Chars go before: 'a' :: "bc".)
                Value::Str(s, at) => return Ok(Some(out + &s[*at..])),
                Value::Cons(h, t) => match &*self.force(h)? {
                    Value::Char(ch) => {
                        out.push(*ch);
                        cur = t.clone();
                    }
                    _ => return Ok(None),
                },
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    // A list's text where every item is a Char, read to its end (a String
    // tail included); None where an item is not.
    pub fn whole_text(&mut self, v: &V) -> Result<Option<String>> {
        let mut out = String::new();
        let mut cur = self.force(v)?;
        loop {
            self.tick()?;
            match &*cur {
                Value::Nil => return Ok(Some(out)),
                Value::Str(s, at) => {
                    out.push_str(&s[*at..]);
                    return Ok(Some(out));
                }
                Value::Cons(h, t) => {
                    let (h, t) = (h.clone(), t.clone());
                    match &*self.force(&h)? {
                        Value::Char(ch) => out.push(*ch),
                        _ => return Ok(None),
                    }
                    cur = self.force(&t)?;
                }
                _ => return Ok(None),
            }
        }
    }

    // The text a program's own to String clauses give a value, if one takes it.
    pub fn own_text(&mut self, v: &V) -> Result<Option<String>> {
        let key = FnKey::Native("to".into());
        if !self.attachments.contains_key(&key) {
            return Ok(None);
        }
        let to = Rc::new(Value::Native(Native { kind: NativeKind::Named("to".into()), arity: 2 }, vec![]));
        let Some(step) = self.joined_call(&to, &[type_named("String"), v.clone()])? else { return Ok(None) };
        let made = match step {
            Step::Val(x) => x,
            Step::Tail(x, env) => self.eval(&x, &env)?,
        };
        let made = self.force(&made)?;
        if !self.is_list(&made)? && !matches!(&*made, Value::Str(..)) {
            let t = self.type_of(&made)?;
            let shown = crate::show::render(self, &t, false)?;
            return err(format!("to String gave {shown}, not a String"));
        }
        self.text_of(&made).map(Some)
    }

    pub fn text_of(&mut self, v: &V) -> Result<String> {
        let v = self.base_value(v)?;
        if let Value::Str(s, at) = &*v {
            return Ok(s[*at..].to_string());
        }
        // (Read as it goes: [0..] is no String at its first item.)
        let mut out = String::new();
        let mut cur = v.clone();
        while let Some((x, rest)) = self.cell(&cur)? {
            let x = self.force(&x)?;
            match &*x {
                Value::Char(c) => out.push(*c),
                _ => return err("expected a String"),
            }
            cur = rest;
        }
        Ok(out)
    }

    // Its truth as this path of the check takes it, where only the run
    // knows it: each operand of && is a condition of its own.
    fn truth(&mut self, v: &V) -> Result<bool> {
        match self.truthy(v) {
            Err(e) if e.kind == Kind::Unknown && self.checking.is_some() => self.decide_truth(&e, None).ok_or_else(|| untyped(e)),
            r => r,
        }
    }
    pub fn truthy(&mut self, v: &V) -> Result<bool> {
        // (A named value is as its base is: Money 0 is zero.)
        let v = self.base_value(v)?;
        if let Value::Io(_) | Value::Pending(_) = &*v {
            return Err(runtime("an action is not a condition").hint("run it first: `x <- action`"));
        }
        Ok(match &*v {
            Value::Bool(b) => *b,
            Value::Num(Numeric::Float(f), _) => *f != 0.0 && !f.is_nan(),
            Value::Num(Numeric::Complex(re, im), _) => {
                let (re, im) = ((**re).clone(), (**im).clone());
                self.truthy(&num(re))? || self.truthy(&num(im))?
            }
            Value::Num(n, _) => !numbers::is_zero(n),
            Value::Nil => false,
            Value::Str(s, at) => *at < s.len(),
            Value::Record(f) => !f.is_empty(),
            Value::Map(p) => !p.is_empty(),
            Value::Pointer(p) => p.address != 0,
            _ => true,
        })
    }

    // ---- patterns

    pub fn matches(&mut self, p: &Pattern, v: &V, env: &Env, binds: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        // (A static run decides a typed pattern on a value only the run knows
        // by the value's type.)
        // (A value known to be a list that is not [] is a head and a tail:
        // x :: xs takes it, each of the list's item type.)
        if let (Some(_), Pattern::Cons { head, tail, .. }) = (&self.checking, p) {
            if let Some((h, t)) = self.typed_cons(v)? {
                return Ok(self.matches(head, &h, env, binds)? && self.matches(tail, &t, env, binds)?);
            }
        }
        if self.checking.is_some() {
            let typed = match p {
                Pattern::Constr { tag, args, typed: true, .. } if args.len() == 1 => env.get(tag).map(|t| (t, &args[0])),
                Pattern::Schema { type_, value, .. } if matches!(&**type_, Expr::Var(_)) => match &**type_ {
                    Expr::Var(n) => env.get(n).map(|t| (t, &**value)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((t, inner)) = typed {
                let t = self.force(&t)?;
                // (A refinement given a value only the run knows takes it as
                // its ascription does: where its condition is shown. One of
                // several clauses may not take it, see pattern_member.)
                let only = self.checking.as_ref().is_some_and(|c| c.constraining);
                if only && matches!(&*t, Value::Type(_)) && self.refines(&t)? && matches!(self.force(v), Err(ref e) if e.kind == Kind::Unknown && e.term.is_some()) {
                    return match self.ascribe(&t, v.clone()) {
                        Ok(x) => self.matches(inner, &x, env, binds),
                        Err(e) if e.fault == Fault::Outside => Ok(false),
                        Err(e) => Err(e),
                    };
                }
                if matches!(&*t, Value::Type(_)) {
                    if let Some(r) = self.typed_member(&t, v)? {
                        return match r {
                            Some(x) => self.matches(inner, &x, env, binds),
                            None => Ok(false),
                        };
                    }
                }
            }
            if self.typed_apart(p, v, env)? {
                return Ok(false);
            }
        }
        match p {
            Pattern::Wildcard => Ok(true),
            Pattern::Var(n) => {
                binds.push((n.clone(), v.clone()));
                Ok(true)
            }
            Pattern::Int(k) => {
                let x = self.force(v)?;
                Ok(matches!(&*x, Value::Num(n, _) if numbers::equal(n, &Numeric::Int(k.clone()))))
            }
            Pattern::Float(k) => {
                let x = self.force(v)?;
                Ok(matches!(&*x, Value::Num(n, _) if numbers::equal(n, &Numeric::Float(*k))))
            }
            Pattern::Bool(b) => match self.force(v) {
                // (One only the run knows is True or False, the same to each
                // pattern of a path.)
                Err(e) if e.kind == Kind::Unknown && e.typed.as_ref().is_some_and(|t| self.is_bool_type(t)) => match self.decide_truth(&e, Some(self.given_site(p, v))) {
                    Some(truth) => Ok(truth == *b),
                    None => Err(e),
                },
                x => Ok(matches!(&*x?, Value::Bool(y) if y == b)),
            },
            Pattern::Char(c) => {
                let x = self.force(v)?;
                Ok(matches!(&*x, Value::Char(y) if y == c))
            }
            Pattern::Str(s) => {
                if !self.is_list(v)? {
                    return Ok(false);
                }
                Ok(self.text_of(v).is_ok_and(|t| *t == **s))
            }
            Pattern::List(ps) => {
                // (A written list pattern is its expansion, read through the
                // :: bound here.)
                if !ps.is_empty() && !self.prelude_cons(env)? {
                    let expanded = ps.iter().rev().fold(Pattern::List(vec![]), |tail, p| Pattern::Cons { head: Box::new(p.clone()), tail: Box::new(tail), op: None });
                    return self.matches(&expanded, v, env, binds);
                }
                // (On a record, names take its fields: [x,y] = [x = 1, y = 2].)
                let x = self.force(v)?;
                if let Value::Record(fields) = &*x {
                    if ps.is_empty() {
                        return Ok(fields.is_empty());
                    }
                    for q in ps {
                        let Pattern::Var(n) = q else { return Ok(false) };
                        match fields.iter().rev().find(|(k, _)| k == n) {
                            Some((_, f)) => binds.push((n.clone(), f.clone())),
                            None => return Ok(false),
                        }
                    }
                    return Ok(true);
                }
                let mut cur = v.clone();
                for q in ps {
                    if !self.is_list(&cur)? {
                        return Ok(false);
                    }
                    let Some((h, t)) = self.cell(&cur)? else { return Ok(false) };
                    if !self.matches(q, &h, env, binds)? {
                        return Ok(false);
                    }
                    cur = t;
                }
                Ok(self.is_list(&cur)? && self.cell(&cur)?.is_none())
            }
            // (An operator's pattern takes apart what the operator is bound
            // to: x :+ y after (:+) = MkP is MkP x y, and x :: xs a list's
            // cell unless :: is bound to a constructor.)
            Pattern::Cons { head, tail, op } => {
                let name: &str = op.as_deref().unwrap_or("::");
                let made_by = match env.get(name).map(|b| self.force(&b)).transpose()? {
                    Some(b) => match &*b {
                        Value::Native(Native { kind: NativeKind::Constructor { tag, .. }, .. }, applied) if applied.is_empty() => Some(tag.clone()),
                        Value::Native(Native { kind: NativeKind::Named(n), .. }, applied) if applied.is_empty() && &**n == "intrinsics.cons" => None,
                        _ => return err(format!("'{name}' is not a constructor, so it cannot take a value apart")),
                    },
                    None => None,
                };
                let tag: Option<Rc<str>> = made_by.or_else(|| op.clone());
                match tag {
                    None => {
                        if !self.is_list(v)? {
                            return Ok(false);
                        }
                        let Some((h, t)) = self.cell(v)? else { return Ok(false) };
                        Ok(self.matches(head, &h, env, binds)? && self.matches(tail, &t, env, binds)?)
                    }
                    Some(tag) => {
                        let x = self.force(v)?;
                        match &*x {
                            Value::Variant { tag: t, fields, .. } if *t == tag && fields.len() == 2 => {
                                let (a, b) = (fields[0].clone(), fields[1].clone());
                                Ok(self.matches(head, &a, env, binds)? && self.matches(tail, &b, env, binds)?)
                            }
                            _ => Ok(false),
                        }
                    }
                }
            }
            Pattern::As { left, right } => Ok(self.matches(left, v, env, binds)? && self.matches(right, v, env, binds)?),
            Pattern::Range { lo, hi } => {
                let x = self.force(v)?;
                Ok(matches!(&*x, Value::Num(Numeric::Int(n), _) if n >= lo && n <= hi))
            }
            Pattern::RecPat(entries) => {
                let x = self.force(v)?;
                let Value::Record(fields) = &*x else { return Ok(false) };
                for (key, name) in entries {
                    if &**key == "_" {
                        let rest: Vec<(Rc<str>, V)> = fields.iter().filter(|(k, _)| !entries.iter().any(|(e, _)| e == k)).cloned().collect();
                        if &**name != "_" {
                            binds.push((name.clone(), Rc::new(Value::Record(rest))));
                        }
                        continue;
                    }
                    match fields.iter().rev().find(|(k, _)| k == key) {
                        Some((_, f)) => {
                            if &**name != "_" {
                                binds.push((name.clone(), f.clone()));
                            }
                        }
                        None => return Ok(false),
                    }
                }
                Ok(true)
            }
            Pattern::TypeBind { name, value } => {
                // (A lowercase name is the type it is bound to, a type, a
                // function (its type) or a list or record of types; else a
                // type variable.)
                if let Some(bound) = env.get(name) {
                    let b = self.force(&bound)?;
                    if matches!(&*b, Value::Type(_) | Value::Closure { .. } | Value::Clauses(..) | Value::Native(..)) || matches!(&*b, Value::Nil | Value::Cons(..) | Value::Record(_)) && self.is_type_value(&b)? {
                        let schema = Pattern::Schema { type_: var(name), value: value.clone(), written_first: None };
                        return self.matches(&schema, v, env, binds);
                    }
                }
                if &**name != "_" {
                    let t = self.type_of(v)?;
                    // (One an earlier argument gave is of that type: a 2 after
                    // a [1,"a"] of List a.)
                    match binds.iter().find(|(m, _)| m == name).map(|(_, first)| first.clone()) {
                        Some(first) if self.is_type_value(&first)? => {
                            if !self.within(&t, &first)? {
                                return Ok(false);
                            }
                        }
                        _ => binds.push((name.clone(), t)),
                    }
                }
                self.matches(value, v, env, binds)
            }
            Pattern::Schema { type_, value, .. } if free_head(type_).is_some_and(|h| env.get(&h).is_none() && !binds.iter().any(|(n, _)| *n == h)) => {
                // (Given a value that is no type, t is the head of its type:
                // (x : t a) given Some 1 binds t to Option.)
                let given = match self.force(v) {
                    Err(e) if e.kind == Kind::Unknown => false,
                    x => matches!(&*x?, Value::Type(_)),
                };
                if !given {
                    let mut takes = 0;
                    let mut head = parser::bare_type(type_);
                    while let Expr::App { f, .. } = &*head.clone() {
                        takes += 1;
                        head = f.clone();
                    }
                    let Some((head, _)) = self.head_of(v, takes)? else { return Ok(false) };
                    let Some(head) = head else { return self.matches(value, v, env, binds) };
                    binds.push((free_head(type_).unwrap(), head));
                    return self.matches(p, v, env, binds);
                }
                // (The same written as a lambda's parameter: t x -> ... is
                // (x : t), t free.)
                let mut args = vec![];
                let mut head = parser::bare_type(type_);
                while let Expr::App { f, a, .. } = &*head.clone() {
                    let Some(p) = expr_pattern(&parser::bare_type(a)) else { return Ok(false) };
                    args.insert(0, p);
                    head = f.clone();
                }
                args.push((**value).clone());
                let Expr::Var(tag) = &*head else { return Ok(false) };
                self.type_apart(tag, &args, v, env, binds)
            }
            // (A record type whose fields name free type variables binds each
            // to its field's type: (v : [x = t]) given [x = 1] binds t to Int.)
            Pattern::Schema { type_, value, .. } if matches!(&*parser::bare_type(type_), Expr::Record { v, .. } if v.iter().any(|(_, x)| matches!(&**x, Expr::Var(n) if lower(n) && env.get(n).is_none() && !binds.iter().any(|(m, _)| m == n)))) => {
                let Expr::Record { v: slots, .. } = &*parser::bare_type(type_) else { unreachable!() };
                let x = self.force(v)?;
                let Value::Record(fields) = &*x else { return Ok(false) };
                let fields = fields.clone();
                for (k, t) in slots {
                    let Some((_, f)) = fields.iter().rev().find(|(n, _)| n == k) else { return Ok(false) };
                    match &**t {
                        Expr::Var(n) if lower(n) && env.get(n).is_none() => {
                            let found = self.type_of(f)?;
                            if let Some((_, bound)) = binds.iter().rev().find(|(m, _)| m == n) {
                                let bound = bound.clone();
                                if !self.equal(&bound, &found)? {
                                    return Ok(false);
                                }
                            } else {
                                binds.push((n.clone(), found));
                            }
                        }
                        _ => {
                            let want = self.eval(t, env)?;
                            if self.pattern_member(&want, f)?.is_none() {
                                return Ok(false);
                            }
                        }
                    }
                }
                self.matches(value, v, env, binds)
            }
            Pattern::Schema { type_, value, .. } => {
                // (A lowercase name the type leaves unbound captures the value's type.)
                // (On a record, the names of a list pattern take its fields:
                // ([x] : [t]) given [x = 1] reads x.)
                let shaped = match &**value {
                    Pattern::List(ps) if ps.iter().all(|p| matches!(p, Pattern::Var(_))) => match &*self.force(v)? {
                        Value::Record(fields) => {
                            let mut items = vec![];
                            for p in ps {
                                let Pattern::Var(n) = p else { unreachable!() };
                                match fields.iter().rev().find(|(k, _)| k == n) {
                                    Some((_, f)) => items.push(f.clone()),
                                    None => return Ok(false),
                                }
                            }
                            Some(list_of(items))
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(ok) = self.capture(type_, shaped.as_ref().unwrap_or(v), env, binds)? {
                    return Ok(ok && self.matches(value, v, env, binds)?);
                }
                let mut args = vec![];
                let mut head = parser::bare_type(type_);
                while let Expr::App { f, a, .. } = &*head.clone() {
                    args.insert(0, parser::bare_type(a));
                    head = f.clone();
                }
                if let Expr::Var(name) = &*head {
                    if let Some(ok) = self.type_binding(name, &args, value, v, env, binds)? {
                        return Ok(ok);
                    }
                }
                // (A free name within the type, (List (List a)) xs, is a type
                // variable, which takes any value, bound for the clause.)
                let here = scope(Some(env), false);
                for (n, x) in binds.iter() {
                    here.put(n.clone(), x.clone());
                }
                let mut free = vec![];
                type_variables(type_, false, &mut free);
                for n in free {
                    if here.get(&n).is_none() {
                        let variable = type_named(&n);
                        binds.push((n.clone(), variable.clone()));
                        here.set(&n, variable);
                    }
                }
                // (A _ written as the type's item or field is any type, as it
                // is a type's argument: (v : [items : [_, Int]]).)
                here.set(" any", type_named("_"));
                let t = self.eval(&any_items(type_), &here)?;
                match self.pattern_member(&t, v)? {
                    Some(x) => self.matches(value, &x, env, binds),
                    None => Ok(false),
                }
            }
            Pattern::Constr { tag, args, typed: true, .. } => {
                // ((Box t) x: as the typed pattern (x : Box t).)
                let (types, last) = args.split_at(args.len() - 1);
                // (A type a capitalized function computes, (xs : Pairs n a),
                // takes a value made as that type, its arguments as written;
                // with its arguments all known, any value of the type it
                // computes. An argument still unknown matches nothing else.)
                if let Some(head) = env.get(tag) {
                    let function = match &*self.force(&head)? {
                        Value::Clauses(cf, a) if a.is_empty() && cf.arity == types.len() && cf.arity > 0 && cf.name == *tag => Some(cf.clone()),
                        _ => None,
                    };
                    if let Some(cf) = function {
                        let x = self.force(v)?;
                        let written = self.declared_of(&x).and_then(|t| self.written_type(&t)).filter(|(name, w, _)| name == tag && w.len() == types.len());
                        if let Some((_, written, _)) = written {
                            let mut taken = binds.clone();
                            let mut fits = true;
                            for (p, a) in types.iter().zip(&written) {
                                if !self.matches(p, a, env, &mut taken)? {
                                    fits = false;
                                    break;
                                }
                            }
                            if fits {
                                *binds = taken;
                                return self.matches(&last[0], v, env, binds);
                            }
                        }
                        let mut unknown = false;
                        for p in types {
                            if let Pattern::Var(n) = p {
                                unknown |= !binds.iter().any(|(m, _)| m == n) && self.type_variable_name(n, env)?;
                            }
                        }
                        // (Else a function of lists is run backwards: the
                        // clause whose result describes the value gives its
                        // arguments.)
                        if unknown {
                            let Some(found) = self.run_backwards(&cf, v, 0)? else { return Ok(false) };
                            for (p, x) in types.iter().zip(found) {
                                match p {
                                    Pattern::Wildcard => {}
                                    Pattern::Var(n) if !binds.iter().any(|(m, _)| m == n) && self.type_variable_name(n, env)? => binds.push((n.clone(), x)),
                                    _ => {
                                        let Ok(e) = assignment_key(p) else { return Ok(false) };
                                        let here = scope(Some(env), false);
                                        for (n, y) in binds.iter() {
                                            here.set(n, y.clone());
                                        }
                                        let wanted = self.eval(&e, &here)?;
                                        if !self.same_index(&wanted, &x)? {
                                            return Ok(false);
                                        }
                                    }
                                }
                            }
                            return self.matches(&last[0], v, env, binds);
                        }
                    }
                }
                let written: Option<Vec<E>> = types.iter().map(|p| match p {
                    Pattern::Wildcard => Some(rc(Expr::Placeholder)),
                    _ => assignment_key(p).ok(),
                }).collect();
                if let Some(written) = written {
                    if let Some(ok) = self.type_binding(tag, &written, &last[0], v, env, binds)? {
                        return Ok(ok);
                    }
                    // (A free name within an argument, List (List a), is a type
                    // variable, which takes any value, bound for the clause.)
                    for w in written.iter().filter(|w| !matches!(&***w, Expr::Var(_))) {
                        let mut free = vec![];
                        type_variables(w, false, &mut free);
                        for n in free {
                            if !binds.iter().any(|(m, _)| *m == n) && self.type_variable_name(&n, env)? {
                                binds.push((n.clone(), type_named(&n)));
                            }
                        }
                    }
                }
                let head = self.lookup(tag, env)?;
                if let Value::Type(ty) = &*self.force(&head)? {
                    if let (Some(step), 3) = (ty.counts, args.len()) {
                        return self.counted_match(step, &args[0], &args[1], &args[2], v, env, binds);
                    }
                    // (An indexed family's pattern reads the value's indices.)
                    if let Some(f) = &ty.family {
                        if f.def.variants.iter().any(|v| v.result.is_some()) && args.len() == f.def.parameters.len() + 1 {
                            let f = f.clone();
                            return self.indexed_match(&f, &args[..args.len() - 1], &args[args.len() - 1], v, env, binds);
                        }
                    }
                }
                let mut t = self.lookup(tag, env)?;
                let (types, value) = args.split_at(args.len() - 1);
                for a in types {
                    let arg = match a {
                        Pattern::Wildcard => type_named("_"),
                        // (A name an earlier parameter bound is its value: copy n (xs : SizedInts n).)
                        Pattern::Var(n) => match binds.iter().rev().find(|(m, _)| m == n) {
                            Some((_, x)) => x.clone(),
                            None => self.lookup(n, env).unwrap_or_else(|_| type_named("_")),
                        },
                        Pattern::Constr { tag, args, .. } if args.is_empty() => self.lookup(tag, env)?,
                        Pattern::Int(k) => num(Numeric::Int(k.clone())),
                        _ => type_named("_"),
                    };
                    t = self.apply_value(&t, arg)?;
                }
                match self.pattern_member(&t, v)? {
                    Some(x) => self.matches(&value[0], &x, env, binds),
                    None => Ok(false),
                }
            }
            // (A pattern headed by a free name takes a type apart: t x given
            // List Int binds t to List and x to Int; t1 n t2, Vect 3 Float.)
            Pattern::Constr { tag, args, head: true, .. } if env.get(tag).is_none() && !binds.iter().any(|(n, _)| n == tag) => {
                self.type_apart(tag, args, v, env, binds)
            }
            Pattern::Constr { tag, args, .. } => {
                let bound = env.get(tag);
                let bound = match bound {
                    Some(b) => Some(self.force(&b)?),
                    None => None,
                };
                // (A value of a declared type only the run knows is one of its
                // constructors, whichever this path takes.)
                if self.checking.is_some() && matches!(bound.as_deref(), Some(Value::Variant { family: Some(_), .. } | Value::Native(Native { kind: NativeKind::Constructor { family: Some(_), .. }, .. }, _))) {
                    if let Err(e) = self.force(v) {
                        if e.kind == Kind::Unknown && !spent(&e) {
                            if let Some(made) = self.constructed(&e) {
                                return self.matches(p, &made, env, binds);
                            }
                        }
                    }
                }
                // (So does a type applied to types alone, the type it makes:
                // List Int takes typeOf [1,2,3], Pairs Int typeOf [1,2].)
                if let Some(b) = bound.clone().filter(|_| !args.is_empty()) {
                    let family = matches!(&*b, Value::Type(_)) || matches!(&*b, Value::Clauses(cf, a) if a.is_empty() && upper(&cf.name));
                    let given = self.force(v)?;
                    if family && matches!(&*given, Value::Type(_) | Value::Nil | Value::Cons(..)) && self.is_type_value(&given)? {
                        let mut types = vec![];
                        for a in args {
                            let Pattern::Constr { tag: n, args: inner, .. } = a else { break };
                            let Some(x) = env.get(n).filter(|_| inner.is_empty()) else { break };
                            if !self.is_type_value(&x)? {
                                break;
                            }
                            types.push(x);
                        }
                        if types.len() == args.len() {
                            let mut t = b.clone();
                            for x in types {
                                t = self.apply_value(&t, x)?;
                            }
                            return Ok(self.equal(&t, &given)? || self.within(&given, &t)?);
                        }
                    }
                }
                match bound.as_deref() {
                    // A name bound to a value that is no constructor matches that value.
                    // (A type's bare name matches each type within it, as <=
                    // compares types: Number takes Int.)
                    Some(Value::Type(_)) if args.is_empty() => {
                        let b = bound.clone().unwrap();
                        let given = self.force(v)?;
                        if !matches!(&*given, Value::Type(_) | Value::Nil | Value::Cons(..)) || !self.is_type_value(&given)? {
                            return Ok(false);
                        }
                        Ok(self.equal(&b, &given)? || self.within(&given, &b)?)
                    }
                    Some(Value::Nil) | Some(Value::Num(_, _)) | Some(Value::Bool(_)) | Some(Value::Str(..)) if args.is_empty() => {
                        let b = bound.clone().unwrap();
                        self.equal(&b, v)
                    }
                    // (A function is taken apart by the intrinsics that build
                    // one: Lambda ps b, one clause's patterns and body as code;
                    // Union fs, several clauses' one-clause functions.)
                    // (A natural number is S k, read as (n : UInt) converts:
                    // k one less, a UInt.)
                    Some(Value::Native(Native { kind: NativeKind::Named(n), .. }, applied)) if applied.is_empty() && &**n == "intrinsics.successor" => {
                        if args.len() != 1 {
                            return err(format!("{} takes 1 field, not {}", tag, args.len()));
                        }
                        let x = self.base_value(v)?;
                        let natural = match &*x {
                            Value::Num(n, _) => numbers::cast_numeric("UInt", n, false).ok(),
                            _ => None,
                        };
                        match natural {
                            Some(Numeric::Int(k)) if !k.is_zero() => {
                                let less = typed_num(Numeric::Int(k.sub(&BigInt::from_i64(1))), Some("UInt".into()));
                                self.matches(&args[0], &less, env, binds)
                            }
                            _ => Ok(false),
                        }
                    }
                    // (The list's own constructor, by another name: Link x
                    // rest after Link = Cons.)
                    Some(Value::Native(Native { kind: NativeKind::Named(n), .. }, applied)) if applied.is_empty() && &**n == "intrinsics.cons" && args.len() == 2 => {
                        let cons = Pattern::Cons { head: Box::new(args[0].clone()), tail: Box::new(args[1].clone()), op: None };
                        self.matches(&cons, v, env, binds)
                    }
                    // (A union of types is Union of its members; a refinement
                    // Refine of its type and its condition.)
                    Some(Value::Native(Native { kind: NativeKind::Named(n), .. }, applied)) if applied.is_empty() && matches!(&**n, "intrinsics.union" | "intrinsics.refine") && matches!(&*self.force(v)?, Value::Type(_)) => {
                        let mut x = self.force(v)?;
                        // (A named one is what it names: Positive = (n : Int) | n > 0.)
                        if let Value::Type(t) = &*x {
                            if let Some(base) = t.family.as_ref().and_then(|f| f.base.clone()) {
                                let b = self.force(&base)?;
                                if matches!(&*b, Value::Type(_)) {
                                    x = b;
                                }
                            }
                        }
                        let Value::Type(t) = &*x else { unreachable!() };
                        let intersection = matches!(t.refine.as_deref(), Some(Value::Native(Native { kind: NativeKind::Named(c), .. }, _)) if &**c == "$intersection");
                        let fields = match (&**n, &t.refine) {
                            ("intrinsics.union", None) if t.choices.len() > 1 => vec![list_of(t.choices.clone())],
                            ("intrinsics.refine", Some(cond)) if t.choices.len() == 1 && !intersection => vec![t.choices[0].clone(), cond.clone()],
                            _ => return Ok(false),
                        };
                        if fields.len() != args.len() {
                            return Ok(false);
                        }
                        for (q, f) in args.iter().zip(&fields) {
                            if !self.matches(q, f, env, binds)? {
                                return Ok(false);
                            }
                        }
                        Ok(true)
                    }
                    Some(Value::Native(Native { kind: NativeKind::Named(n), .. }, applied)) if applied.is_empty() && (&**n == "intrinsics.lambda" || &**n == "intrinsics.union") => {
                        let x = self.force(v)?;
                        if !Engine::callable(&x) {
                            return Ok(false);
                        }
                        let fields = if &**n == "intrinsics.lambda" { self.clause_of(&x)? } else { self.clauses_of(&x)? };
                        let Some(fields) = fields else { return Ok(false) };
                        if fields.len() != args.len() {
                            return Ok(false);
                        }
                        for (q, f) in args.iter().zip(&fields) {
                            if !self.matches(q, f, env, binds)? {
                                return Ok(false);
                            }
                        }
                        Ok(true)
                    }
                    // (A type's pattern around a value is written (x : Int);
                    // (Int x), the type first, is no pattern: a type takes
                    // only its parameters, a list or record of types none.)
                    Some(b) if !args.is_empty() && (matches!(b, Value::Type(t) if type_arity(t) < args.len()) || matches!(b, Value::Cons(..) | Value::Record(_)) && self.is_type_value(bound.as_ref().unwrap())?) => {
                        let shown = Pattern::Constr { tag: tag.clone(), args: args.clone(), typed: true, head: false };
                        Err(runtime("a typed pattern writes its type after the value").hint(format!("write {}", crate::printer::pattern_source(&shown))))
                    }
                    _ => {
                        // (A name bound to a constructor is that constructor:
                        // after NewBox = Box, NewBox x takes a Box apart.)
                        let tag = match bound.as_deref() {
                            Some(Value::Native(Native { kind: NativeKind::Constructor { tag: t, .. }, .. }, applied)) if applied.is_empty() => t,
                            Some(Value::Variant { tag: t, fields, .. }) if fields.is_empty() => t,
                            _ => tag,
                        };
                        let x = self.force(v)?;
                        // (A type as written takes apart as written: Pairs n a
                        // takes Pairs 3 Int.)
                        if let Some((name, written, _)) = self.written_type(&x) {
                            if name == *tag && written.len() == args.len() && !args.is_empty() {
                                for (q, a) in args.iter().zip(&written) {
                                    if !self.matches(q, a, env, binds)? {
                                        return Ok(false);
                                    }
                                }
                                return Ok(true);
                            }
                        }
                        match &*x {
                            Value::Variant { tag: t, fields, .. } if t == tag && fields.len() != args.len() => {
                                let n = fields.len();
                                err(format!("{} takes {} field{}, not {}", tag, n, if n == 1 { "" } else { "s" }, args.len()))
                            }
                            Value::Variant { tag: t, fields, .. } if t == tag && fields.len() == args.len() => {
                                let fields = fields.clone();
                                for (q, f) in args.iter().zip(&fields) {
                                    if !self.matches(q, f, env, binds)? {
                                        return Ok(false);
                                    }
                                }
                                Ok(true)
                            }
                            // (A constructor applied to types is a type: to
                            // (Mod7 Int) takes it apart as it would a value;
                            // so is any type given its arguments: List t
                            // takes List Int.)
                            Value::Type(ty) if &ty.name == tag && ty.arguments.len() == args.len() && !args.is_empty() => {
                                let fields = ty.arguments.clone();
                                for (q, f) in args.iter().zip(&fields) {
                                    if !self.matches(q, f, env, binds)? {
                                        return Ok(false);
                                    }
                                }
                                Ok(true)
                            }
                            _ => Ok(false),
                        }
                    }
                }
            }
            Pattern::Guarded { .. } => err("a guarded pattern needs a clause"),
        }
    }

    // typeOf a list: the list of its items' types, made as it is read ([1,"a"]
    // gives [Int,String]); one whose cells come again repeats its type (ones =
    // 1 :: ones gives [Int..]). Cells already made are followed at once, so
    // such a list gives one; a tail still to compute is typed when read.
    // (made holds each cell met, so no other takes its address meanwhile.)
    fn item_types(&mut self, list: V, made: Rc<std::cell::RefCell<HashMap<usize, (V, V)>>>) -> Result<V> {
        let mut first: Option<V> = None;
        let mut open: Option<V> = None;
        let link = |first: &mut Option<V>, open: &mut Option<V>, x: V| match open.take() {
            Some(t) => {
                if let Value::Thunk(cell, _) = &*t {
                    *cell.borrow_mut() = Thunk::Done(x);
                }
            }
            None => *first = Some(x),
        };
        let mut rest = list;
        loop {
            // (Cells come again only through tails already known: a tail
            // still to compute starts afresh, so an endless list holds none.)
            if first.is_some() && !ready(&rest, 0) {
                let tail = rest.clone();
                link(&mut first, &mut open, deferred(move |e| e.item_types(tail, Default::default())));
                break;
            }
            let spine = self.force(&rest)?;
            let key = Rc::as_ptr(&spine) as *const u8 as usize;
            let known = made.borrow().get(&key).map(|(_, out)| out.clone());
            if let Some(k) = known {
                link(&mut first, &mut open, k);
                break;
            }
            match self.cell(&spine)? {
                None => {
                    link(&mut first, &mut open, nil());
                    break;
                }
                Some((h, t)) => {
                    let tail = Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Busy), None));
                    let out = cons(self.part_type(&h), tail.clone());
                    made.borrow_mut().insert(key, (spine.clone(), out.clone()));
                    link(&mut first, &mut open, out);
                    open = Some(tail);
                    rest = t;
                }
            }
        }
        Ok(first.unwrap())
    }
    // [T..]: a list of a type that is its own tail, T repeated. Told without
    // evaluating the tail, as far as it is known.
    pub fn repeated_type(&mut self, v: &V) -> Result<Option<V>> {
        let Value::Cons(head, tail) = &**v else { return Ok(None) };
        let mut tail = tail.clone();
        for _ in 0..64 {
            // (A tree reads a name by applying what gives it.)
            if matches!(&*tail, Value::Thunk(cell, _) if matches!(&*cell.borrow(), Thunk::Tree(..))) && self.is_type_value(head)? {
                tail = self.reference(&tail)?;
            }
            if Rc::ptr_eq(&tail, v) {
                return Ok(if self.is_type_value(head)? { Some(head.clone()) } else { None });
            }
            let next = match &*tail {
                Value::Thunk(cell, _) => match &*cell.borrow() {
                    Thunk::Done(x) => Some(x.clone()),
                    Thunk::Tail(x) => Some(x.clone()),
                    Thunk::Pending(e, env) => match &**e {
                        Expr::Var(n) => env.get(n),
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            };
            match next {
                Some(x) => tail = x,
                None => return Ok(None),
            }
        }
        Ok(None)
    }
    // ---- monads: instances of map, >>=, <*>, return and throw

    // The monad a value belongs to, by name: IO, List, or its variant type.
    fn monad_head(&mut self, v: &V) -> Option<Rc<str>> {
        match &**v {
            Value::Io(_) => Some("IO".into()),
            Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..) => Some("List".into()),
            Value::Variant { family: Some(f), .. } => Some(f.name.clone()),
            _ => None,
        }
    }
    // m >>= f: through m's monad, f's results made in the same monad; one on
    // an undecided value waits for a context to decide it.
    fn bind(&mut self, m: &V, f: V) -> Result<V> {
        let m = self.force(m)?;
        if let Value::Pending(_) = &*m {
            return Ok(Rc::new(Value::Pending(Rc::new(Pending::Bind(m, f)))));
        }
        let Some(target) = self.monad_head(&m) else {
            let t = self.type_of(&m)?;
            return Err(mistyped(format!("a statement in a do-block, or the left of '>>=' or '>>', must be an action or a monadic value, not {}", show::render(self, &t, false)?)));
        };
        if let Value::Io(_) = &*m {
            // (What it yields is its last step's: found, when asked, from a
            // continuation that ignores what m yields; else some a.)
            let (g, n) = (f.clone(), m.clone());
            let result = deferred(move |e| {
                let ignores = matches!(&*e.force(&g)?, Value::Clauses(cf, a) if a.is_empty() && cf.clauses.len() == 1 && matches!(cf.clauses[0].params.as_slice(), [Pattern::Wildcard]));
                let _ = &n;
                let given = if ignores { Some(nil()) } else { None };
                let found = match given {
                    Some(x) => {
                        let next = e.apply_value(&g, x)?;
                        e.yields(&next, 0)?
                    }
                    None => None,
                };
                Ok(found.unwrap_or_else(|| type_named("a")))
            });
            let Step::Val(v) = self.typed_action(result, move |e| {
                // (What m yields is referenced before f takes it: x <- m is
                // m >>= x -> ..., and return (c + 0) reads c as it runs.)
                let r = e.run_io(m.clone())?;
                // (What only the run knows is passed on as it is.)
                let r = match e.reference(&r) {
                    Err(met) if met.kind == Kind::Unknown && !spent(&met) => r,
                    known => known?,
                };
                let g = e.force(&f)?;
                if !Engine::callable(&g) {
                    let t = e.type_of(&g)?;
                    return Err(mistyped(format!("'>>=' needs a function on its right, not {}", show::render(e, &t, false)?)).hint("to run it after the left side, discarding that value, use `>>`"));
                }
                let next = e.apply_value(&f, r)?;
                Ok(IoStep::Then(e.in_monad(&next, "IO")?))
            }) else { unreachable!() };
            return Ok(v);
        }
        let k = Rc::new(Value::Native(Native { kind: NativeKind::Named("$in_monad".into()), arity: 3 }, vec![f, string(&target)]));
        if &*target == "List" {
            let mut out = vec![];
            for x in self.elements(&m)? {
                let ys = self.apply_value(&k, x)?;
                out.extend(self.elements(&ys)?);
            }
            return Ok(list_of(out));
        }
        match self.instance(">>=", &[m.clone(), k])? {
            Some(v) => Ok(v),
            None => Err(runtime(format!("no >>= instance for {target}")).hint("define one, such as `Some x >>= f = f x`")),
        }
    }
    // A value in the target monad: an undecided one made there, any other
    // as it is, which must be one of the monad's.
    fn in_monad(&mut self, v: &V, target: &str) -> Result<V> {
        let made = self.realize(v, target)?;
        let made = self.force(&made)?;
        if self.monad_head(&made).as_deref() == Some(target) {
            return Ok(made);
        }
        // (Some n is an Option whatever n is.)
        let t = match self.type_of(&made) {
            Err(e) if e.kind == Kind::Unknown => match self.monad_head(&made) {
                Some(head) => type_named(&head),
                None => return Err(e),
            },
            t => t?,
        };
        let what = if target == "IO" { "an action".to_string() } else { format!("{} {target} value", if "AEIOU".contains(&target[..1]) { "an" } else { "a" }) };
        Err(mistyped(format!("the last statement of a do-block, or what '>>=' is given, must be {what}, not {}", show::render(self, &t, false)?)).hint(if target == "IO" { "end the chain or block with an action, such as `return x`".to_string() } else { format!("give {what}, such as `return x`") }))
    }
    // An undecided value made in a monad (return by that monad's instance);
    // a decided one is itself.
    pub fn realize(&mut self, v: &V, target: &str) -> Result<V> {
        let m = self.force(v)?;
        let Value::Pending(p) = &*m else { return Ok(m) };
        let (method, x) = match &**p {
            Pending::Bind(inner, f) => {
                let made = self.realize(inner, target)?;
                return self.bind(&made, f.clone());
            }
            Pending::Return(x) => ("return", x.clone()),
            Pending::Throw(x) => ("throw", x.clone()),
            Pending::Call(cf, args, choices) => {
                let (cf, args, choices) = (cf.clone(), args.clone(), choices.clone());
                return self.chosen_overload(&cf, &args, &choices, target);
            }
        };
        match (target, method) {
            ("IO", "return") => Ok(io_value(move |_| Ok(IoStep::Done(x.clone())))),
            ("IO", _) => Ok(io_value(move |e| {
                let text = show::render(e, &x, true)?;
                Err(runtime(text).of_run())
            })),
            ("List", "return") => Ok(list_of(vec![x])),
            ("List", _) => Ok(nil()),
            _ => {
                let fns = self.instances.get(method).cloned().unwrap_or_default();
                for f in fns.iter().rev() {
                    if self.instance_head(f)?.as_deref() == Some(target) {
                        let g = self.force(f)?;
                        return self.apply_value(&g, x);
                    }
                }
                Err(runtime(format!("no {method} instance for {target}")).hint(if method == "throw" { "define one, such as `throw _ = None`" } else { "define one, such as `return = Some`" }))
            }
        }
    }
    // The names the program's scope binds, the prelude's among them (for
    // completion).
    pub fn bound_names(&self) -> Vec<String> {
        let mut out = vec![];
        let mut s = Some(self.program.clone());
        while let Some(sc) = s {
            out.extend(sc.order().iter().map(|n| n.to_string()));
            s = sc.parent.clone();
        }
        out
    }
    // The value the program's scope binds to a name.
    pub fn bound_value(&self, name: &str) -> Option<V> {
        self.program.get(name)
    }
    // Whether a value is a module an import gave.
    pub fn is_module(&self, v: &V) -> bool {
        self.modules.values().any(|m| Rc::ptr_eq(m, v))
    }
    // A method's instances, oldest first.
    pub fn instances_of(&self, method: &str) -> Vec<V> {
        self.instances.get(method).cloned().unwrap_or_default()
    }
    // A type of lists: a list of types ([], [Int], [Int..]), List a, or a
    // union of them.
    fn list_shaped(&mut self, t: &V) -> Result<bool> {
        let t = self.force(t)?;
        Ok(match &*t {
            Value::Nil => true,
            Value::Cons(h, _) => {
                let h = h.clone();
                self.is_type_value(&h)?
            }
            Value::Type(u) if u.family.is_none() && &*u.name == "List" && u.arguments.len() == 1 => true,
            Value::Type(u) if !u.choices.is_empty() && u.refine.is_none() => {
                for c in u.choices.clone() {
                    if !self.list_shaped(&c)? {
                        return Ok(false);
                    }
                }
                true
            }
            _ => false,
        })
    }
    // Whether a value is one of a type of lists, unfolding the type as the
    // value is read: met again on the same cell (a list that is its own
    // tail, an endless range), it belongs, as its unfoldings never end.
    fn shape_member(&mut self, t: &V, v: &V, met: &mut HashSet<(usize, String)>) -> Result<bool> {
        let t = self.force(t)?;
        let x = self.force(v)?;
        let at = match &*x {
            Value::Range(_, step, _) => format!("range {}", show::render(self, &num(step.clone()), false)?),
            _ => format!("{}", Rc::as_ptr(&x) as *const u8 as usize),
        };
        let key = (Rc::as_ptr(&t) as *const u8 as usize, at);
        match &*t {
            Value::Type(u) if !u.choices.is_empty() && u.refine.is_none() => {
                if met.contains(&key) {
                    return Ok(true);
                }
                met.insert(key.clone());
                for c in u.choices.clone() {
                    if self.shape_member(&c, &x, met)? {
                        return Ok(true);
                    }
                }
                met.remove(&key);
                Ok(false)
            }
            Value::Type(u) if u.family.is_none() && &*u.name == "List" && u.arguments.len() == 1 => {
                if met.contains(&key) {
                    return Ok(true);
                }
                if !self.is_list(&x)? {
                    return Ok(false);
                }
                met.insert(key.clone());
                let fits = match self.cell(&x)? {
                    None => true,
                    Some((h, rest)) => self.item_of(&u.arguments[0], &h)? && self.shape_member(&t, &rest, met)?,
                };
                if !fits {
                    met.remove(&key);
                }
                Ok(fits)
            }
            Value::Nil => Ok(self.is_list(&x)? && self.cell(&x)?.is_none()),
            Value::Cons(h, tail) => {
                let (h, tail) = (h.clone(), tail.clone());
                if !self.is_list(&x)? {
                    return Ok(false);
                }
                match self.cell(&x)? {
                    Some((y, rest)) => Ok(self.item_of(&h, &y)? && self.shape_member(&tail, &rest, met)?),
                    None => Ok(false),
                }
            }
            _ => self.item_of(&t, &x),
        }
    }
    // Whether a value is wholly one of a type (as isType reads it).
    fn item_of(&mut self, t: &V, v: &V) -> Result<bool> {
        if self.list_shaped(t)? {
            if let Value::Type(_) = &*self.force(t)? {
                return self.shape_member(t, v, &mut HashSet::new());
            }
        }
        // (A value that fails to convert, a template it does not fit by its
        // length or a list that is no association list for a HashMap, is
        // no member.)
        let made = match self.member(t, v) {
            Ok(Some(x)) => x,
            Ok(None) => return Ok(false),
            Err(e) if e.kind == Kind::Runtime => return Ok(false),
            Err(e) => return Err(e),
        };
        match self.settle(t, &made, 0, &mut HashSet::new()) {
            Ok(()) => Ok(true),
            Err(e) if e.kind == Kind::Runtime => Ok(false),
            Err(e) => Err(e),
        }
    }
    // A type of lists one step unfolded: None for [], else a head type and
    // the rest's type.
    fn unfold(&mut self, t: &V) -> Result<Vec<Option<(V, V)>>> {
        let t = self.force(t)?;
        Ok(match &*t {
            Value::Type(u) if !u.choices.is_empty() && u.refine.is_none() => {
                let mut out = vec![];
                for c in u.choices.clone() {
                    out.extend(self.unfold(&c)?);
                }
                out
            }
            Value::Type(u) if u.family.is_none() && &*u.name == "List" && u.arguments.len() == 1 => vec![None, Some((u.arguments[0].clone(), t.clone()))],
            Value::Nil => vec![None],
            Value::Cons(h, tail) => vec![Some((h.clone(), tail.clone()))],
            _ => vec![],
        })
    }
    // The union of types of lists unfolding meets, one value for the same members.
    fn union_made(&mut self, members: Vec<V>) -> V {
        if members.len() == 1 {
            return members[0].clone();
        }
        let key: Vec<usize> = members.iter().map(|m| Rc::as_ptr(m) as *const u8 as usize).collect();
        if let Some(u) = self.unions_made.get(&key) {
            return u.clone();
        }
        let u = Rc::new(Value::Type(Rc::new(TypeV { name: "".into(), arguments: vec![], family: None, choices: members, refine: None, counts: None, description: None, read: false })));
        self.unions_made.insert(key, u.clone());
        u
    }
    // Types of lists compare as they unfold: [] within an alternative [],
    // and a :: as within those whose head holds its head, its rest within
    // the union of their rests. A pair met again holds (List Int <= Seq
    // Int); one that fails is withdrawn.
    fn shape_within(&mut self, a: &V, b: &V, met: &mut HashSet<(usize, usize)>) -> Result<bool> {
        let (a, b) = (self.force(a)?, self.force(b)?);
        let key = (Rc::as_ptr(&a) as *const u8 as usize, Rc::as_ptr(&b) as *const u8 as usize);
        if met.contains(&key) {
            return Ok(true);
        }
        met.insert(key);
        let others = self.unfold(&b)?;
        let mut holds = true;
        for cell in self.unfold(&a)? {
            let Some((head, tail)) = cell else {
                if !others.iter().any(|o| o.is_none()) {
                    holds = false;
                    break;
                }
                continue;
            };
            let h = self.force(&head)?;
            let heads = match &*h {
                Value::Type(u) if !u.choices.is_empty() && u.refine.is_none() && !self.list_shaped(&h)? => u.choices.clone(),
                _ => vec![h.clone()],
            };
            for h in heads {
                let mut fits = vec![];
                for (oh, ot) in others.iter().flatten() {
                    if self.type_within(&h, oh, met)? {
                        fits.push(self.force(ot)?);
                    }
                }
                if fits.is_empty() {
                    holds = false;
                    break;
                }
                let rest = self.union_made(fits);
                if !self.shape_within(&tail, &rest, met)? {
                    holds = false;
                    break;
                }
            }
            if !holds {
                break;
            }
        }
        if !holds {
            met.remove(&key);
        }
        Ok(holds)
    }
    // An item type within another, either a type of lists unfolded.
    fn type_within(&mut self, a: &V, b: &V, met: &mut HashSet<(usize, usize)>) -> Result<bool> {
        if self.list_shaped(a)? && self.list_shaped(b)? {
            return self.shape_within(a, b, met);
        }
        self.within(a, b)
    }
    // A typed pattern gives its type all its parameters: (xs : List) is
    // no pattern, (xs : List _) is.
    fn type_parameters_given(&mut self, p: &Pattern, env: &Env) -> Result<()> {
        match p {
            Pattern::Constr { tag, args, typed: true, .. } if !args.is_empty() => {
                if let Some(b) = env.get(tag).filter(|b| ready(b, 0)) {
                    if let Value::Type(t) = &*self.force(&b)? {
                        let given = args.len() - 1;
                        let takes = type_arity(t);
                        if given < takes {
                            let shown = |q: &Pattern| match q {
                                Pattern::Var(n) => n.to_string(),
                                Pattern::Int(k) => k.to_string(),
                                Pattern::Constr { tag, args, .. } if args.is_empty() => tag.to_string(),
                                _ => "_".into(),
                            };
                            let all: Vec<String> = std::iter::once(tag.to_string()).chain(args[..given].iter().map(shown)).chain((0..takes - given).map(|_| "_".to_string())).collect();
                            let mut e = crate::error::Error::new(Kind::Type, format!("{tag} takes {takes} type parameter{}; a type is given all of them", if takes == 1 { "" } else { "s" }), None);
                            e = e.hint(format!("(x : {})", all.join(" ")));
                            return Err(e);
                        }
                    }
                }
                for a in args {
                    self.type_parameters_given(a, env)?;
                }
                Ok(())
            }
            // (A name bound to a function heads no pattern: it would call it.)
            Pattern::Constr { tag, head: true, .. } if env.get(tag).is_some_and(|b| matches!(&*b, Value::Closure { .. } | Value::Clauses(..))) => {
                Err(runtime(format!("{tag} is a function, not data: a pattern cannot call it")))
            }
            Pattern::Constr { args, .. } => args.iter().try_for_each(|a| self.type_parameters_given(a, env)),
            Pattern::List(ps) => ps.iter().try_for_each(|a| self.type_parameters_given(a, env)),
            Pattern::Cons { head, tail, .. } => {
                self.type_parameters_given(head, env)?;
                self.type_parameters_given(tail, env)
            }
            Pattern::As { left, right } => {
                self.type_parameters_given(left, env)?;
                self.type_parameters_given(right, env)
            }
            _ => Ok(()),
        }
    }
    // A type value taken apart by a pattern headed by a free name: the
    // name binds the type's head, the patterns after it its arguments.
    // The head of a value's type that takes n arguments or more, and how many
    // more (Option of Some 1; Result, one more, for f a); no head where it is
    // undecided (return 1, a value only the run knows). None: no such type.
    fn head_of(&mut self, v: &V, n: usize) -> Result<Option<(Option<V>, usize)>> {
        let head = match self.force(v) {
            Ok(x) => match &*x {
                Value::Pending(_) => return Ok(Some((None, 0))),
                Value::Io(_) => Some(type_named("IO")),
                Value::Nil | Value::Cons(..) | Value::Range(..) | Value::Str(..) => Some(type_named("List")),
                Value::Variant { family: Some(f), .. } => Some(typed::family_type(f)),
                _ => {
                    let t = self.type_of(&x)?;
                    applied_to(&t)
                }
            },
            Err(e) if e.kind == Kind::Unknown => {
                let Some(t) = e.0.typed.map(|t| self.decided_type(&t)) else { return Ok(Some((None, 0))) };
                if takes_any(&t) || !matches!(&*t, Value::Type(u) if !u.name.starts_with('?')) {
                    return Ok(Some((None, 0)));
                }
                applied_to(&t)
            }
            Err(e) => return Err(e),
        };
        let takes = |t: &V| if let Value::Type(u) = &**t { type_arity(u) } else { 0 };
        Ok(head.filter(|t| takes(t) >= n).map(|t| (Some(t.clone()), takes(&t) - n)))
    }
    fn type_apart(&mut self, tag: &Rc<str>, args: &[Pattern], v: &V, env: &Env, binds: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        let x = self.force(v)?;
        let (head, arguments) = if let Some((name, written, made)) = self.written_type(&x) {
            let _ = made;
            (type_named(&name), written)
        } else {
            match &*x {
                Value::Type(t) if !t.arguments.is_empty() => (Rc::new(Value::Type(Rc::new(TypeV { name: t.name.clone(), arguments: vec![], family: t.family.clone(), choices: t.choices.clone(), refine: t.refine.clone(), counts: t.counts, description: None, read: false }))), t.arguments.clone()),
                _ => return Ok(false),
            }
        };
        if arguments.len() != args.len() {
            return Ok(false);
        }
        binds.push((tag.clone(), head));
        for (p, a) in args.iter().zip(&arguments) {
            if !self.matches(p, a, env, binds)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
    // The type an instance makes: its constructor's, or its result's head.
    fn instance_head(&mut self, f: &V) -> Result<Option<Rc<str>>> {
        let v = self.force(f)?;
        Ok(match &*v {
            Value::Native(Native { kind: NativeKind::Constructor { family: Some(fam), .. }, .. }, _) => Some(fam.name.clone()),
            Value::Variant { family: Some(fam), .. } => Some(fam.name.clone()),
            Value::Clauses(..) | Value::Closure { .. } => crate::describe::result_head(self, &v, 1),
            _ => None,
        })
    }
    // The newest instance of a method that takes these arguments, applied.
    fn instance(&mut self, method: &str, args: &[V]) -> Result<Option<V>> {
        let fns = self.instances.get(method).cloned().unwrap_or_default();
        for f in fns.iter().rev() {
            let g = self.force(f)?;
            match &*g {
                Value::Clauses(cf, applied) if applied.len() + args.len() >= cf.arity => {
                    let take = cf.arity - applied.len();
                    let mut given = applied.clone();
                    given.extend(args[..take].iter().cloned());
                    let Some(step) = self.try_clauses(cf, &given)? else { continue };
                    let mut r = match step {
                        Step::Val(v) => v,
                        Step::Tail(e, env) => self.eval(&e, &env)?,
                    };
                    for a in &args[take..] {
                        r = self.apply_value(&r, a.clone())?;
                    }
                    return Ok(Some(r));
                }
                _ => {
                    let mut r = g.clone();
                    for a in args {
                        r = self.apply_value(&r, a.clone())?;
                    }
                    return Ok(Some(r));
                }
            }
        }
        Ok(None)
    }

    // -v: a number's negation, of its type; item by item over a list or a
    // record; a named value's under its name.
    fn negate(&mut self, v: &V) -> Result<V> {
        let x = self.arithmetic_value(v)?;
        match &*x {
            Value::Variant { family: Some(f), fields, .. } if f.base.is_some() && fields.len() == 1 => {
                let inner = self.negate(&fields[0])?;
                let t = Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments: vec![], family: Some(f.clone()), choices: vec![], refine: None, counts: None, description: None, read: false })));
                self.ascribe(&t, inner)
            }
            Value::Num(n, Some(t)) => {
                let made = numbers::cast_numeric(t, &numbers::negate(n), false)?;
                Ok(typed_num(made, Some(t.clone())))
            }
            Value::Num(n, None) => Ok(num(numbers::negate(n))),
            Value::Record(fields) => Ok(Rc::new(Value::Record(fields.iter().map(|(k, f)| {
                let f = f.clone();
                (k.clone(), deferred(move |e| e.negate(&f)))
            }).collect()))),
            _ if self.is_list(&x)? => Ok(deferred(move |e| {
                Ok(match e.cell(&x)? {
                    Some((h, t)) => cons(deferred(move |e| e.negate(&h)), deferred(move |e| e.negate(&t))),
                    None => nil(),
                })
            })),
            _ => err("negation expects numbers or numeric collections"),
        }
    }
    // A value of a type the program defines where arithmetic needs a number:
    // what its to instance makes, to Int else to Float (North + 1 is 1).
    fn arithmetic_value(&mut self, v: &V) -> Result<V> {
        let x = self.force(v)?;
        if !matches!(&*x, Value::Variant { family: Some(f), .. } if f.base.is_none()) {
            return Ok(x);
        }
        for t in ["Int", "Float"] {
            if let Some(made) = self.declared_conversion(&type_named(t), &x)? {
                return Ok(made);
            }
        }
        match &*x {
            Value::Variant { family: Some(f), .. } if symbol(&f.def) => Err(self.symbolic(f)),
            _ => Ok(x),
        }
    }
    // What a built-in given a symbol for a number fails with: a name with no
    // rule stopped it, so the term is finished (x + 1 stays x + 1). A static
    // run holds it as a number only the run knows.
    fn symbolic(&self, f: &Rc<Family>) -> Error {
        if self.checking.is_some() {
            return typed::symbol_number(&f.name);
        }
        runtime(format!("{} is a symbol, with no value to compute with", f.name)).named(f.name.clone())
    }
    // The failure of a native given a symbol where it takes a number, every
    // number it takes being known: the symbol's (sin x).
    fn stopped_by_symbol(&mut self, name: &str, args: &[V], failed: Error) -> Error {
        if failed.unbound() || failed.kind == Kind::Unknown {
            return failed;
        }
        let mut found = None;
        for (i, a) in args.iter().enumerate() {
            if Engine::takes_number(name, i) {
                match self.force(a) {
                    Ok(x) => if let Value::Variant { family: Some(f), .. } = &*x {
                        if symbol(&f.def) {
                            found.get_or_insert(f.clone());
                        }
                    },
                    Err(_) => return failed,
                }
            }
        }
        found.map_or(failed, |f| self.symbolic(&f))
    }
    // An operand of a type the program defines, met by one of another type,
    // converts the other through a to instance the program gave, and the
    // operator runs again: with to (Mod7 Int) (n : Int) = Mod7 n, Mod7 5 + 4
    // is Mod7 5 + Mod7 4. Both converting is ambiguous; neither leaves the
    // operator's own meaning.
    fn promote(&mut self, op: &str, l: &V, r: &V) -> Result<Option<V>> {
        let family = |v: &Value| match v {
            Value::Variant { family: Some(f), .. } if f.base.is_none() => Some(f.clone()),
            _ => None,
        };
        let (lf, rf) = (family(l), family(r));
        match (&lf, &rf) {
            (None, None) => return Ok(None),
            (Some(a), Some(b)) if Family::same(a, b) => return Ok(None),
            _ => {}
        }
        let left = if rf.is_some() { self.converted(l, r)? } else { None };
        let right = if lf.is_some() { self.converted(r, l)? } else { None };
        if let (Some(_), Some(_), Some(a), Some(b)) = (&left, &right, &lf, &rf) {
            return Err(runtime(format!("ambiguous: '{op}' could convert {} to {} or {} to {}", a.name, b.name, b.name, a.name)).hint(format!("convert one explicitly, as in `to {} x`", b.name)));
        }
        if left.is_none() && right.is_none() {
            return Ok(None);
        }
        let operator = self.lookup(op, &self.program.clone())?;
        let (a, b) = (left.unwrap_or_else(|| l.clone()), right.unwrap_or_else(|| r.clone()));
        Ok(Some(match self.apply2(&operator, a, b)? {
            Step::Val(v) => v,
            Step::Tail(e, env) => self.eval(&e, &env)?,
        }))
    }
    // What a program's to instance makes of v for other's type, written as
    // its constructor applied to its fields' types (to (Mod7 Int) 4), if it
    // has one. (Choosing the instance may meet a value again: there it is
    // not converted.)
    fn converted(&mut self, v: &V, other: &V) -> Result<Option<V>> {
        let Value::Variant { tag, fields, family: Some(family) } = &**other else { return Ok(None) };
        if self.converting >= 8 {
            return Ok(None);
        }
        let Some(variant) = family.def.variants.iter().find(|x| &x.tag == tag) else { return Ok(None) };
        let mut arguments = vec![];
        for (e, x) in variant.fields.iter().zip(fields) {
            let t = if family.def.parameters.is_empty() { self.eval(e, &family.env)? } else { self.type_of(x)? };
            arguments.push(self.force(&t)?);
        }
        let target = Rc::new(Value::Type(Rc::new(TypeV { name: tag.clone(), arguments, family: Some(family.clone()), choices: vec![], refine: None, counts: None, description: None, read: false })));
        let to = self.lookup("to", &self.prelude.clone())?;
        self.converting += 1;
        let r = self.apply_value(&to, target).and_then(|g| self.apply_value(&g, v.clone())).and_then(|x| self.force(&x));
        self.converting -= 1;
        match r {
            // (An instance giving a value of another type converts nothing.)
            Ok(x) => Ok(matches!(&*x, Value::Variant { family: Some(f), .. } if Family::same(f, family)).then_some(x)),
            Err(e) if e.kind == Kind::Runtime => Ok(None),
            Err(e) => Err(e),
        }
    }

    // The arguments of the clause of a function of lists whose result
    // describes v: each item a type variable binds or a type it is of, the
    // function's own call the rest, its parameters (Z, S k) built back.
    fn run_backwards(&mut self, cf: &Rc<ClauseFn>, v: &V, depth: usize) -> Result<Option<Vec<V>>> {
        if depth > 100_000 {
            return Ok(None);
        }
        'clauses: for c in cf.clauses.clone() {
            let names: Vec<Rc<str>> = c.params.iter().flat_map(pattern_names).collect();
            let mut vars: Vec<(Rc<str>, V)> = vec![];
            if !self.described(cf, &c.body, v, &names, &mut vars, depth)? {
                continue;
            }
            let mut found = vec![];
            for p in &c.params {
                match self.built_back(p, &vars, &cf.env)? {
                    Some(x) => found.push(x),
                    None => continue 'clauses,
                }
            }
            return Ok(Some(found));
        }
        Ok(None)
    }
    // Whether a clause's result, written as a list, describes v, binding the
    // clause's names (an unbound one is any type).
    fn described(&mut self, cf: &Rc<ClauseFn>, body: &E, v: &V, names: &[Rc<str>], vars: &mut Vec<(Rc<str>, V)>, depth: usize) -> Result<bool> {
        let body = bare_block(body);
        match &*body {
            Expr::List { v: items, .. } if !items.iter().any(item_binds) => {
                let mut rest = v.clone();
                for e in items {
                    let Some((h, t)) = self.cell(&rest)? else { return Ok(false) };
                    if !self.item_described(cf, e, &h, names, vars)? {
                        return Ok(false);
                    }
                    rest = t;
                }
                Ok(self.cell(&rest)?.is_none())
            }
            Expr::Binop { op, l, r, .. } if &**op == "::" => {
                let Some((h, t)) = self.cell(v)? else { return Ok(false) };
                Ok(self.item_described(cf, l, &h, names, vars)? && self.described(cf, r, &t, names, vars, depth)?)
            }
            _ => {
                // (The function's own call: run backwards on what is left.)
                let mut head = body.clone();
                let mut args = vec![];
                while let Expr::App { f, a, .. } = &*head.clone() {
                    args.insert(0, a.clone());
                    head = f.clone();
                }
                if !matches!(&*head, Expr::Var(n) if *n == cf.name) || args.len() != cf.arity {
                    return Ok(false);
                }
                let Some(found) = self.run_backwards(cf, v, depth + 1)? else { return Ok(false) };
                for (a, x) in args.iter().zip(found) {
                    if !self.unified(a, x, names, vars, &cf.env)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        }
    }
    fn item_described(&mut self, cf: &Rc<ClauseFn>, e: &E, x: &V, names: &[Rc<str>], vars: &mut Vec<(Rc<str>, V)>) -> Result<bool> {
        if let Expr::Var(n) = &**e {
            if names.contains(n) {
                let t = self.type_of(x)?;
                return self.unified(e, t, names, vars, &cf.env);
            }
        }
        let here = scope(Some(&cf.env), false);
        for (n, y) in vars.iter() {
            here.set(n, y.clone());
        }
        let t = self.eval(e, &here)?;
        self.is_type(&t, x)
    }
    // A clause's name meeting a value: bound to it, or compared.
    fn unified(&mut self, e: &E, x: V, names: &[Rc<str>], vars: &mut Vec<(Rc<str>, V)>, env: &Env) -> Result<bool> {
        if let Expr::Var(n) = &**e {
            if names.contains(n) {
                return match vars.iter().find(|(m, _)| m == n).map(|(_, y)| y.clone()) {
                    Some(y) => self.same_index(&y, &x),
                    None => {
                        vars.push((n.clone(), x));
                        Ok(true)
                    }
                };
            }
        }
        let here = scope(Some(env), false);
        for (n, y) in vars.iter() {
            here.set(n, y.clone());
        }
        let wanted = self.eval(e, &here)?;
        self.same_index(&wanted, &x)
    }
    // A parameter pattern built back from what its names were bound to.
    fn built_back(&mut self, p: &Pattern, vars: &[(Rc<str>, V)], env: &Env) -> Result<Option<V>> {
        Ok(Some(match p {
            Pattern::Var(n) => vars.iter().find(|(m, _)| m == n).map(|(_, y)| y.clone()).unwrap_or_else(|| type_named("_")),
            Pattern::Wildcard => type_named("_"),
            Pattern::Int(k) => num(Numeric::Int(k.clone())),
            Pattern::Constr { tag, args, typed: false, .. } => {
                let Some(mut f) = env.get(tag) else { return Ok(None) };
                for a in args {
                    let Some(x) = self.built_back(a, vars, env)? else { return Ok(None) };
                    f = self.apply_value(&f, x)?;
                }
                self.force(&f)?
            }
            _ => return Ok(None),
        }))
    }
    // Whether a name written in a type is a type variable: bound to nothing,
    // or to a value that is no type nor function (after a = 100, the a in
    // List a is free).
    fn type_variable_name(&mut self, n: &str, env: &Env) -> Result<bool> {
        let Some(v) = env.get(n) else { return Ok(true) };
        let x = self.force(&v)?;
        if Engine::callable(&x) || matches!(&*x, Value::Type(_)) {
            return Ok(false);
        }
        Ok(!(matches!(&*x, Value::Cons(..) | Value::Record(_)) && self.is_type_value(&x)?))
    }
    // (t a b) x where t's arguments hold free names: they bind what the value
    // gives (a family's arguments, a map's keys' and values' types, a list's
    // items' type), the rest compared; None for any other typed pattern.
    fn type_binding(&mut self, name: &Rc<str>, args: &[E], value: &Pattern, v: &V, env: &Env, binds: &mut Vec<(Rc<str>, V)>) -> Result<Option<bool>> {
        let Some(bound) = env.get(name) else { return Ok(None) };
        let bound = self.force(&bound)?;
        // (A length is a value: a name bound to a number is it. A type
        // position keeps a name bound to a type or function; any other name
        // the clause has not bound is free there.)
        let counted = matches!(&*bound, Value::Type(t) if t.counts.is_some());
        let mut open: Vec<Rc<str>> = vec![];
        for (i, a) in args.iter().enumerate() {
            let Expr::Var(n) = &**a else { continue };
            if !lower(n) || binds.iter().any(|(m, _)| m == n) {
                continue;
            }
            let variable = if counted && i == 0 {
                match env.get(n) {
                    Some(x) => !matches!(&*self.force(&x)?, Value::Num(..)),
                    None => true,
                }
            } else {
                self.type_variable_name(n, env)?
            };
            if variable {
                open.push(n.clone());
            }
        }
        let known = |n: &str, binds: &Vec<(Rc<str>, V)>| binds.iter().rev().find(|(m, _)| &**m == n).map(|(_, x)| x.clone()).or_else(|| if open.iter().any(|m| &**m == n) { None } else { env.get(n) });
        let free = |e: &E, binds: &Vec<(Rc<str>, V)>| matches!(&**e, Expr::Placeholder) || matches!(&**e, Expr::Var(n) if lower(n) && known(n, binds).is_none());
        if args.is_empty() || !args.iter().any(|a| free(a, binds)) {
            return Ok(None);
        }
        // (A type named as its constructor is bound to the constructor.)
        let ty = match &*bound {
            Value::Type(ty) => ty.clone(),
            Value::Native(Native { kind: NativeKind::Constructor { family: Some(f), .. }, .. }, applied) if applied.is_empty() && f.name == *name => {
                Rc::new(TypeV { name: name.clone(), arguments: vec![], family: Some(f.clone()), choices: vec![], refine: None, counts: None, description: None, read: false })
            }
            _ => return Ok(None),
        };
        // Each part: a free name binds it, another is compared.
        let take = |e: &mut Engine, a: &E, found: V, binds: &mut Vec<(Rc<str>, V)>| -> Result<bool> {
            match &**a {
                Expr::Placeholder => Ok(true),
                Expr::Var(n) if lower(n) && known(n, binds).is_none() => {
                    binds.push((n.clone(), found));
                    Ok(true)
                }
                _ => {
                    let here = scope(Some(env), false);
                    for (n, x) in binds.iter() {
                        here.put(n.clone(), x.clone());
                    }
                    let wanted = e.eval(a, &here)?;
                    e.same_index(&wanted, &found)
                }
            }
        };
        if let Some(f) = &ty.family {
            if !ty.arguments.is_empty() {
                return Ok(None);
            }
            let x = self.force(v)?;
            if !matches!(&*x, Value::Variant { family: Some(g), .. } if Family::same(g, f)) {
                return Ok(Some(false));
            }
            // (Each argument read only where it is used: _ reads none.)
            for (n, a) in args.iter().enumerate() {
                if matches!(&**a, Expr::Placeholder) {
                    continue;
                }
                let held = x.clone();
                let found = deferred(move |e| Ok(e.indices(&held)?.and_then(|i| i.get(n).cloned()).unwrap_or_else(|| type_named("_"))));
                if !take(self, a, found, binds)? {
                    return Ok(Some(false));
                }
            }
            return Ok(Some(self.matches(value, v, env, binds)?));
        }
        if ty.family.is_some() || !ty.arguments.is_empty() || !ty.choices.is_empty() || ty.counts.is_some() {
            return Ok(None);
        }
        match (&*ty.name, args.len()) {
            ("HashMap", 2) => {
                let x = self.force(v)?;
                let Value::Map(pairs) = &*x else { return Ok(Some(false)) };
                for (n, a) in args.iter().enumerate() {
                    let parts: Vec<V> = pairs.iter().map(|(k, w)| if n == 0 { k.clone() } else { w.clone() }).collect();
                    if free(a, binds) {
                        let found = self.union_of_types(&parts)?;
                        take(self, a, found, binds)?;
                        continue;
                    }
                    let here = scope(Some(env), false);
                    for (m, y) in binds.iter() {
                        here.set(m, y.clone());
                    }
                    let wanted = self.eval(a, &here)?;
                    for part in &parts {
                        if self.member(&wanted, part)?.is_none() {
                            return Ok(Some(false));
                        }
                    }
                }
                Ok(Some(self.matches(value, v, env, binds)?))
            }
            ("List", 1) => {
                // (A record is its pairs: [a = 1] is [["a", 1]].)
                let v = &self.as_pairs(v)?;
                if !self.is_list(v)? {
                    return Ok(Some(false));
                }
                if let Expr::Var(n) = &*args[0] {
                    let list = v.clone();
                    binds.push((n.clone(), deferred(move |e| {
                        if e.textual(&list)? {
                            return e.text_char(&list);
                        }
                        let items = e.elements(&list)?;
                        e.union_of_types(&items)
                    })));
                }
                Ok(Some(self.matches(value, v, env, binds)?))
            }
            _ => Ok(None),
        }
    }
    // A HashMap's entries, a record's fields (each keyed by its name), or an
    // association list's [key, value] pairs, keys read.
    fn associations(&mut self, v: &V) -> Result<Vec<(V, V)>> {
        let x = self.force(v)?;
        match &*x {
            Value::Map(pairs) => return Ok(pairs.to_vec()),
            Value::Record(fields) => return Ok(fields.iter().map(|(k, f)| (string(k), f.clone())).collect()),
            _ => {}
        }
        if !self.is_list(&x)? {
            return Err(runtime("a HashMap is made from an association list").hint("write its entries as [key,value] pairs: ([[\"a\", 1]] : HashMap _ _)"));
        }
        let mut out = vec![];
        for item in self.elements(&x)? {
            if !self.is_list(&item)? {
                return err("association entries must be [key,value] pairs");
            }
            let pair = self.elements(&item)?;
            if pair.len() != 2 {
                return err("association entries must have exactly two elements");
            }
            let key = self.force(&pair[0])?;
            out.push((key, pair[1].clone()));
        }
        Ok(out)
    }
    // Where a key is in a map's entries: found by its hash in a map of more
    // than a few, else by comparing each.
    fn map_position(&mut self, map: &Entries, key: &V) -> Result<Option<usize>> {
        let hash = if map.len() > 8 { self.key_hash(key)? } else { None };
        let Some(hash) = hash else { return self.key_among(map, 0..map.len(), key) };
        let mut places = map.places.take();
        let filled = self.fill_places(map, &mut places);
        let (mut found, mut at) = (Ok(None), hash);
        if filled.is_ok() {
            while let (Ok(None), Some(n)) = (&found, places.at.get(&at)) {
                found = self.key_among(map, [*n], key);
                at = at.wrapping_add(1);
            }
            if let Ok(None) = found {
                found = self.key_among(map, places.others.iter().copied(), key);
            }
        }
        map.places.replace(places);
        filled.and(found)
    }
    fn fill_places(&mut self, map: &Entries, places: &mut Places) -> Result<()> {
        while places.count < map.len() {
            match self.key_hash(&map[places.count].0)? {
                None => places.others.push(places.count),
                Some(mut at) => {
                    while places.at.contains_key(&at) {
                        at = at.wrapping_add(1);
                    }
                    places.at.insert(at, places.count);
                }
            }
            places.count += 1;
        }
        Ok(())
    }
    fn key_among(&mut self, map: &Entries, places: impl IntoIterator<Item = usize>, key: &V) -> Result<Option<usize>> {
        for n in places {
            if self.equal(&map[n].0, key)? {
                return Ok(Some(n));
            }
        }
        Ok(None)
    }
    // A number every key equal to this one has too, or None where there is
    // none (a type, a function, a key that fails): such a key is compared.
    fn key_hash(&mut self, key: &V) -> Result<Option<u64>> {
        let mut hash = Default::default();
        match self.hash_key(key, &mut hash) {
            // (A Float's bits end in zeros, and so does their hash.)
            Ok(true) => Ok(Some(hash.finish() ^ hash.finish() >> 32)),
            Err(e) if e.kind == Kind::Unknown => Err(e),
            _ => Ok(None),
        }
    }
    fn hash_key(&mut self, key: &V, hash: &mut FxHasher) -> Result<bool> {
        let v = self.base_value(key)?;
        match &*v {
            Value::Num(n, _) => {
                let Some(n) = numbers::hash(n) else { return Ok(false) };
                hash.write_u64(n);
            }
            // (As the number it equals.)
            Value::Char(c) => hash.write_u64((*c as u32 as f64).to_bits()),
            Value::Str(s, at) => s[*at..].chars().take(256).for_each(|c| hash.write_u64((c as u32 as f64).to_bits())),
            Value::Bool(b) => hash.write_u8(*b as u8),
            Value::Variant { tag, fields, .. } => {
                hash.write(tag.as_bytes());
                for f in fields {
                    if !self.hash_key(f, hash)? {
                        return Ok(false);
                    }
                }
            }
            // (An endless list's first items are its hash: comparing ends at
            // the first that differs.)
            Value::Nil | Value::Cons(..) | Value::Record(_) | Value::Map(_) => {
                let mut rest = v.clone();
                for _ in 0..256 {
                    let Some((x, xs)) = self.cell(&rest)? else { break };
                    if !self.hash_key(&x, hash)? {
                        return Ok(false);
                    }
                    rest = xs;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    // The one type of these values: theirs when they share one, else the
    // union of theirs.
    // (A value that fails has no type to add, as fail's is any: [fail "x",
    // 2] holds Ints.)
    fn union_of_types(&mut self, values: &[V]) -> Result<V> {
        let (mut types, mut failed) = (vec![], None);
        for x in values {
            // (Each is a step where an argument is typed: a large map's types
            // are not worked out whole.)
            if self.checking.as_ref().is_some_and(|c| c.typing) {
                self.tick()?;
            }
            let t = self.part_type(x);
            match self.force(&t) {
                Ok(t) => types.push(t),
                Err(e) if e.kind == Kind::Runtime => failed = failed.or(Some(e)),
                Err(e) => return Err(e),
            }
        }
        match failed {
            Some(e) if types.is_empty() => Err(e),
            _ => self.joined_types(types),
        }
    }
    // The one type of values of these types: the type they share, else
    // lists' joined (of one length item by item, [Int] and [String] giving
    // [Int | String], else a List of all their items), else their union.
    fn joined_types(&mut self, all: Vec<V>) -> Result<V> {
        let mut types: Vec<V> = vec![];
        for t in all {
            let mut seen = false;
            for u in &types {
                if self.equal(u, &t)? {
                    seen = true;
                    break;
                }
            }
            if !seen {
                types.push(t);
            }
        }
        if types.len() > 1 {
            let mut lists = vec![];
            for t in &types {
                let x = self.force(t)?;
                if !matches!(&*x, Value::Nil | Value::Cons(..)) || !self.is_type_value(&x)? {
                    break;
                }
                lists.push(self.elements(&x)?);
            }
            if lists.len() == types.len() {
                let n = lists[0].len();
                if lists.iter().all(|l| l.len() == n) {
                    let mut items = vec![];
                    for k in 0..n {
                        items.push(self.joined_types(lists.iter().map(|l| l[k].clone()).collect())?);
                    }
                    return Ok(list_of(items));
                }
                let item = self.joined_types(lists.concat())?;
                return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: "List".into(), arguments: vec![item], family: None, choices: vec![], refine: None, counts: None, description: None, read: true }))));
            }
        }
        // (Marked as read off values: nothing is checked against it.)
        if types.len() == 1 {
            let t = types.pop().unwrap();
            return Ok(match &*t {
                Value::Type(u) => Rc::new(Value::Type(Rc::new(TypeV { read: true, ..clone_type(u) }))),
                _ => t,
            });
        }
        // (The union of these types, as Int | String is.)
        let mut names = vec![];
        for t in &types {
            names.push(show::render(self, t, false)?);
        }
        Ok(Rc::new(Value::Type(Rc::new(TypeV { name: names.join(" | ").into(), arguments: vec![], family: None, choices: types, refine: None, counts: None, description: None, read: true }))))
    }
    // A function of one clause as its patterns and body, code as written in
    // its scope: all its parameters, through the lambdas written in its body
    // (x, y -> e and x -> y -> e both give [x,y] and [e]); a builtin as its
    // prelude definition. None for anything else.
    fn clause_of(&mut self, f: &V) -> Result<Option<Vec<V>>> {
        let f = self.definition_of(f)?;
        let (params, body, guard, env) = match &*f {
            Value::Closure { params, at, body, env, .. } if *at < params.len() => (params[*at..].iter().map(|n| Pattern::Var(n.clone())).collect::<Vec<_>>(), body.clone(), None, env.clone()),
            Value::Clauses(cf, applied) if cf.clauses.len() == 1 && applied.len() < cf.clauses[0].params.len() && cf.fallback.is_none() => {
                let c = &cf.clauses[0];
                // (Given arguments already, add 1 of add x y, what remains,
                // its first patterns bound to them.)
                let mut binds = vec![];
                for (p, a) in c.params.iter().zip(applied) {
                    if !self.matches(p, a, &cf.env, &mut binds)? {
                        return Ok(None);
                    }
                }
                let env = if binds.is_empty() { cf.env.clone() } else {
                    let here = scope(Some(&cf.env), false);
                    for (k, x) in binds {
                        here.set(&k, x);
                    }
                    here
                };
                (c.params[applied.len()..].to_vec(), c.body.clone(), c.guard.clone(), env)
            }
            _ => return Ok(None),
        };
        let Clause { params, body, guard } = self.flat_clause(Clause { params, body, guard }, &env);
        if params.is_empty() {
            return Ok(None);
        }
        // (A name is that name's code; another pattern is read from its source.)
        let mut items: Vec<E> = vec![];
        for p in &params {
            items.push(match p {
                Pattern::Var(n) => var(n),
                _ => {
                    let program = parser::parse(&crate::printer::whole_pattern_source(p))?;
                    match program.statements.into_iter().next() {
                        Some(TopLevel::Expr(e)) => e,
                        _ => return Ok(None),
                    }
                }
            });
        }
        // (A guard is its last pattern's: n | n > 0 -> e gives [n | n > 0].)
        if let Some(g) = guard {
            let last = items.pop().unwrap();
            items.push(binop("|", last, g));
        }
        let code = |exprs: Vec<E>| list_of(exprs.iter().map(|e| item(e, &env)).collect());
        Ok(Some(vec![code(items), code(vec![body])]))
    }
    // A function of several clauses as the list of its one-clause functions.
    fn clauses_of(&mut self, f: &V) -> Result<Option<Vec<V>>> {
        let f = self.definition_of(f)?;
        let Value::Clauses(cf, applied) = &*f else { return Ok(None) };
        if cf.clauses.len() < 2 || !applied.is_empty() || cf.fallback.is_some() {
            return Ok(None);
        }
        let ones = cf.clauses.iter().map(|c| Rc::new(Value::Clauses(Rc::new(ClauseFn { name: cf.name.clone(), clauses: vec![c.clone()], arity: cf.arity, env: cf.env.clone(), fallback: None, shape: Default::default() }), vec![]))).collect();
        Ok(Some(vec![list_of(ones)]))
    }
    // A builtin as the APN definition the prelude gives it, given the
    // arguments it was; any other function as it is.
    fn definition_of(&mut self, f: &V) -> Result<V> {
        let f = self.force(f)?;
        if let Value::Native(Native { kind: NativeKind::Named(n), .. }, applied) = &*f {
            if let Some(mut d) = self.modeled.get(n).cloned() {
                for a in applied.clone() {
                    d = self.apply_value(&d, a)?;
                }
                return Ok(d);
            }
        }
        Ok(f)
    }
    // Whether code names something unbound where it was written.
    fn valueless(&mut self, v: &V, e: &E, env: &Env) -> Result<bool> {
        match self.force(v) {
            Ok(_) => Ok(false),
            Err(error) => {
                match error.name.as_deref() {
                    Some(n) if env.get(n).is_none() && mentions(e, n) => Ok(true),
                    _ => Err(error),
                }
            }
        }
    }
    // Two pieces of code written alike: a name the same name unbound in
    // both, or bound to equal values; anything else read the same.
    fn same_code(&mut self, x: &E, ex: &Env, y: &E, ey: &Env) -> Result<bool> {
        if crate::printer::source(x) != crate::printer::source(y) {
            if let (Expr::Var(p), Expr::Var(q)) = (&**x, &**y) {
                return match (ex.get(p), ey.get(q)) {
                    (Some(u), Some(v)) => Ok(Rc::ptr_eq(&u, &v) || self.equal(&u, &v)?),
                    _ => Ok(false),
                };
            }
            return Ok(false);
        }
        let mut names = vec![];
        free_names(x, &mut names);
        for n in names {
            match (ex.get(&n), ey.get(&n)) {
                (None, None) => {}
                (Some(u), Some(v)) => {
                    if !Rc::ptr_eq(&u, &v) && !self.equal(&u, &v)? {
                        return Ok(false);
                    }
                }
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
    // A schema whose type names lowercase names not bound here captures the
    // value's shape: ([x] : [t]) binds t to x's type. None where the type
    // captures nothing.
    fn capture(&mut self, t: &E, v: &V, env: &Env, binds: &mut Vec<(Rc<str>, V)>) -> Result<Option<bool>> {
        let free = |n: &str| lower(n) && env.get(n).is_none();
        match &**t {
            Expr::Var(n) if free(n) => {
                let ty = self.type_of(v)?;
                binds.push((n.clone(), ty));
                Ok(Some(true))
            }
            Expr::List { v: items, .. } if items.iter().any(|x| matches!(&**x, Expr::Var(n) if free(n)) || matches!(&**x, Expr::List { .. })) => {
                if !self.is_list(v)? {
                    return Ok(Some(false));
                }
                let values = self.elements(v)?;
                if values.len() != items.len() {
                    return Ok(Some(false));
                }
                for (x, value) in items.iter().zip(values) {
                    match self.capture(x, &value, env, binds)? {
                        Some(true) => {}
                        Some(false) => return Ok(Some(false)),
                        None => {
                            let ty = self.eval(x, env)?;
                            if self.member(&ty, &value)?.is_none() {
                                return Ok(Some(false));
                            }
                        }
                    }
                }
                Ok(Some(true))
            }
            _ => Ok(None),
        }
    }

    // Whether a value has a template's shape all the way down: a list of
    // types the same number of items, each fitting its slot; a record of
    // types its fields. Any other type takes it as member does.
    fn shape_fits(&mut self, t: &V, v: &V) -> Result<bool> {
        let t = self.force(t)?;
        match &*t {
            Value::Nil | Value::Cons(..) if self.is_type_value(&t)? => {
                let x = self.force(v)?;
                if !matches!(&*x, Value::Nil | Value::Cons(..) | Value::Str(..)) {
                    return Ok(false);
                }
                let (slots, items) = (self.elements(&t)?, self.elements(&x)?);
                if slots.len() != items.len() {
                    return Ok(false);
                }
                for (slot, item) in slots.iter().zip(&items) {
                    if !self.shape_fits(slot, item)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Value::Record(slots) if self.is_template(&t)? => {
                let x = self.force(v)?;
                let Value::Record(fields) = &*x else { return Ok(false) };
                let fields = fields.clone();
                for (k, slot) in slots.clone() {
                    match fields.iter().find(|(f, _)| *f == k) {
                        Some((_, item)) => {
                            if !self.shape_fits(&slot, item)? {
                                return Ok(false);
                            }
                        }
                        None => return Ok(false),
                    }
                }
                Ok(true)
            }
            _ => Ok(match self.member(&t, v) {
                Ok(m) => m.is_some(),
                Err(e) if e.kind == Kind::Runtime => false,
                Err(e) => return Err(e),
            }),
        }
    }
    // v as a member of type t (converted losslessly), or None.
    pub fn member(&mut self, t: &V, v: &V) -> Result<Option<V>> {
        let t = self.force(t)?;
        if let Some(x) = self.made(v).filter(|x| plainly(&t, x)) {
            return Ok(Some(x));
        }
        if let Some(x) = self.decided_call(&t, v)? {
            return self.member(&t, &x);
        }
        // (Mutable's members are cells, kept as the cells they are.)
        if matches!(&*t, Value::Type(u) if &*u.name == "Mutable" && u.family.is_none()) {
            let r = self.reference(v)?;
            return Ok(matches!(&*r, Value::Mutable(_)).then_some(r));
        }
        // (A type as written: what it makes, the value remembering it.)
        if let Some((_, _, made)) = self.written_type(&t) {
            return Ok(match self.member(&made, v)? {
                Some(x) => {
                    let x = shallow_copy(&x);
                    self.remember_type(&x, t.clone());
                    Some(x)
                }
                None => None,
            });
        }
        // (A type read off a value takes any value: it is what reading gave.)
        if matches!(&*t, Value::Type(u) if u.read) {
            self.one_variable(&t, v)?;
            return Ok(Some(v.clone()));
        }
        // (A named subtype's member: one of its values, or a value its base
        // takes, held under the name; never another name's.)
        if let Value::Type(ty) = &*t {
            if let Some(f) = ty.family.as_ref().filter(|f| f.base.is_some()) {
                let base = f.base.clone().unwrap();
                let x = self.force(v)?;
                if let Value::Variant { family: Some(g), .. } = &*x {
                    let refined = matches!(&*self.force(&base)?, Value::Type(b) if b.refine.is_some());
                    if g.base.is_some() && (Family::same(g, f) || !refined) {
                        if !Family::same(g, f) {
                            return err(format!("{} requires explicit unwrapping of {}", f.name, g.name));
                        }
                        return Ok(Some(x));
                    }
                }
                let Some(held) = self.member(&base, &x)? else { return Ok(None) };
                let held = self.base_value(&held)?;
                return Ok(Some(Rc::new(Value::Variant { tag: f.name.clone(), fields: vec![held], family: Some(f.clone()) })));
            }
        }
        // (An endless range, its items all of one type, belongs to [T..] where
        // that type does: its unfoldings never end.)
        if let Value::Range(lo, ..) = &*self.force(v)? {
            if let Some(item) = self.repeated_type(&t)? {
                return Ok(self.member(&item, &num(lo.clone()))?.map(|_| v.clone()));
            }
        }
        // (A record or list of types makes its value: a template.)
        if matches!(&*t, Value::Record(_) | Value::Nil | Value::Cons(..)) && self.is_template(&t)? {
            return Ok(match self.template(&t, v) {
                Ok(x) => {
                    // (A list's items are checked as the pattern reads them.)
                    let x = self.force(&x)?;
                    if matches!(&*x, Value::Nil | Value::Cons(..)) {
                        let items = self.elements(&x);
                        match items {
                            Ok(items) => {
                                // (An item only the run knows is not refused.)
                                for i in &items {
                                    if matches!(self.force(i), Err(e) if e.kind != Kind::Unknown) {
                                        return Ok(None);
                                    }
                                }
                                Some(list_of(items))
                            }
                            Err(_) => None,
                        }
                    } else {
                        Some(x)
                    }
                }
                Err(e) if e.kind == Kind::Runtime => None,
                Err(e) => return Err(e),
            });
        }
        if matches!(&*t, Value::Closure { .. } | Value::Clauses(..)) {
            return match self.function_type(&t)? {
                Some(ft) => self.member(&ft, v),
                None => self.no_type(&t),
            };
        }
        // (A constructor that is its type's own name, Type = _, is that type
        // where a type is expected.)
        if let Value::Variant { tag, fields, family: Some(f) } = &*t {
            if fields.is_empty() && *tag == f.name && f.base.is_none() {
                let own = Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments: vec![], family: Some(f.clone()), choices: vec![], refine: None, counts: None, description: None, read: false })));
                return self.member(&own, v);
            }
        }
        let Value::Type(ty) = &*t else { return self.no_type(&t) };
        if &*ty.name == "->" && ty.family.is_none() {
            let x = self.force(v)?;
            if !Engine::callable(&x) {
                return Ok(None);
            }
            let (from, to) = (ty.arguments[0].clone(), ty.arguments[1].clone());
            let code = match &*x {
                Value::Closure { body, .. } => Rc::as_ptr(body) as usize,
                Value::Clauses(cf, _) => cf.clauses.first().map_or(0, |c| Rc::as_ptr(&c.body) as usize),
                _ => 0,
            };
            let made = Rc::new(Value::Native(Native { kind: NativeKind::Contract { target: x, from: from.clone(), to }, arity: 1 }, vec![]));
            if let Some(c) = &mut self.checking {
                if code != 0 && !c.looking && c.contracted.insert(code) {
                    c.contracts.push((code, made.clone(), from));
                }
            }
            return Ok(Some(made));
        }
        // (A type variable takes any value; one given arguments, f a, one of
        // a type so applied: List a, Option a.)
        if typed::is_variable(ty) || takes_any(&t) {
            if ty.arguments.is_empty() {
                return Ok(Some(v.clone()));
            }
            return match self.head_of(v, ty.arguments.len())? {
                None => Ok(None),
                Some((None, _)) => Ok(Some(v.clone())),
                Some((Some(mut t), missing)) => {
                    for a in ty.arguments.iter().cloned().chain(std::iter::repeat_with(|| type_named("_")).take(missing)) {
                        t = self.apply_value(&t, a)?;
                    }
                    self.member(&t, v)
                }
            };
        }
        if !ty.choices.is_empty() && ty.refine.is_none() && self.list_shaped(&t)? {
            return Ok(self.shape_member(&t, v, &mut HashSet::new())?.then(|| v.clone()));
        }
        if !ty.choices.is_empty() {
            // (A choice that cannot take the value, failing on it, is passed;
            // a list or record template's whole shape is read to decide.)
            for c in ty.choices.clone() {
                if !self.shape_fits(&c, v)? {
                    continue;
                }
                let member = match self.member(&c, v) {
                    Ok(m) => m,
                    Err(e) if e.kind == Kind::Runtime && ty.refine.is_none() => None,
                    Err(e) => return Err(e),
                };
                if let Some(x) = member {
                    if let Some(cond) = &ty.refine {
                        let ok = self.apply_value(cond, x.clone())?;
                        if !self.truthy(&ok)? {
                            return Ok(None);
                        }
                    }
                    return Ok(Some(x));
                }
            }
            return Ok(None);
        }
        if let (Some(step), 2) = (ty.counts, ty.arguments.len()) {
            let (size, element) = (ty.arguments[0].clone(), ty.arguments[1].clone());
            let wanted = match &*self.force(&size)? {
                Value::Num(Numeric::Int(k), _) => k.to_i64().unwrap_or(-1) * step as i64,
                _ => return err(format!("{} needs a nonnegative length and an element type", ty.name)),
            };
            if !self.is_list(v)? {
                return Ok(None);
            }
            // (Its length is checked at once, its items as they are read.)
            let mut items = vec![];
            let mut cur = v.clone();
            while let Some((h, t)) = self.cell(&cur)? {
                if items.len() as i64 >= wanted {
                    return Ok(None);
                }
                let el = element.clone();
                items.push(deferred(move |e| e.conform(&el, h.clone())));
                cur = t;
            }
            if items.len() as i64 != wanted {
                return Ok(None);
            }
            let open = matches!(&*self.force(&element)?, Value::Type(u) if self.takes_any(u));
            let made = if items.is_empty() && !open { self.empty_of(element.clone()) } else { list_of(items) };
            self.remember_type(&made, t.clone());
            // (A Vect of text's Chars is a String.)
            if let Some(name) = self.text_name(&element)? {
                return Ok(Some(self.named_text(made, name)?));
            }
            return Ok(Some(made));
        }
        if let Some(family) = &ty.family {
            let mut x = self.force(v)?;
            // (An undecided monadic value takes this type's monad: Option Int
            // { return 42 } is Some 42.)
            if let Value::Pending(_) = &*x {
                let head = family.name.clone();
                x = self.realize(&x, &head)?;
                x = self.force(&x)?;
            }
            let Value::Variant { family: Some(f), tag, fields } = &*x else { return Ok(None) };
            if !Family::same(f, family) {
                return Ok(None);
            }
            if self.any_arguments(ty)? {
                return Ok(Some(x.clone()));
            }
            if let Some(held) = self.declared_of(&x) {
                if self.already(&held, &t)? {
                    return Ok(Some(x.clone()));
                }
            }
            // (An indexed family's value has the indices its constructors made.)
            if family.def.variants.iter().any(|w| w.result.is_some()) {
                let Some(found) = self.indices(&x)? else { return Ok(None) };
                for (want, got) in ty.arguments.clone().iter().zip(found) {
                    if !self.same_index(want, &got)? {
                        return Ok(None);
                    }
                }
                return Ok(Some(x.clone()));
            }
            // (Its arguments type its fields: a constructor's own type, Box
            // Int, each field; a parameterized type's, the fields of its
            // parameters' types.)
            let def = family.def.clone();
            let Some(wanted) = self.field_types(ty, tag) else { return Ok(None) };
            if wanted.len() != fields.len() && (&*ty.name == &**tag || def.parameters.is_empty()) {
                return Ok(None);
            }
            // (A constructor's own type, Box Int, holds the values whose fields
            // are of those types, checked at once.)
            if &*ty.name == &**tag && def.parameters.is_empty() {
                let mut checked = vec![];
                for (t, f) in wanted.iter().zip(fields.iter()) {
                    let Some(t) = t else { checked.push(f.clone()); continue };
                    match self.member(t, f)? {
                        Some(y) => checked.push(y),
                        None => return Ok(None),
                    }
                }
                return Ok(Some(Rc::new(Value::Variant { tag: tag.clone(), fields: checked, family: Some(f.clone()) })));
            }
            // (Each field is checked when it is read: Some missing : Option
            // Int reads nothing.)
            let mut checked = vec![];
            for (n, f) in fields.iter().enumerate() {
                match wanted.get(n).cloned().flatten() {
                    Some(t) => checked.push(self.field_as(t, f)?),
                    None => checked.push(f.clone()),
                }
            }
            // (It is of the type it was made as: None : Option Int.)
            let made = Rc::new(Value::Variant { tag: tag.clone(), fields: checked, family: Some(f.clone()) });
            self.remember_type(&made, t.clone());
            return Ok(Some(made));
        }
        let x = self.force(v)?;
        if numbers::numeric_type_name(&ty.name) && !matches!(&*ty.name, "Number" | "Complex") {
            return Ok(match self.cast(&ty.name, &x) {
                Ok(v) => Some(v),
                Err(e) if e.kind == Kind::Runtime => None,
                Err(e) => return Err(e),
            });
        }
        Ok(match &*ty.name {
            // (A type variable, a, takes any value.)
            // (A Mutable cell given any type stays the cell.)
            // (What crosses a Dynamic boundary a static run cannot know: a
            // failure it meets is the run's.)
            "Dynamic" if self.checking.is_some() => {
                let r = self.reference(v)?;
                let x = self.force(&r)?;
                if let Some(c) = &mut self.checking {
                    c.dynamic.insert(Rc::as_ptr(&r) as *const u8 as usize, Rc::downgrade(&r));
                    c.dynamic.insert(Rc::as_ptr(&x) as *const u8 as usize, Rc::downgrade(&x));
                }
                Some(r)
            }
            "_" | "$any" | "Dynamic" => Some(self.reference(v)?),
            n if lower(n) => Some(x),
            "Number" | "Complex" => matches!(&*x, Value::Num(_, _)).then_some(x.clone()),
            "String" => match &*x {
                Value::Str(..) => Some(x.clone()),
                _ if self.is_list(&x)? => self.text_of(&x).ok().map(|t| string(&t)),
                _ => None,
            },
            "Bool" => matches!(&*x, Value::Bool(_)).then_some(x.clone()),
            "Record" => matches!(&*x, Value::Record(_)).then_some(x.clone()),
            // (A list of types is a type, a positional one; a record of slots
            // a template: [a : Int], not [a = Int].)
            "Type" => self.is_type_value(&x)?.then_some(x.clone()),
            "Variant" => matches!(&*x, Value::Variant { .. }).then_some(x.clone()),
            "Function" => Engine::callable(&x).then_some(x.clone()),
            "Pointer" => matches!(&*x, Value::Pointer(_)).then_some(x.clone()),
            // (IO T: what it yields is converted to T when it runs.)
            "IO" => {
                let action = match &*x {
                    Value::Io(_) => x.clone(),
                    Value::Pending(_) => self.realize(&x, "IO")?,
                    _ => return Ok(None),
                };
                match ty.arguments.first() {
                    Some(t) if !matches!(&*self.force(t)?, Value::Type(u) if self.takes_any(u)) => {
                        let wanted = t.clone();
                        let Step::Val(v) = self.typed_action(t.clone(), move |_| Ok(IoStep::As(action.clone(), wanted.clone()))) else { unreachable!() };
                        Some(v)
                    }
                    _ => Some(action),
                }
            }
            // (List T: each item converted to T as it is read; a String is a
            // List a as it is.)
            "List" => {
                // (An undecided monadic value takes the list's monad; a
                // record is its pairs, [a = 1] is [["a", 1]].)
                let x = match &*x {
                    Value::Pending(_) => self.realize(&x, "List")?,
                    Value::Record(_) if self.exact => return Ok(None),
                    _ => self.as_pairs(&x)?,
                };
                if !self.is_list(&x)? {
                    None
                } else {
                    // (An empty list made from one of other items is none of
                    // this list's: tail ["a"] is no List Int.)
                    if let (Some(element), Some(held)) = (ty.arguments.first(), self.empty_item_type(&x)) {
                        let open = matches!(&*self.force(element)?, Value::Type(u) if self.takes_any(u));
                        if !open && !self.within(&held, element)? {
                            return Ok(None);
                        }
                    }
                    match ty.arguments.first() {
                        // (A list of the Chars of text, a type variable read
                        // off a String, is a String: g "ab" with g (xs : List
                        // a) : List a.)
                        Some(element) if self.is_text_char(element)? => {
                            let name = self.text_name(element)?.flatten();
                            Some(self.named_text(x.clone(), name)?)
                        }
                        Some(element) if !matches!(&*self.force(element)?, Value::Type(u) if self.takes_any(u)) => {
                            Some(self.converted_list(element.clone(), x.clone(), t.clone()))
                        }
                        _ => Some(x.clone()),
                    }
                }
            }
            // (A record or association list as a HashMap k v: each key a k,
            // each value a v converted when read; a type variable or _ checks
            // nothing.)
            "HashMap" => {
                if !matches!(&*x, Value::Map(_) | Value::Record(_)) && !self.is_list(&x)? || self.exact && !matches!(&*x, Value::Map(_)) {
                    return Ok(None);
                }
                let pairs = self.associations(&x)?;
                let types: Vec<V> = ty.arguments.clone();
                let open = |e: &mut Engine, t: Option<&V>| -> Result<bool> {
                    let Some(t) = t else { return Ok(true) };
                    Ok(match &*e.force(t)? {
                        Value::Type(u) => u.family.is_none() && u.arguments.is_empty() && (matches!(&*u.name, "_" | "$any") || lower(&u.name)),
                        _ => false,
                    })
                };
                let (open_key, open_value) = (open(self, types.first())?, open(self, types.get(1))?);
                let mut made = vec![];
                for (k, item) in pairs {
                    self.tick()?;
                    // (Keys are compared: a function has no equality.)
                    let key = self.force(&k)?;
                    if Engine::callable(&key) && !matches!(&*key, Value::Type(_)) {
                        let t = self.type_of(&key)?;
                        let shown = show::render(self, &t, false)?;
                        return err(format!("a HashMap's keys are compared: {shown} has no equality"));
                    }
                    let k = if open_key { k } else {
                        match self.member(&types[0], &k)? {
                            Some(k) => k,
                            None => return Ok(None),
                        }
                    };
                    let item = if open_value { item } else { self.field_as(types[1].clone(), &item)? };
                    made.push((k, item));
                }
                // (A map with nothing to convert is itself, and one whose keys
                // stay keeps where they are: a loop passing a map on, or
                // changing an entry, makes no other anew.)
                if let Value::Map(given) = &*x {
                    if given.iter().zip(&made).all(|((k, _), (j, _))| Rc::ptr_eq(k, j)) {
                        let same = given.iter().zip(&made).all(|((_, a), (_, b))| Rc::ptr_eq(a, b));
                        return Ok(Some(if same { x.clone() } else { Rc::new(Value::Map(given.with(made))) }));
                    }
                }
                let mut out = Entries::default();
                for (k, item) in made {
                    match self.map_position(&out, &k)? {
                        Some(n) => out.set(n, (out[n].0.clone(), item)),
                        None => out.push((k, item)),
                    }
                }
                Some(Rc::new(Value::Map(out)))
            }
            _ => None,
        })
    }

    // The type error a value's parts make where its type says what they are,
    // as far as a few steps show.
    fn read_as(&mut self, t: &V, v: &V) -> Result<()> {
        let was = self.checking.as_mut().is_some_and(|c| std::mem::replace(&mut c.unknown, false));
        let r = self.with_steps(SETTLE_STEPS, |e| match e.member(t, v)? {
            Some(x) => e.settle(t, &x, 0, &mut HashSet::new()),
            None => Ok(()),
        });
        // (What it could not tell within its steps it says nothing of.)
        let unknown = self.checking.as_mut().is_some_and(|c| std::mem::replace(&mut c.unknown, was));
        match r {
            // (Nor of what a call that makes a part must be shown: that is
            // the call's, where it is read.)
            Err(e) if e.kind == Kind::Runtime && !unknown && e.shown() && !matches!(e.fault, Fault::Call | Fault::Unshown) => Err(e),
            _ => Ok(()),
        }
    }
    // A member read through as its type says: each field, item and entry a
    // type names (a list that is its own tail read once); what _ or a type
    // variable holds is not read.
    fn settle(&mut self, t: &V, v: &V, depth: usize, met: &mut HashSet<usize>) -> Result<()> {
        if depth > 64 {
            return Ok(());
        }
        let mut t = self.force(t)?;
        if let Some((_, _, made)) = self.written_type(&t) {
            t = self.force(&made)?;
        }
        // ([T..] is List T read so.)
        if let Some(item) = self.repeated_type(&t)? {
            t = Rc::new(Value::Type(Rc::new(TypeV { name: "List".into(), arguments: vec![item], family: None, choices: vec![], refine: None, counts: None, description: None, read: false })));
        }
        if self.holds_all(&t) {
            return Ok(());
        }
        let x = self.force(v)?;
        match &*t {
            Value::Type(u) if u.family.is_some() && !u.arguments.is_empty() => {
                if let Value::Variant { tag, fields, .. } = &*x {
                    if let Some(types) = self.field_types(u, tag) {
                        for (w, f) in types.iter().zip(fields.clone()) {
                            if let Some(w) = w {
                                self.settle(w, &f, depth + 1, met)?;
                            }
                        }
                    }
                }
            }
            Value::Type(u) if u.family.is_none() && (&*u.name == "List" && u.arguments.len() == 1 || u.counts.is_some() && u.arguments.len() == 2) => {
                let item = u.arguments[u.arguments.len() - 1].clone();
                let mut cur = x.clone();
                while let Some((h, rest)) = self.cell(&cur)? {
                    if !met.insert(Rc::as_ptr(&self.force(&cur)?) as *const u8 as usize) {
                        break;
                    }
                    self.settle(&item, &h, depth + 1, met)?;
                    cur = rest;
                }
            }
            Value::Type(u) if u.family.is_none() && &*u.name == "HashMap" && u.arguments.len() == 2 => {
                if let Value::Map(pairs) = &*x {
                    for (_, f) in pairs.iter() {
                        self.tick()?;
                        self.settle(&u.arguments[1], f, depth + 1, met)?;
                    }
                }
            }
            Value::Record(slots) => {
                if let Value::Record(fields) = &*x {
                    for (k, slot) in slots.clone() {
                        if let Some((_, f)) = fields.iter().find(|(n, _)| *n == k) {
                            self.settle(&slot, &f.clone(), depth + 1, met)?;
                        }
                    }
                }
            }
            Value::Cons(..) => {
                let types = self.elements(&t)?;
                let mut cur = x.clone();
                for w in types {
                    let Some((h, rest)) = self.cell(&cur)? else { break };
                    self.settle(&w, &h, depth + 1, met)?;
                    cur = rest;
                }
            }
            _ => {}
        }
        Ok(())
    }

    // A part's, when it is read: where the check types an argument, one only
    // the run knows is of the type it is known by.
    fn part_type(&self, v: &V) -> V {
        let typing = self.checking.as_ref().is_some_and(|c| c.typing);
        let v = v.clone();
        deferred(move |e| {
            let was = e.checking.as_mut().map(|c| std::mem::replace(&mut c.typing, typing));
            let t = e.type_of(&v);
            if let (Some(c), Some(was)) = (&mut e.checking, was) {
                c.typing = was;
            }
            match t {
                Err(Error(f)) if typing && f.kind == Kind::Unknown && f.typed.is_some() => Ok(e.decided_type(&f.typed.unwrap())),
                r => r,
            }
        })
    }
    pub fn type_of(&mut self, v: &V) -> Result<V> {
        // (A cell is a Mutable, whatever it holds.)
        if let Value::Mutable(_) = &*self.reference(v)? {
            return Ok(type_named("Mutable"));
        }
        let v = self.force(v)?;
        if self.is_named_string(&v) && matches!(&*v, Value::Cons(h, _) if matches!(&*self.force(&h.clone())?, Value::Char(_))) {
            return Ok(type_named("String"));
        }
        // (An action's type names what it yields, where that is known
        // without running it; an undecided return is in some monad m.)
        match &*v {
            Value::Pending(p) if matches!(&**p, Pending::Bind(..)) => {
                if let Some(t) = self.yields(&v, 0)? {
                    return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: "IO".into(), arguments: vec![t], family: None, choices: vec![], refine: None, counts: None, description: None, read: false }))));
                }
            }
            Value::Io(_) => {
                // (What the check cannot tell is some type.)
                let typing = self.checking.as_ref().is_some_and(|c| c.typing);
                if let Some(t) = self.yields(&v, 0)?.or_else(|| typing.then(|| self.fresh_var())) {
                    return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: "IO".into(), arguments: vec![t], family: None, choices: vec![], refine: None, counts: None, description: None, read: false }))));
                }
            }
            // (An undecided call is any of its overloads' types.)
            Value::Pending(p) if matches!(&**p, Pending::Call(..)) => {
                let Pending::Call(cf, _, choices) = &**p else { unreachable!() };
                let (cf, choices) = (cf.clone(), choices.clone());
                let mut heads: Vec<String> = vec![];
                for i in choices {
                    let h = self.clause_head(&cf, &cf.clauses[i]).map(|h| h.to_string()).unwrap_or_else(|| "a".into());
                    if !heads.contains(&h) {
                        heads.push(h);
                    }
                }
                return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: "Undecided".into(), arguments: vec![], family: None, choices: vec![], refine: None, counts: None, description: Some(heads.join(" | ").into()), read: true }))));
            }
            Value::Pending(p) => {
                if let Pending::Return(x) = &**p {
                    let t = self.part_type(x);
                    let t = self.force(&t)?;
                    return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: "m".into(), arguments: vec![t], family: None, choices: vec![], refine: None, counts: None, description: None, read: false }))));
                }
            }
            _ => {}
        }
        // (A value made by ascription is of the type it was made as.)
        let key = Rc::as_ptr(&v) as *const u8 as usize;
        if let Some((held, t)) = self.declared.get(&key) {
            if held.upgrade().is_some_and(|h| Rc::ptr_eq(&h, &v)) {
                return Ok(t.clone());
            }
        }
        // (A list's type is its items' types, exactly: [Int,String].)
        if matches!(&*v, Value::Nil | Value::Cons(..)) {
            return self.item_types(v.clone(), Rc::new(std::cell::RefCell::new(HashMap::new())));
        }
        // (An endless range repeats its items' type: [1..] gives [Int..].)
        if let Value::Range(lo, ..) = &*v {
            let tail = Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Busy), None));
            let out = cons(type_named(numbers::numeric_type(lo, None)), tail.clone());
            if let Value::Thunk(cell, _) = &*tail {
                *cell.borrow_mut() = Thunk::Done(out.clone());
            }
            return Ok(out);
        }
        // (A constructor given types is also the value it made: typeOf
        // (Box Int) widens each part, Box Type.)
        if let Value::Type(t) = &*v {
            if let Some(f) = t.family.as_ref().filter(|f| f.def.variants.iter().any(|w| w.tag == t.name)) {
                let made = Rc::new(Value::Variant { tag: t.name.clone(), fields: t.arguments.clone(), family: Some(f.clone()) });
                return self.type_of(&made);
            }
        }
        Ok(type_named(match &*v {
            Value::Num(n, t) => return Ok(type_named(numbers::numeric_type(n, t.as_deref()))),
            Value::Bool(_) => "Bool",
            Value::Str(..) => "String",
            Value::Char(_) => "Char",
            Value::Nil | Value::Cons(..) => "List",
            // (A record's type is the record of its fields' types, each read
            // when it is: typeOf [x = 1] is [x : Int].)
            Value::Record(fields) if !fields.is_empty() => {
                let out: Vec<(Rc<str>, V)> = fields.iter().map(|(k, x)| {
                    (k.clone(), self.part_type(x))
                }).collect();
                return Ok(Rc::new(Value::Record(out)));
            }
            Value::Record(_) => "Record",
            // (A named subtype's value is of its name: (5 : Count) is a Count.)
            Value::Variant { family: Some(f), .. } if f.base.is_some() => {
                return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments: vec![], family: Some(f.clone()), choices: vec![], refine: None, counts: None, description: None, read: false }))));
            }
            // (An indexed family's value: the indices its constructors make,
            // Vec 2 Int for 1 :: 2 :: VNil.)
            Value::Variant { family: Some(f), .. } if f.def.variants.iter().any(|w| w.result.is_some()) => {
                let f = f.clone();
                let arguments = self.indices(&v)?.unwrap_or_default();
                return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments, family: Some(f), choices: vec![], refine: None, counts: None, description: None, read: false }))));
            }
            Value::Variant { family: Some(f), tag, fields } => {
                // (A type's arguments are its parameters' types, from the
                // fields that hold them; a constructor's own, each field's.)
                let def = f.def.clone();
                let variant = def.variants.iter().find(|v| v.tag == *tag).cloned();
                let mut arguments = vec![];
                if def.parameters.is_empty() {
                    if def.name == *tag {
                        for x in fields.clone() {
                            let t = self.part_type(&x);
                            arguments.push(self.force(&t)?);
                        }
                    }
                } else {
                    for p in &def.parameters {
                        let at = variant.as_ref().and_then(|v| v.fields.iter().position(|e| matches!(&**e, Expr::Var(n) if n == p)));
                        arguments.push(match at {
                            Some(i) => {
                                let t = self.part_type(&fields[i]);
                                self.force(&t)?
                            }
                            None => self.parameter_in(p, variant.as_ref().map_or(&[], |v| v.fields.as_slice()), fields)?.unwrap_or_else(|| type_named(p)),
                        });
                    }
                }
                return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments, family: Some(f.clone()), choices: vec![], refine: None, counts: None, description: None, read: false }))));
            }
            Value::Variant { tag, .. } => return Ok(type_named(tag)),
            Value::Type(_) => "Type",
            Value::Io(_) => "IO",
            // (A map's: its keys' and values' types, a and b when it holds none.)
            Value::Map(pairs) => {
                let mut arguments = vec![];
                for (n, name) in ["a", "b"].iter().enumerate() {
                    let parts: Vec<V> = pairs.iter().map(|(k, x)| if n == 0 { k.clone() } else { x.clone() }).collect();
                    arguments.push(if parts.is_empty() { type_named(name) } else { self.union_of_types(&parts)? });
                }
                return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: "HashMap".into(), arguments, family: None, choices: vec![], refine: None, counts: None, description: None, read: false }))));
            }
            Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) => {
                // A native the prelude models has its definition's type (its
                // own recursive calls, described meanwhile, the native's), given
                // the arguments the native was: take 2.
                if let Value::Native(Native { kind: NativeKind::Named(n), .. }, applied) = &*v {
                    if let Some(definition) = self.modeled.get(n).cloned().filter(|_| !self.describing.contains(n)) {
                        self.describing.insert(n.clone());
                        let mut f = definition;
                        let mut r = Ok(());
                        for a in applied.clone() {
                            match self.apply_value(&f, a) {
                                Ok(g) => f = g,
                                Err(e) => {
                                    r = Err(e);
                                    break;
                                }
                            }
                        }
                        let t = r.and_then(|_| self.type_of(&f));
                        self.describing.remove(n);
                        return t;
                    }
                }
                let description = crate::describe::describe(self, &v, false);
                return Ok(Rc::new(Value::Type(Rc::new(TypeV { name: "Function".into(), arguments: vec![], family: None, choices: vec![], refine: None, counts: None, description: Some(description.into()), read: false }))));
            }
            Value::Pointer(_) => "Pointer",
            _ => "Function",
        }))
    }

    // A value past its names, with the type it is held as, if ascription
    // made it one or will.
    fn held_as(&self, v: &V) -> (V, Option<V>) {
        let mut x = v.clone();
        // (Names of one another, a = b with b = a, name nothing.)
        for _ in 0..64 {
            let Value::Thunk(cell, _) = &*x.clone() else { break };
            x = match &*cell.borrow() {
                Thunk::Done(y) => y.clone(),
                Thunk::As(t, _) => return (x.clone(), Some(t.clone())),
                Thunk::Pending(e, env) => match &**e {
                    Expr::Var(n) => match env.get(n) {
                        Some(y) => y,
                        None => break,
                    },
                    _ => break,
                },
                _ => break,
            };
        }
        let t = self.declared_of(&x);
        (x, t)
    }
    // Whether a value held as one type is of another as it stands: the same,
    // or its family's of any arguments (a Tree Int, of Tree _). A tree
    // rebuilt at each turn of a loop so holds its parts as they are.
    fn already(&mut self, held: &V, t: &V) -> Result<bool> {
        let (a, b) = (self.force(held)?, self.force(t)?);
        if let (Value::Type(x), Value::Type(y)) = (&*a, &*b) {
            if let (Some(f), Some(g)) = (&x.family, &y.family) {
                if Family::same(f, g) && x.name == y.name && self.any_arguments(y)? {
                    return Ok(true);
                }
            }
        }
        self.same_type(&a, &b)
    }
    // Whether a type is given arguments that each take any value.
    fn any_arguments(&mut self, t: &TypeV) -> Result<bool> {
        for a in &t.arguments {
            if !matches!(&*self.force(a)?, Value::Type(u) if &*u.name == "_" && u.family.is_none()) {
                return Ok(false);
            }
        }
        Ok(true)
    }
    // A field as a member of a type, once it is read.
    fn field_as(&mut self, t: V, f: &V) -> Result<V> {
        if let (Some(t), Some(x)) = (already(&t), self.made(f)) {
            if plainly(&t, &x) {
                return Ok(f.clone());
            }
        }
        let (x, held) = self.held_as(f);
        if let Some(held) = held {
            if self.already(&held, &t)? {
                return Ok(x);
            }
        }
        Ok(Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::As(t, x)), None)))
    }
    // The type a parameter has where a constructor's fields only hold it in
    // others: Int in List a, of [1,2]. None if none tells.
    fn parameter_in(&mut self, p: &Rc<str>, written: &[E], fields: &[V]) -> Result<Option<V>> {
        for (e, x) in written.iter().zip(fields) {
            // (A function's type is told by calling it.)
            if !mentions(e, p) || matches!(&**e, Expr::Lambda { .. } | Expr::PatternLambda { .. }) {
                continue;
            }
            let t = self.part_type(x);
            if let Some(found) = self.parameter_of(p, e, &t)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
    fn parameter_of(&mut self, p: &Rc<str>, e: &E, t: &V) -> Result<Option<V>> {
        let (e, t) = (parser::bare_type(e), self.force(t)?);
        if matches!(&*e, Expr::Var(n) if n == p) {
            return Ok((!matches!(&*t, Value::Type(u) if takes_any(&t) || self.takes_any(u))).then_some(t));
        }
        let mut parts: Vec<(E, V)> = vec![];
        match (&*e, &*t) {
            // (A list's type may say each item's: [Int, String].)
            (Expr::App { f, a, .. }, Value::Nil | Value::Cons(..)) if matches!(&**f, Expr::Var(n) if &**n == "List") => {
                parts = self.item_type(&t)?.map(|t| (a.clone(), t)).into_iter().collect();
            }
            (Expr::List { v, .. }, Value::Cons(..)) => parts = v.iter().cloned().zip(self.elements(&t)?).collect(),
            (Expr::App { .. }, Value::Type(u)) => {
                let (mut head, mut written) = (e.clone(), vec![]);
                while let Expr::App { f, a, .. } = &*head.clone() {
                    written.insert(0, a.clone());
                    head = f.clone();
                }
                if matches!(&*head, Expr::Var(n) if *n == u.name) && written.len() == u.arguments.len() {
                    parts = written.into_iter().zip(u.arguments.clone()).collect();
                }
            }
            (Expr::Record { v, .. }, Value::Record(slots)) => {
                parts = v.iter().filter_map(|(k, x)| slots.iter().find(|(n, _)| n == k).map(|(_, t)| (x.clone(), t.clone()))).collect();
            }
            _ => {}
        }
        for (e, t) in parts {
            if let Some(found) = self.parameter_of(p, &e, &t)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
    // What a type given arguments says of a constructor's fields: a
    // constructor's own type, Box Int, each field's; a parameterized type's,
    // the fields that name its parameters (List a, where a is Int).
    fn field_types(&mut self, ty: &TypeV, tag: &Rc<str>) -> Option<Vec<Option<V>>> {
        let family = ty.family.as_ref()?;
        let def = &family.def;
        let n = def.variants.iter().position(|v| v.tag == *tag)?;
        if &*ty.name == &**tag || def.parameters.is_empty() {
            return Some(ty.arguments.iter().cloned().map(Some).collect());
        }
        Some(def.variants[n].fields.iter().map(|f| match &**f {
            Expr::Var(n) => def.parameters.iter().position(|p| p == n).and_then(|i| ty.arguments.get(i).cloned()),
            _ if def.parameters.iter().any(|p| mentions(f, p)) => Some(self.field_type(family, f, &ty.arguments)),
            _ => None,
        }).collect())
    }

    // e : T: the value as a member of T.
    // A function read as a type: a lambda whose parameters name types (or
    // type variables) and whose body is one, Int -> Int, a -> List a.
    fn function_type(&mut self, f: &V) -> Result<Option<V>> {
        // (What its body makes given type variables is no function of the
        // program's to check.)
        let kept = self.checking.as_ref().map(|c| c.contracts.len());
        let t = self.function_type_now(f);
        if let (Some(c), Some(n)) = (&mut self.checking, kept) {
            for (code, ..) in c.contracts.drain(n..) {
                c.contracted.remove(&code);
            }
        }
        t
    }
    // A type as it is: a function read as one, Int -> Int, is that type.
    fn function_read(&mut self, t: &V) -> Result<V> {
        let t = self.force(t)?;
        Ok(match &*t {
            Value::Closure { .. } | Value::Clauses(..) => self.function_type(&t)?.unwrap_or(t),
            _ => t,
        })
    }
    fn function_type_now(&mut self, f: &V) -> Result<Option<V>> {
        let f = self.force(f)?;
        let (from, body, env) = match &*f {
            Value::Closure { params, at, body, env, applied } if applied.is_empty() && params.len() == at + 1 => {
                let p = params[*at].clone();
                if !lower(&p) {
                    return Ok(None);
                }
                // (A name bound to a type is that type; any other is a
                // variable: t -> t is Int -> Int after t = Int.)
                if let Some(bound) = env.get(&p) {
                    if self.is_type_value(&bound)? {
                        (self.force(&bound)?, body.clone(), env.clone())
                    } else {
                        let here = scope(Some(env), false);
                        let variable = type_named(&p);
                        here.set(&p, variable.clone());
                        (variable, body.clone(), here)
                    }
                } else {
                    let here = scope(Some(env), false);
                    let variable = type_named(&p);
                    here.set(&p, variable.clone());
                    (variable, body.clone(), here)
                }
            }
            Value::Clauses(cf, applied) if applied.is_empty() && cf.arity == 1 && cf.clauses.len() == 1 => {
                let c = &cf.clauses[0];
                let here = scope(Some(&cf.env), false);
                let from = match &c.params[0] {
                    Pattern::Constr { tag, args, typed: false, .. } => {
                        // (A lowercase head bound to no type is a variable: f a e.)
                        let variable = lower(tag) && cf.env.get(tag).map_or(true, |v| matches!(&*v, Value::Type(u) if typed::is_variable(u)));
                        let mut t = if variable {
                            here.set(tag, type_named(tag));
                            type_named(tag)
                        } else {
                            self.lookup(tag, &cf.env)?
                        };
                        for a in args {
                            let x = match a {
                                Pattern::Var(n) => {
                                    let v = type_named(n);
                                    here.set(n, v.clone());
                                    v
                                }
                                Pattern::Constr { tag, args, .. } if args.is_empty() => self.lookup(tag, &cf.env)?,
                                _ => return Ok(None),
                            };
                            t = self.apply_value(&t, x)?;
                        }
                        t
                    }
                    Pattern::Schema { type_, value, .. } if matches!(**value, Pattern::Wildcard) => self.eval(type_, &cf.env)?,
                    // (f a: a type variable applied to types, any type holding
                    // an a: (a -> b) -> f a -> f b.)
                    Pattern::Schema { type_, value, .. } if matches!(&**value, Pattern::Var(n) if lower(n)) && free_head(type_).is_some_and(|h| cf.env.get(&h).map_or(true, |v| matches!(&*v, Value::Type(u) if typed::is_variable(u)))) => {
                        let Pattern::Var(last) = &**value else { unreachable!() };
                        let mut names = vec![];
                        let mut head = parser::bare_type(type_);
                        while let Expr::App { f, a, .. } = &*head.clone() {
                            let Expr::Var(n) = &*parser::bare_type(a) else { return Ok(None) };
                            names.insert(0, n.clone());
                            head = f.clone();
                        }
                        let Expr::Var(h) = &*head else { return Ok(None) };
                        names.push(last.clone());
                        let mut arguments = vec![];
                        for n in &names {
                            let v = here.get(n).filter(|_| here.vars.borrow().contains_key(n)).unwrap_or_else(|| type_named(n));
                            here.set(n, v.clone());
                            arguments.push(v);
                        }
                        here.set(h, type_named(h));
                        Rc::new(Value::Type(Rc::new(TypeV { name: h.clone(), arguments, family: None, choices: vec![], refine: None, counts: None, description: None, read: false })))
                    }
                    // ((n : Float) -> ...: the parameter's type; with a guard,
                    // (n : Float) | n > 0, its refinement.)
                    Pattern::Constr { tag, args, typed: true, .. } if args.len() == 1 && matches!(&args[0], Pattern::Var(_) | Pattern::Wildcard) => {
                        let t = self.lookup(tag, &cf.env)?;
                        match &c.guard {
                            Some(g) => {
                                let test = Rc::new(Value::Clauses(Rc::new(ClauseFn { name: "<refinement>".into(), clauses: vec![Clause { params: vec![args[0].clone()], body: g.clone(), guard: None }], arity: 1, env: cf.env.clone(), fallback: None, shape: Default::default() }), vec![]));
                                Rc::new(Value::Type(Rc::new(TypeV { name: "".into(), arguments: vec![], family: None, choices: vec![t], refine: Some(test), counts: None, description: None, read: false })))
                            }
                            None => t,
                        }
                    }
                    Pattern::Var(n) if lower(n) => {
                        let v = type_named(n);
                        here.set(n, v.clone());
                        v
                    }
                    // (_ -> Int: any argument.)
                    Pattern::Wildcard => type_named("_"),
                    _ => return Ok(None),
                };
                if !self.is_type_value(&from)? && self.function_type(&from)?.is_none() {
                    return Ok(None);
                }
                (from, c.body.clone(), here)
            }
            _ => return Ok(None),
        };
        // (A name bound nowhere in the result is a type variable: f b.)
        // (One bound to a value that is no type is a variable too: a = 100
        // leaves the a in a -> a free.)
        let mut free = vec![];
        free_names(&body, &mut free);
        let mut variables = vec![];
        for n in free {
            if lower(&n) && self.type_variable_name(&n, &env)? {
                variables.push(n);
            }
        }
        let env = if variables.is_empty() {
            env
        } else {
            let here = scope(Some(&env), false);
            for n in &variables {
                here.set(n, type_named(n));
            }
            here
        };
        // (_ as the result is any type: Int -> _.)
        let to = match &*parser::bare_type(&body) {
            Expr::Placeholder => type_named("_"),
            _ => match self.eval(&body, &env) {
                Ok(t) => t,
                Err(_) => return Ok(None),
            },
        };
        let to = match self.function_type(&to)? {
            Some(t) => t,
            None if self.is_type_value(&to)? => self.force(&to)?,
            None => return Ok(None),
        };
        let from = self.function_type(&from)?.unwrap_or(from);
        Ok(Some(Rc::new(Value::Type(Rc::new(TypeV { name: "->".into(), arguments: vec![from, to], family: None, choices: vec![], refine: None, counts: None, description: None, read: false })))))
    }
    // A value given to a type where a function's argument or result is: a
    // function type's contract, a type variable's any value, another type's
    // member (an error where it is none).
    fn conform(&mut self, t: &V, v: V) -> Result<V> {
        let t = self.force(t)?;
        if takes_any(&t) {
            return Ok(v);
        }
        self.ascribe(&t, v)
    }

    // Whether a value is a type: a type, or a record or list of types (a template).
    // A record or list of types, which makes values as a template: a record
    // holding a type in any field, bound to it or not ([value = Int] given
    // [] is [value = 0]; [x : Float, label = "origin"] defaults x).
    fn is_template(&mut self, t: &V) -> Result<bool> {
        let t = self.force(t)?;
        if let Value::Record(fields) = &*t {
            for (_, x) in fields.clone() {
                if self.is_type_value(&x)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        self.is_type_value(&t)
    }
    pub fn is_type_value(&mut self, v: &V) -> Result<bool> {
        let v = self.force(v)?;
        Ok(match &*v {
            Value::Type(_) => true,
            Value::Record(fields) => {
                if fields.is_empty() {
                    return Ok(false);
                }
                let bound = self.bound_keys(&v);
                for (k, x) in fields.clone() {
                    if bound.contains(&k) || !self.is_type_value(&x)? {
                        return Ok(false);
                    }
                }
                true
            }
            Value::Cons(h, _) => {
                let h = h.clone();
                self.is_type_value(&h)?
            }
            // (A function is one if its body on type variables gives a type;
            // one failing there, now or as its result is read, is none.)
            Value::Closure { .. } | Value::Clauses(..) => match self.function_type(&v) {
                Ok(t) => t.is_some(),
                Err(e) if matches!(e.kind, Kind::Runtime | Kind::Type) => false,
                Err(e) => return Err(e),
            },
            Value::Variant { tag, fields, family: Some(f) } => fields.is_empty() && *tag == f.name && f.base.is_none(),
            _ => false,
        })
    }

    // A template's value: a record of slots made from a list or record of
    // its fields (the others their type's zero value), or a list of types
    // given each item.
    fn template(&mut self, t: &V, v: &V) -> Result<V> {
        let t = self.force(t)?;
        match &*t {
            Value::Record(slots) => {
                let given = self.force(v)?;
                let given: Vec<(Rc<str>, V)> = match &*given {
                    Value::Record(fields) => fields.clone(),
                    Value::Nil | Value::Cons(..) | Value::Str(..) => {
                        let items = self.elements(&given)?;
                        if !items.is_empty() && items.len() != slots.len() {
                            return err(format!("field count ({}) does not match list size ({})", slots.len(), items.len()));
                        }
                        slots.iter().zip(items).map(|((k, _), x)| (k.clone(), x)).collect()
                    }
                    _ => {
                        let t = self.type_of(&given)?;
                        let kind = show::render(self, &t, false)?;
                        return err(format!("a record is made from a list or record of its fields, not {}", kind));
                    }
                };
                // (A field bound to a value is a default, not a slot: what
                // it is given converts to its type, as an update's does.)
                let bound = self.bound_keys(&t);
                let mut out: Vec<(Rc<str>, V)> = vec![];
                for (k, slot) in slots.clone() {
                    let value = match given.iter().find(|(g, _)| *g == k) {
                        Some((_, x)) if bound.contains(&k) => {
                            let (slot, x) = (slot.clone(), x.clone());
                            deferred(move |e| e.assign_field(&slot, x, true))
                        }
                        Some((_, x)) => {
                            let (slot, x) = (slot.clone(), x.clone());
                            deferred(move |e| e.fill(&slot, &x))
                        }
                        None => {
                            let slot = slot.clone();
                            deferred(move |e| e.default_field(&slot))
                        }
                    };
                    out.push((k, value));
                }
                for (k, x) in given {
                    if !out.iter().any(|(o, _)| *o == k) {
                        out.push((k, x));
                    }
                }
                // (What it makes holds values: every field is bound.)
                let keys = out.iter().map(|(k, _)| k.clone()).collect();
                let made = Rc::new(Value::Record(out));
                self.mark_bound(&made, keys);
                Ok(made)
            }
            _ => {
                let given = self.force(v)?;
                // (A record keeps its shape, each field converted by the
                // template's item in its place: ([x = 1] : [Float]) is [x = 1.0].)
                if let Value::Record(fields) = &*given {
                    let slots = match self.repeated_type(&t)? {
                        Some(item) => vec![item; fields.len()],
                        None => self.elements(&t)?,
                    };
                    if slots.len() != fields.len() {
                        return err("list template and input must have the same length");
                    }
                    let out: Vec<(Rc<str>, V)> = fields.iter().zip(slots).map(|((k, x), slot)| {
                        let x = x.clone();
                        (k.clone(), deferred(move |e| e.fill(&slot, &x)))
                    }).collect();
                    let keys = out.iter().map(|(k, _)| k.clone()).collect();
                    let made = Rc::new(Value::Record(out));
                    self.mark_bound(&made, keys);
                    return Ok(made);
                }
                if !self.is_list(&given)? {
                    return err("list template expects a list, record, or string");
                }
                Ok(template_list(t.clone(), given))
            }
        }
    }
    // A value given to a template's slot, as ascription gives it.
    fn fill(&mut self, slot: &V, x: &V) -> Result<V> {
        let s = self.force(slot)?;
        if self.is_type_value(&s)? {
            return self.ascribe(&s, x.clone());
        }
        self.apply_value(&s, x.clone())
    }
    // A slot not given: its type's zero value.
    fn default_field(&mut self, slot: &V) -> Result<V> {
        let s = self.force(slot)?;
        // (A type as written: its type's zero value, remembering it.)
        if let Some((_, _, made)) = self.written_type(&s) {
            let x = self.default_field(&made)?;
            let x = shallow_copy(&x);
            self.remember_type(&x, s.clone());
            return Ok(x);
        }
        match &*s {
            // (A Pointer's zero is the null pointer.)
            Value::Type(t) if t.family.is_none() && t.arguments.is_empty() && &*t.name == "Pointer" => crate::ffi::native(self, "nullPointer", &[]),
            // (A numeric type's zero is of that type: Int8's 0 keeps its range.)
            Value::Type(t) if t.family.is_none() && t.arguments.is_empty() && numbers::numeric_type_name(&t.name) && !matches!(&*t.name, "Char" | "Fraction" | "Complex" | "ComplexExact" | "Inexact") => {
                let name = t.name.clone();
                self.cast(&name, &int(0))
            }
            Value::Type(t) => Ok(match &*t.name {
                "Char" => Rc::new(Value::Char('\0')),
                "Float" | "Float64" | "Float32" | "Inexact" => num(Numeric::Float(0.0)),
                "Int" | "UInt" | "Number" | "Integer" | "Real" | "Exact" | "Int8" | "Int16" | "Int32" | "Int64" | "UInt8" | "UInt16" | "UInt32" | "UInt64" | "Fraction" | "Complex" | "ComplexExact" => int(0),
                "HashMap" => Rc::new(Value::Map(Entries::default())),
                "Bool" => boolean(false),
                "String" => string(""),
                "List" => nil(),
                "Record" => Rc::new(Value::Record(vec![])),
                _ => match &t.family {
                    Some(f) => {
                        let def = f.def.clone();
                        let Some(v) = def.variants.iter().find(|v| v.arity == 0).or(def.variants.first()) else {
                            return err(format!("{} has no default constructor", t.name));
                        };
                        if v.arity == 0 {
                            f.env.get(&v.tag).ok_or_else(|| runtime("no constructor"))?
                        } else {
                            // (Each field its type's default, the type's
                            // parameters the arguments it was given, else any.)
                            let here = scope(Some(&f.env), false);
                            for (n, p) in def.parameters.iter().enumerate() {
                                here.set(p, t.arguments.get(n).cloned().unwrap_or_else(|| type_named("$any")));
                            }
                            let mut fields = vec![];
                            for spec in &v.fields {
                                let spec_type = self.eval(spec, &here)?;
                                if !self.is_type_value(&spec_type)? {
                                    return Err(runtime(format!("{} needs an explicit field value", v.tag)));
                                }
                                fields.push(deferred(move |e| e.default_field(&spec_type)));
                            }
                            let ctor = f.env.get(&v.tag).ok_or_else(|| runtime("no constructor"))?;
                            let mut made = ctor;
                            for x in fields {
                                made = self.apply_value(&made, x)?;
                            }
                            made
                        }
                    }
                    None => return err("this type needs an explicit default value"),
                },
            }),
            Value::Record(fields) => {
                let mut out = vec![];
                for (k, x) in fields.clone() {
                    out.push((k, deferred(move |e| e.default_field(&x))));
                }
                Ok(Rc::new(Value::Record(out)))
            }
            Value::Nil | Value::Cons(..) => {
                let mut out = vec![];
                for x in self.elements(&s)? {
                    out.push(deferred(move |e| e.default_field(&x)));
                }
                Ok(list_of(out))
            }
            _ => Ok(s.clone()),
        }
    }

    // A value as a numeric type (x : Int8): a number cast to it, a Char's
    // code made one, a number made a Char.
    fn cast(&mut self, name: &str, v: &V) -> Result<V> {
        let x = self.force(v)?;
        // (Membership without casting: a number is of its own type only.)
        if self.exact && !numbers::NUMERIC_CLASSES.contains(&name) {
            let wanted = if name == "Float64" { "Float" } else { name };
            let own = match &*x {
                Value::Num(n, t) => numbers::numeric_type(n, t.as_deref()),
                Value::Char(_) => "Char",
                _ => "",
            };
            if own != wanted {
                return err(format!("{own} is no {name}"));
            }
        }
        let (n, given) = match &*x {
            Value::Num(n, t) => (n.clone(), t.clone()),
            Value::Char(c) => (Numeric::Int(BigInt::from_i64(*c as i64)), Some("Char".into())),
            _ if self.checking.is_some() => {
                let t = self.type_of(&x)?;
                let shown = show::render(self, &t, false)?;
                return Err(unfit(&shown, &name));
            }
            _ => return err(format!("{} expects a number", name)),
        };
        // (A Float type asked for explicitly rounds; one a pattern or a
        // slot asks for implicitly takes only what it holds exactly.)
        let explicit = ["Float", "Float32", "Float64"].contains(&name) && !(self.implicit && name == "Float32");
        // (A class keeps the number's own type: (x : Number).)
        if numbers::NUMERIC_CLASSES.contains(&name) {
            numbers::cast_numeric(name, &n, false)?;
            return Ok(x.clone());
        }
        let _ = given;
        let r = numbers::cast_numeric(name, &n, explicit)?;
        if name == "Char" {
            let Numeric::Int(code) = &r else { return err("a Char is a Unicode scalar value") };
            return Ok(Rc::new(Value::Char(char::from_u32(code.to_i64().unwrap_or(0) as u32).unwrap_or('\0'))));
        }
        // (A number's own type needs no name: (5 : Int) is the plain 5.)
        let own = matches!((name, &r), ("Int", Numeric::Int(_)) | ("Float", Numeric::Float(_)));
        Ok(typed_num(r, if own { None } else { Some(name.into()) }))
    }

    // An undecided call given a type: the overload making it.
    fn decided_call(&mut self, t: &V, v: &V) -> Result<Option<V>> {
        // (What only the run knows is no call left undecided.)
        let x = match self.reference(v) {
            Err(e) if e.kind == Kind::Unknown => return Ok(None),
            r => r?,
        };
        let Value::Pending(p) = &*x else { return Ok(None) };
        let Pending::Call(cf, args, choices) = &**p else { return Ok(None) };
        let head: Rc<str> = match &*self.force(t)? {
            Value::Type(ty) => ty.family.as_ref().map(|f| f.name.clone()).unwrap_or_else(|| ty.name.clone()),
            Value::Nil | Value::Cons(..) => "List".into(),
            _ => return Ok(None),
        };
        let (cf, args, choices) = (cf.clone(), args.clone(), choices.clone());
        self.chosen_overload(&cf, &args, &choices, &head).map(Some)
    }
    fn other_length(&self, ty: &TypeV, size: i64, got: &str) -> Error {
        let name = if self.checking.is_some() { String::new() } else { format!("{} ", ty.name) };
        runtime(format!("{name}length mismatch: expected {size}, got {got}")).of(Fault::Length)
    }
    // A type, or a value one needs, evaluated by a check: past its steps, or
    // nesting calls deeper than it follows, nothing tells what the type is.
    fn of_a_type(&mut self, t: &V) -> Result<()> {
        let Some(before) = self.checking.as_ref().map(|c| c.spent) else { return Ok(()) };
        let deep = matches!(self.force(t), Err(e) if e.fault == Fault::TooDeep);
        let Some(c) = &mut self.checking else { return Ok(()) };
        if !deep && (before || !c.spent) {
            return Ok(());
        }
        c.unknown = false;
        Err(mistyped("evaluating this type takes more steps or deeper calls than the check follows").hint("--check-budget=N gives it more steps; a type found by the run is Dynamic").of(Fault::TooDeep))
    }
    fn ascribe(&mut self, t: &V, v: V) -> Result<V> {
        if let (Some(tf), Some(x)) = (already(t), self.made(&v)) {
            if plainly(&tf, &x) {
                return Ok(x);
            }
        }
        self.of_a_type(t)?;
        let tf = self.force(t)?;
        let x = match self.ascribe_value(&tf, v.clone()) {
            // (A value the run knows of parts it does not, a HashMap of an
            // unknown key: of the type ascribed, not of its part's, unless
            // what is known of its own is apart from it, [n] no Bool.)
            Err(e) if e.kind == Kind::Unknown && !spent(&e) && self.force(&v).is_ok() => {
                if let Some(refused) = self.apart(&tf, &v)? {
                    return Err(refused);
                }
                if e.typed.is_none() || self.refines(&tf)? {
                    return Err(e);
                }
                self.made_unknown(&tf, &v)
            }
            x => x?,
        };
        if let (Some(c), Value::Type(u)) = (&mut self.checking, &*tf) {
            if !u.choices.is_empty() {
                c.unions.insert(Rc::as_ptr(&x) as *const u8 as usize, (Rc::downgrade(&x), tf.clone()));
            }
        }
        Ok(x)
    }
    fn ascribe_value(&mut self, tf: &V, v: V) -> Result<V> {
        let tf = tf.clone();
        if let Some(x) = self.typed_ascription(&tf, &v)? {
            return Ok(x);
        }
        // (A type no one knows may be the value's: only a call says.)
        let tf = self.decided_type(&tf);
        if typed::var_id(&tf).is_some() {
            return Ok(v);
        }
        if let Some(x) = self.decided_call(&tf, &v)? {
            return self.ascribe(&tf, x);
        }
        // (A type as written: what it makes, the value remembering it; a
        // Type given one is the type it makes.)
        if let Some((_, _, made)) = self.written_type(&tf) {
            let x = self.ascribe(&made, v)?;
            let x = shallow_copy(&x);
            self.remember_type(&x, tf.clone());
            return Ok(x);
        }
        // (A named refinement's failure names it: -1 is not in Positive.)
        if let Value::Type(ty) = &*tf {
            if let Some(f) = ty.family.as_ref().filter(|f| f.base.is_some()) {
                let base = self.force(f.base.as_ref().unwrap())?;
                // (What only the run knows is no constructed value.)
                let constructed = match self.force(&v) {
                    Ok(x) => matches!(&*x, Value::Variant { family: Some(_), .. }),
                    Err(e) if e.kind == Kind::Unknown => false,
                    Err(e) => return Err(e),
                };
                if matches!(&*base, Value::Type(b) if b.refine.is_some()) && !constructed {
                    if let Err(e) = self.ascribe(&base, v.clone()) {
                        return Err(match e.message.split_once(" is not in ") {
                            Some((shown, _)) if e.fault == Fault::Outside => runtime(format!("{shown} is not in {}", f.name)).of(Fault::Outside),
                            _ => e,
                        });
                    }
                }
            }
        }
        // (A refinement's value is its base's, for which its condition holds.)
        if let Value::Type(ty) = &*tf {
            if let (Some(cond), [base]) = (&ty.refine, ty.choices.as_slice()) {
                let (cond, base, name) = (cond.clone(), base.clone(), ty.name.clone());
                let made = self.ascribe(&base, v)?;
                let ok = self.apply_value(&cond, made.clone())?;
                // (A value only the run knows is in it where the path's facts
                // show its condition, as head's list is shown not empty.)
                let holds = match self.truthy(&ok) {
                    Err(e) if e.kind == Kind::Unknown && e.term.is_some() && self.checking.is_some() => self.refinement_shown(&e, &name)?,
                    r => r?,
                };
                if holds {
                    return Ok(made);
                }
                if let Some(e) = self.refused_by_condition(&made, &name) {
                    return Err(e);
                }
                let shown = show::render(self, &made, false)?;
                return Err(runtime(format!("{shown} is not in {}", if name.is_empty() { "the refinement" } else { &name })).of(Fault::Outside));
            }
        }
        if matches!(&*tf, Value::Type(t) if &*t.name == "Type" && t.family.is_none()) {
            let x = self.force(&v)?;
            if let Some((_, _, made)) = self.written_type(&x) {
                return Ok(made);
            }
        }
        if matches!(&*tf, Value::Record(_) | Value::Nil | Value::Cons(..)) && self.is_template(&tf)? {
            return self.template(&tf, &v);
        }
        if !matches!(&*tf, Value::Type(_)) {
            // A lambda read as a type is a function type (x : Int -> Int).
            if let Some(ft) = self.function_type(&tf)? {
                return self.ascribe(&ft, v);
            }
            // A function type's check (the parser makes a typed lambda).
            return self.apply_value(&tf, v);
        }
        // (A family of lists checks its length first: so many items, no more.)
        if let Value::Type(ty) = &*tf {
            if let (Some(step), 2) = (ty.counts, ty.arguments.len()) {
                self.known_length(&ty.arguments[0], &v, step)?;
                if let Value::Num(Numeric::Int(k), _) = &*self.force(&ty.arguments[0])? {
                    let size = k.to_i64().unwrap_or(0) * step as i64;
                    if !self.is_list(&v)? {
                        return err(format!("{} expects a list", ty.name));
                    }
                    let mut rest = v.clone();
                    for n in 0..size {
                        match self.cell(&rest)? {
                            Some((_, t)) => rest = t,
                            None => return Err(self.other_length(ty, size, &n.to_string())),
                        }
                    }
                    if self.cell(&rest)?.is_some() {
                        // (A static run counts it: the checker knows its length.)
                        if self.checking.is_some() {
                            if let Some(n) = self.finite_length(&v)? {
                                return Err(self.other_length(ty, size, &n.to_string()));
                            }
                        }
                        return Err(self.other_length(ty, size, &format!("at least {}", size + 1)));
                    }
                }
            }
        }
        // (A base type's member made from a named value unwraps it:
        // ((5 : Count) : Int) is 5.)
        let mut v = v;
        if let Value::Type(ty) = &*tf {
            if ty.family.is_none() && ty.arguments.is_empty() && (numbers::numeric_type_name(&ty.name) || matches!(&*ty.name, "String" | "Char" | "Bool")) {
                v = self.base_value(&v)?;
            }
        }
        if let Value::Type(ty) = &*tf {
            if ty.family.is_none() && ty.choices.is_empty() && numbers::numeric_type_name(&ty.name) {
                // (A value of a type the program declares is no number: it
                // converts as its to instance says, East : Int.)
                if matches!(&*self.force(&v)?, Value::Variant { family: Some(f), .. } if f.base.is_none()) {
                    if let Some(x) = self.declared_conversion(&tf, &v)? {
                        return Ok(x);
                    }
                }
                return self.cast(&ty.name, &v);
            }
        }
        match self.member(&tf, &v)? {
            Some(x) => Ok(x),
            // (A value not of the type converts as a to instance declares.)
            None => match self.declared_conversion(&tf, &v)? {
                Some(x) => Ok(x),
                None => {
                    // (Named by its type: Int is not a Bool; a union's
                    // members, Float is not one of Int | String.)
                    let given = self.type_of(&v)?;
                    let given = show::render(self, &given, false)?;
                    let union = matches!(&*tf, Value::Type(u) if u.choices.len() > 1 && u.refine.is_none());
                    // (A built-in type's constructor names what it expects;
                    // a String's are Chars.)
                    if matches!(&*tf, Value::Type(u) if &*u.name == "String" && u.family.is_none()) && self.is_list(&v)? {
                        return err("a String is a list of Char values");
                    }
                    if let Value::Type(u) = &*tf {
                        if self.checking.is_none() && u.family.is_none() && u.arguments.is_empty() && u.choices.is_empty() && u.refine.is_none() && u.counts.is_none() && upper(&u.name) && &*u.name != "Bool" && TYPE_NAMES.contains(&&*u.name) {
                            return err(format!("{0} constructor expects a {0} value", u.name));
                        }
                    }
                    if self.checking.is_some() && !union {
                        let wanted = show::render(self, &tf, false)?;
                        return Err(self.refused(unfit(&given, &wanted), &[v]));
                    }
                    // (An indexed family's value of other indices: expected
                    // Vec 3 Int, got Vec 4 Int.)
                    if let (Value::Type(u), Value::Variant { family: Some(g), .. }) = (&*tf, &*self.force(&v)?) {
                        if u.family.as_ref().is_some_and(|f| Family::same(f, g) && f.def.variants.iter().any(|w| w.result.is_some())) {
                            return err(format!("expected {}, got {given}", show::render(self, &tf, false)?));
                        }
                    }
                    err(format!("{} is not {} {}", given, if union { "one of" } else { "a" }, show::render(self, &tf, false)?))
                }
            },
        }
    }
    // What a program's to instance makes of v for type t, if it has one.
    fn declared_conversion(&mut self, t: &V, v: &V) -> Result<Option<V>> {
        if self.converting >= 8 || !self.attachments.contains_key(&FnKey::Native("to".into())) {
            return Ok(None);
        }
        // (Only an instance a program declares: the builtin's to String
        // writes any value, which makes nothing a String.)
        let to = self.lookup("to", &self.prelude.clone())?;
        let to = self.force(&to)?;
        self.converting += 1;
        let r = self.joined_call(&to, &[t.clone(), v.clone()]).and_then(|step| match step {
            Some(Step::Val(x)) => self.force(&x).map(Some),
            Some(Step::Tail(e, env)) => self.eval(&e, &env).and_then(|x| self.force(&x)).map(Some),
            None => Ok(None),
        });
        self.converting -= 1;
        match r {
            Ok(x) => Ok(x),
            Err(e) if e.kind == Kind::Runtime => Ok(None),
            Err(e) => Err(e),
        }
    }
    // A typed pattern's value: v as a member of t, or, for a type the
    // program declares, what its to instance makes of v ((b : Box Int) takes 3).
    fn pattern_member(&mut self, t: &V, v: &V) -> Result<Option<V>> {
        if let (Some(t), Some(x)) = (already(t), self.made(v)) {
            if plainly(&t, &x) {
                return Ok(Some(x));
            }
        }
        if let Some(r) = self.typed_member(t, v)? {
            return Ok(r);
        }
        // (The one clause's: what it may not take is no other's.)
        if self.checking.as_ref().is_some_and(|c| c.constraining) {
            if let Some(refused) = self.typed_refusal(t, v)? {
                return Err(refused);
            }
        } else if let Some(taken) = self.taken_by_value(t, v)? {
            return Ok(taken);
        }
        if let Value::Type(u) = &*self.force(t)? {
            if u.counts.is_some() {
                u.arguments.iter().take(1).try_for_each(|n| self.of_a_type(n))?;
            }
        }
        let was = std::mem::replace(&mut self.implicit, true);
        let r = self.pattern_member_of(t, v);
        self.implicit = was;
        r
    }
    // Whether the items of a list a List T takes may each be a T, as far as
    // they are known without computing anything: a number may convert to
    // another when used; another value not a T never is one.
    // A record as the list of its pairs, [a = 1] as [["a", 1]]; any other
    // value as it is.
    fn as_pairs(&mut self, v: &V) -> Result<V> {
        let x = self.force(v)?;
        Ok(match &*x {
            Value::Record(fields) => list_of(fields.iter().map(|(k, f)| list_of(vec![string(k), f.clone()])).collect()),
            _ => x,
        })
    }
    // (So are a constructed value's fields its type's parameters give:
    // Some "a" is no Option Int.)
    fn items_may_be(&mut self, t: &V, v: &V) -> Result<bool> {
        let t = self.force(t)?;
        let Value::Type(ty) = &*t else { return Ok(true) };
        if &*ty.name == "List" && ty.family.is_none() && ty.arguments.len() == 1 {
            // (A list a call makes: the type of the items its expression
            // makes, map (x -> "s") [1] no List Int.)
            if let Value::Thunk(_, Some(w)) = &**v {
                if w.call {
                    // (A union's is one of its members'.)
                    let wanted = self.force(&ty.arguments[0])?;
                    let members = match &*wanted {
                        Value::Type(u) if !u.choices.is_empty() => u.choices.iter().map(|c| self.force(c)).collect::<Result<_>>()?,
                        _ => vec![wanted],
                    };
                    let named = |m: &V| match &**m {
                        Value::Type(u) if !u.read && !typed::is_variable(u) && !matches!(&*u.name, "_" | "$any" | "Dynamic") && u.arguments.is_empty() && u.choices.is_empty() => Some(u.name.clone()),
                        _ => None,
                    };
                    if let Some(names) = members.iter().map(named).collect::<Option<Vec<Rc<str>>>>() {
                        if let Some(item) = w.env().and_then(|env| crate::describe::expr_item_type(self, &w.expr, &env)) {
                            let numeric = |n: &str| numbers::numeric_type_name(&item) && numbers::numeric_type_name(n);
                            if !names.iter().any(|n| item == *n || numeric(n)) {
                                return Ok(false);
                            }
                        }
                    }
                }
            }
            let mut cur = if known_now(v) { self.as_pairs(v)? } else { v.clone() };
            while known_now(&cur) {
                let Value::Cons(h, rest) = &*self.force(&cur)? else { break };
                let (h, rest) = (h.clone(), rest.clone());
                if !self.part_may_be(&ty.arguments[0], &h)? {
                    return Ok(false);
                }
                cur = rest;
            }
            return Ok(true);
        }
        let (Some(family), false) = (&ty.family, ty.arguments.is_empty()) else { return Ok(true) };
        if !known_now(v) {
            return Ok(true);
        }
        let Value::Variant { tag, fields, family: Some(g) } = &*self.force(v)? else { return Ok(true) };
        if !Family::same(family, g) {
            return Ok(true);
        }
        for (wanted, field) in self.field_types(ty, tag).unwrap_or_default().iter().zip(fields.clone()) {
            if let Some(wanted) = wanted {
                if !self.part_may_be(wanted, &field)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
    // Whether a part already known may be a member of a type: a number may
    // convert to another when used; another value not of the type never is.
    fn part_may_be(&mut self, t: &V, x: &V) -> Result<bool> {
        let item = self.force(t)?;
        if !known_now(x) || matches!(&*item, Value::Type(u) if self.takes_any(u) || &*u.name == "Dynamic") {
            return Ok(true);
        }
        if self.member(&item, x)?.is_some() {
            return Ok(true);
        }
        let numeric = matches!(&*item, Value::Type(u) if u.family.is_none() && numbers::numeric_type_name(&u.name));
        Ok(numeric && matches!(&*self.force(x)?, Value::Num(..)))
    }
    fn pattern_member_of(&mut self, t: &V, v: &V) -> Result<Option<V>> {
        // (A record template takes a record that has its fields: a pattern
        // fills in none, as ascription would.)
        if let Value::Record(slots) = &*self.force(t)? {
            // ([] is the empty record too.)
            let fields = match &*self.force(v)? {
                Value::Record(fields) => Some(fields.clone()),
                Value::Nil => Some(vec![]),
                _ => None,
            };
            if let Some(fields) = fields {
                if slots.iter().any(|(k, _)| &**k != "_" && !fields.iter().any(|(f, _)| f == k)) {
                    return Ok(None);
                }
            }
        }
        // (One named type's value is no other's, unwrapped or not: Age's for
        // Count.)
        if let (Value::Type(ty), Value::Variant { family: Some(g), .. }) = (&*self.force(t)?, &*self.force(v)?) {
            if let Some(f) = ty.family.as_ref().filter(|f| f.base.is_some()) {
                // (A refinement's base may be named: Small = (n : Pos) | n < 10
                // takes a Pos.)
                let refined = matches!(&*self.force(f.base.as_ref().unwrap())?, Value::Type(b) if b.refine.is_some());
                if g.base.is_some() && !Family::same(f, g) && !refined {
                    return Ok(None);
                }
            }
        }
        if let Some(x) = self.member(t, v)? {
            // (A list's items already known decide as their types would: ["a"]
            // is no List Int, which [1, 2.5] is, 2.5 converting when used.)
            if !self.items_may_be(t, v)? {
                return Ok(None);
            }
            // (A record template's fields already known are read to decide:
            // [x = "a"] is no [x : Int]; one still to compute waits.)
            // (So are a list template's items: [1, .2] is no [Int, Int].)
            let given = self.force(v)?;
            let (tf, made) = (self.force(t)?, self.force(&x)?);
            let template = matches!(&*tf, Value::Record(_)) || matches!(&*tf, Value::Nil | Value::Cons(..)) && self.repeated_type(&tf)?.is_none();
            let mut known: Vec<V> = vec![];
            match (&*made, &*given) {
                _ if !template => {}
                (Value::Record(fields), Value::Record(original)) => {
                    known = fields.iter().filter(|(k, _)| original.iter().any(|(o, f)| o == k && known_now(f))).map(|(_, f)| f.clone()).collect();
                }
                (Value::Record(_) | Value::Nil | Value::Cons(..), Value::Nil | Value::Cons(..)) => {
                    let items: Vec<V> = match &*made {
                        Value::Record(fields) => fields.iter().map(|(_, f)| f.clone()).collect(),
                        _ => self.elements(&made)?,
                    };
                    let mut cur = given.clone();
                    for item in items {
                        let Some((h, rest)) = self.cell(&cur)? else { break };
                        if known_now(&h) {
                            known.push(item);
                        }
                        cur = rest;
                    }
                }
                _ => {}
            }
            {
                for f in known {
                    match self.force(&f) {
                        Ok(_) => {}
                        Err(e) if e.kind == Kind::Runtime => return Ok(None),
                        Err(e) => return Err(e),
                    }
                }
            }
            return Ok(Some(x));
        }
        // (A named value matches its base's patterns, as its base value:
        // (n : Int) takes (5 : Count) as 5.)
        let x = self.force(v)?;
        if matches!(&*x, Value::Variant { family: Some(f), .. } if f.base.is_some()) && matches!(&*self.force(t)?, Value::Type(ty) if ty.family.is_none()) {
            let plain = self.base_value(&x)?;
            return self.member(t, &plain);
        }
        // (A type the program declares takes what its to instance makes;
        // so does any type, given a value of one: (n : Int) takes East.)
        let declared = matches!(&*x, Value::Variant { family: Some(f), .. } if f.base.is_none());
        if !declared && !matches!(&*self.force(t)?, Value::Type(ty) if ty.family.is_some()) {
            return Ok(None);
        }
        match self.declared_conversion(t, v)? {
            Some(x) => self.member(t, &x),
            None => Ok(None),
        }
    }

    // Structural equality: numbers by value, lists and records item by item.
    pub fn equal(&mut self, a: &V, b: &V) -> Result<bool> {
        // (Code naming what is unbound where it was written, a parameter in
        // a function's body, evaluates no further: it is itself, compared as
        // written. Lambda [x] [x] takes x -> x, its two x one name.)
        if let (Some((x, ex)), Some((y, ey))) = (self.written(a), self.written(b)) {
            if self.valueless(a, &x, &ex)? || self.valueless(b, &y, &ey)? {
                return self.same_code(&x, &ex, &y, &ey);
            }
        }
        let (a, b) = (self.force(a)?, self.force(b)?);
        // (A record is its pairs, in order: [x = 1] == [["x", 1]], as a
        // HashMap is its entries.)
        let listy = |x: &Value| matches!(x, Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..) | Value::Record(_) | Value::Map(_));
        if listy(&a) && listy(&b) {
            // (Endless lists of types, [Int..], compare as types, so they end.)
            match (self.repeated_type(&a)?, self.repeated_type(&b)?) {
                (Some(x), Some(y)) => return self.equal(&x, &y),
                (Some(_), None) | (None, Some(_)) => return Ok(false),
                _ => {}
            }
            if let (Value::Str(s, i), Value::Str(t, j)) = (&*a, &*b) {
                return Ok(s[*i..] == t[*j..]);
            }
            let (mut x, mut y) = (a.clone(), b.clone());
            loop {
                match (self.cell(&x)?, self.cell(&y)?) {
                    (None, None) => return Ok(true),
                    (Some((h, t)), Some((g, u))) => {
                        if !self.equal(&h, &g)? {
                            return Ok(false);
                        }
                        x = t;
                        y = u;
                    }
                    _ => return Ok(false),
                }
            }
        }
        // (A named value equals a plain value of its base by that value:
        // (5 : Count) == 5; two different names are never equal.)
        let named = |v: &Value| matches!(v, Value::Variant { family: Some(f), .. } if f.base.is_some());
        if named(&a) != named(&b) && !(matches!(&*a, Value::Variant { .. }) && matches!(&*b, Value::Variant { .. })) {
            let (x, y) = (self.base_value(&a)?, self.base_value(&b)?);
            return self.equal(&x, &y);
        }
        Ok(match (&*a, &*b) {
            (Value::Num(x, _), Value::Num(y, _)) => numbers::equal(x, y),
            (Value::Char(c), Value::Num(y, _)) | (Value::Num(y, _), Value::Char(c)) => numbers::equal(&Numeric::Int(BigInt::from_i64(*c as i64)), y),
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Char(x), Value::Char(y)) => x == y,
            (Value::Variant { tag: t, fields: f, .. }, Value::Variant { tag: u, fields: g, .. }) => {
                if t != u || f.len() != g.len() {
                    return Ok(false);
                }
                let (f, g) = (f.clone(), g.clone());
                for (x, y) in f.iter().zip(&g) {
                    if !self.equal(x, y)? {
                        return Ok(false);
                    }
                }
                true
            }
            // (A described type equals a bare one of its kind, typeOf (x -> x)
            // == Function, and another by its text, variables renamed.)
            (Value::Type(x), Value::Type(y)) if x.description.is_some() || y.description.is_some() => {
                let bare = |t: &TypeV| t.arguments.is_empty() && t.description.is_none() && t.choices.is_empty();
                if bare(x) || bare(y) {
                    x.name == y.name
                } else {
                    let (p, q) = (show::render(self, &a, false)?, show::render(self, &b, false)?);
                    canonical_type_text(&p) == canonical_type_text(&q)
                }
            }
            // (Against a type, a lambda is read as the type it spells out:
            // (a -> a) == typeOf (x -> x).)
            (Value::Type(_), Value::Closure { .. } | Value::Clauses(..)) | (Value::Closure { .. } | Value::Clauses(..), Value::Type(_)) => {
                let (t, f) = if matches!(&*a, Value::Type(_)) { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
                // (A lambda not read as a type is compared as it is written.)
                let ft = self.function_type(&f)?.unwrap_or(f);
                let (p, q) = (show::render(self, &t, false)?, show::render(self, &ft, false)?);
                canonical_type_text(&p) == canonical_type_text(&q)
            }
            // (A family of lists given its length is the list of that many
            // item types: Vect 3 Int == [Int,Int,Int].)
            (Value::Type(t), Value::Nil | Value::Cons(..)) | (Value::Nil | Value::Cons(..), Value::Type(t)) if t.counts == Some(1) && t.arguments.len() == 2 => {
                let (t, l) = (t.clone(), if matches!(&*a, Value::Type(_)) { b.clone() } else { a.clone() });
                let items = self.elements(&l)?;
                let n = match &*self.force(&t.arguments[0])? {
                    Value::Num(Numeric::Int(k), _) => k.to_i64().unwrap_or(-1),
                    _ => -1,
                };
                if n != items.len() as i64 {
                    return Ok(false);
                }
                for i in items {
                    if !self.equal(&i, &t.arguments[1])? {
                        return Ok(false);
                    }
                }
                true
            }
            // (A union is the set of its members' values, in any order; types
            // of lists are equal when each is within the other.)
            (Value::Type(x), Value::Type(y)) if (!x.choices.is_empty() && x.refine.is_none() || !y.choices.is_empty() && y.refine.is_none()) && !Rc::ptr_eq(&a, &b) => {
                let (a, b) = (a.clone(), b.clone());
                self.within(&a, &b)? && self.within(&b, &a)?
            }
            (Value::Type(x), Value::Type(y)) => {
                if x.name != y.name || x.arguments.len() != y.arguments.len() {
                    return Ok(false);
                }
                let (a, b) = (x.arguments.clone(), y.arguments.clone());
                for (p, q) in a.iter().zip(&b) {
                    if !self.equal(p, q)? {
                        return Ok(false);
                    }
                }
                true
            }
            (Value::Closure { .. } | Value::Clauses(..) | Value::Native(..), Value::Closure { .. } | Value::Clauses(..) | Value::Native(..)) if !Rc::ptr_eq(&a, &b) => {
                let (a, b) = (a.clone(), b.clone());
                self.functions_within(&a, &b)? && self.functions_within(&b, &a)?
            }
            // (Pointers are equal at one address.)
            (Value::Pointer(p), Value::Pointer(q)) => p.address == q.address,
            _ => Rc::ptr_eq(&a, &b),
        })
    }

    fn compare(&mut self, a: &V, b: &V) -> Result<Option<std::cmp::Ordering>> {
        let (a, b) = (self.force(a)?, self.force(b)?);
        match (&*a, &*b) {
            (Value::Num(x, _), Value::Num(y, _)) => numbers::compare(x, y),
            (Value::Char(x), Value::Char(y)) => Ok(Some(x.cmp(y))),
            (Value::Bool(x), Value::Bool(y)) => Ok(Some(x.cmp(y))),
            _ if self.is_list(&a)? && self.is_list(&b)? => {
                let (mut x, mut y) = (a.clone(), b.clone());
                loop {
                    match (self.cell(&x)?, self.cell(&y)?) {
                        (None, None) => return Ok(Some(std::cmp::Ordering::Equal)),
                        (None, Some(_)) => return Ok(Some(std::cmp::Ordering::Less)),
                        (Some(_), None) => return Ok(Some(std::cmp::Ordering::Greater)),
                        (Some((h, t)), Some((g, u))) => {
                            match self.compare(&h, &g)? {
                                Some(std::cmp::Ordering::Equal) => {}
                                other => return Ok(other),
                            }
                            x = t;
                            y = u;
                        }
                    }
                }
            }
            _ => Err(incomparable(&self.type_name(&a), &self.type_name(&b))),
        }
    }

    fn number(&mut self, v: &V) -> Result<Numeric> {
        let v = self.base_value(v)?;
        match &*v {
            Value::Num(n, _) => Ok(n.clone()),
            _ => err(format!("expected a number, not {}", self.type_name(&v))),
        }
    }

    // ---- operators over collections

    fn callable(v: &Value) -> bool {
        matches!(v, Value::Closure { .. } | Value::Clauses(..) | Value::Native(..)) || matches!(v, Value::Type(t) if type_arity(t) > 0)
    }

    // An arithmetic operator: on numbers, item by item on lists and records
    // (a number broadcast over one), and f * xs (xs * f) applies f to each.
    fn operate(&mut self, op: &str, a: &V, b: &V) -> Result<V> {
        let (l, r) = (self.force(a)?, self.force(b)?);
        for x in [&l, &r] {
            if let Value::Pending(p) = &**x {
                return Err(ambiguous(p));
            }
        }
        // (A named value with plain values of its base keeps the name:
        // (5 : Count) + 1 is a Count; two names do not mix.)
        if let Some(f) = self.named_operands(&l, &r)? {
            let (x, y) = (self.base_value(&l)?, self.base_value(&r)?);
            let v = self.operate(op, &x, &y)?;
            let t = Rc::new(Value::Type(Rc::new(TypeV { name: f.name.clone(), arguments: vec![], family: Some(f), choices: vec![], refine: None, counts: None, description: None, read: false })));
            return self.ascribe(&t, v);
        }
        if let Some(v) = self.promote(op, &l, &r)? {
            return Ok(v);
        }
        let (l, r) = (self.arithmetic_value(&l)?, self.arithmetic_value(&r)?);
        if op == "*" {
            if Engine::callable(&r) {
                return self.iterate_over(&l, &r);
            }
            if Engine::callable(&l) {
                return self.iterate_over(&r, &l);
            }
            for t in [&l, &r] {
                if let Value::Type(_) = &**t {
                    let name = show::render(self, t, false)?;
                    return Err(runtime(format!("{} is a type, not a function", name)).hint(format!("ascribe a value: (x : {})", name)));
                }
            }
        }
        self.array_arithmetic(op, &l, &r, true)
    }

    fn array_arithmetic(&mut self, op: &str, left: &V, right: &V, broadcast: bool) -> Result<V> {
        let (l, r) = (self.force(left)?, self.force(right)?);
        // (An item of a type the program declares is what its to instance
        // makes: [North,East] + 1.)
        let (l, r) = (self.arithmetic_value(&l)?, self.arithmetic_value(&r)?);
        // (Two plain numbers of one exactness: their arithmetic, read in place.)
        if let (Value::Num(x, None), Value::Num(y, None)) = (&*l, &*r) {
            if op != "%" && op != "^" && numbers::exact(x) == numbers::exact(y) {
                return Ok(num(numbers::arithmetic(op, x, y)?));
            }
        }
        let as_number = |v: &Value| -> Option<(Numeric, Option<Rc<str>>)> {
            match v {
                Value::Num(n, t) => Some((n.clone(), t.clone())),
                Value::Char(c) => Some((Numeric::Int(BigInt::from_i64(*c as i64)), Some("Char".into()))),
                _ => None,
            }
        };
        if let (Some((x, xn)), Some((y, yn))) = (as_number(&l), as_number(&r)) {
            // (Two fixed precisions do not mix: Float32 % Float64.)
            if let (Some(a), Some(b)) = (&xn, &yn) {
                if a != b && matches!(&**a, "Float32" | "Float64") && matches!(&**b, "Float32" | "Float64") {
                    return Err(mistyped(format!("cannot combine {a} and {b}")));
                }
            }
            if op == "%" {
                return Ok(num(numbers::integer_division("remainder", &x, &y)?));
            }
            // (Plain numbers need no type's rules.)
            if xn.is_none() && yn.is_none() && op != "^" && numbers::exact(&x) == numbers::exact(&y) {
                return Ok(num(numbers::arithmetic(op, &x, &y)?));
            }
            let (result, name) = numbers::typed_arithmetic(op, &x, xn.as_deref(), &y, yn.as_deref())?;
            return Ok(match (name.as_deref(), &result) {
                (Some("Char"), Numeric::Int(n)) => Rc::new(Value::Char(char::from_u32(n.to_i64().unwrap_or(0) as u32).unwrap_or('\0'))),
                _ => typed_num(result, name.map(|n| n.as_str().into())),
            });
        }
        let listy = |v: &Value| matches!(v, Value::Nil | Value::Cons(..) | Value::Range(..) | Value::Str(..));
        if self.checking.is_some() {
            // (The checker's arithmetic: a String is no number, and lists
            // combine item by item only at one length.)
            let text = |v: &Value| matches!(v, Value::Str(..));
            if text(&l) && !listy(&r) || text(&r) && !listy(&l) {
                let (a, b) = (self.checker_type(&l)?, self.checker_type(&r)?);
                return Err(self.refused(mistyped(format!("operator '{op}' cannot combine {a} and {b}")), &[l, r]));
            }
            if matches!(&*l, Value::Nil | Value::Cons(..)) && matches!(&*r, Value::Nil | Value::Cons(..)) {
                if let (Some(a), Some(b)) = (self.finite_length(&l)?, self.finite_length(&r)?) {
                    if a != b {
                        return Err(mistyped(format!("elementwise '{op}' needs equal lengths; got {a} and {b}")));
                    }
                }
            }
        }
        if listy(&l) && listy(&r) {
            let op = op.to_string();
            return Ok(deferred(move |e| {
                match (e.cell(&l)?, e.cell(&r)?) {
                    (None, None) => Ok(nil()),
                    (Some((h, t)), Some((g, u))) => {
                        let (o1, o2) = (op.clone(), op.clone());
                        Ok(cons(deferred(move |e| e.array_arithmetic(&o1, &h, &g, false)), deferred(move |e| e.array_arithmetic(&o2, &t, &u, false))))
                    }
                    _ => err("array shape mismatch: list lengths differ"),
                }
            }));
        }
        if let (Value::Record(f), Value::Record(g)) = (&*l, &*r) {
            if f.len() != g.len() || f.iter().any(|(k, _)| !g.iter().any(|(j, _)| j == k)) {
                return err("array shape mismatch: record keys differ");
            }
            let mut out = vec![];
            for (k, x) in f {
                let y = g.iter().find(|(j, _)| j == k).unwrap().1.clone();
                let (x, o) = (x.clone(), op.to_string());
                out.push((k.clone(), deferred(move |e| e.array_arithmetic(&o, &x, &y, false))));
            }
            return Ok(Rc::new(Value::Record(out)));
        }
        let numeric = |v: &Value| matches!(v, Value::Num(_, _));
        if broadcast && (numeric(&l) || numeric(&r)) {
            let scalar_left = numeric(&l);
            let (scalar, collection) = if scalar_left { (l.clone(), r.clone()) } else { (r.clone(), l.clone()) };
            if listy(&collection) {
                return Ok(broadcast_list(op.to_string(), scalar, collection, scalar_left));
            }
            if let Value::Record(fields) = &*collection {
                let mut out = vec![];
                for (k, x) in fields {
                    let (x, sc, o) = (x.clone(), scalar.clone(), op.to_string());
                    out.push((k.clone(), deferred(move |e| if scalar_left { e.array_arithmetic(&o, &sc, &x, true) } else { e.array_arithmetic(&o, &x, &sc, true) })));
                }
                return Ok(Rc::new(Value::Record(out)));
            }
        }
        if listy(&l) || listy(&r) || matches!(&*l, Value::Record(_)) || matches!(&*r, Value::Record(_)) {
            return err(format!("array arithmetic '{}' expects numeric leaves and matching shapes (got {} and {})", op, self.type_name(&l), self.type_name(&r)));
        }
        if self.checking.is_some() {
            let (a, b) = (self.checker_type(&l)?, self.checker_type(&r)?);
            return Err(self.refused(mistyped(format!("operator '{op}' cannot combine {a} and {b}")), &[l, r]));
        }
        err(format!("cannot apply '{}' to {} and {}", op, self.type_name(&l), self.type_name(&r)))
    }

    // A refusal of values where others are wanted: an action among them is not
    // the value it yields.
    fn refused(&mut self, e: Error, given: &[V]) -> Error {
        let action = given.iter().any(|v| match self.force(v) {
            Ok(x) => matches!(&*x, Value::Io(_)) || matches!(&*x, Value::Pending(p) if matches!(&**p, Pending::Return(_) | Pending::Bind(..))),
            Err(e) => e.0.typed.is_some_and(|t| matches!(&*t, Value::Type(u) if &*u.name == "IO" && u.family.is_none())),
        });
        if action { e.hint("bind its result first: `x <- action`") } else { e }
    }

    // f applied to each item of a list (a string's characters), each field of
    // a record ([key, value]), or each count below an integer.
    fn iterate_over(&mut self, seq: &V, f: &V) -> Result<V> {
        let seq = self.force(seq)?;
        let mut out = vec![];
        match &*seq {
            Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..) => {
                let mut cur = seq.clone();
                while let Some((h, t)) = self.cell(&cur)? {
                    let r = self.apply_value(f, h)?;
                    let r = self.force(&r)?;
                    if out.is_empty() && matches!(&*r, Value::Io(_) | Value::Pending(_)) {
                        // Iterating an action streams: each element's action as it is reached.
                        let (list, f) = (seq.clone(), f.clone());
                        return Ok(Rc::new(Value::Io(Rc::new(move |e: &mut Engine| {
                            let mut results = vec![];
                            let mut cur = list.clone();
                            while let Some((h, t)) = e.cell(&cur)? {
                                let a = e.apply_value(&f, h)?;
                                results.push(e.run_io(a)?);
                                cur = t;
                            }
                            Ok(IoStep::Done(list_of(results)))
                        }))));
                    }
                    out.push(r);
                    cur = t;
                }
            }
            Value::Record(fields) => {
                for (k, x) in fields.clone() {
                    let pair = list_of(vec![string(&k), x]);
                    out.push(self.apply_value(f, pair)?);
                }
            }
            Value::Num(Numeric::Int(n), _) => {
                let count = n.abs().to_i64().unwrap_or(0);
                for i in 0..count {
                    out.push(self.apply_value(f, int(if n.is_negative() { -i } else { i }))?);
                }
            }
            _ => return Err(runtime(format!("cannot iterate {}", self.type_name(&seq))).hint("expected a list, a string, a record, a HashMap, or an int count")),
        }
        if let Some(first) = out.first() {
            let first = self.force(first)?;
            if matches!(&*first, Value::Io(_) | Value::Pending(_)) {
                let actions = out.clone();
                return Ok(Rc::new(Value::Io(Rc::new(move |e: &mut Engine| {
                    let mut results = vec![];
                    for a in &actions {
                        results.push(e.run_io(a.clone())?);
                    }
                    Ok(IoStep::Done(list_of(results)))
                }))));
            }
        }
        Ok(list_of(out))
    }

    // ---- values as sets

    fn ordered(&self, v: &Value) -> bool {
        matches!(v, Value::Num(..) | Value::Char(_) | Value::Bool(_))
    }
    // An ordered value's place (False 0, True 1, a Char its code point).
    fn rank(&mut self, v: &V) -> Result<Numeric> {
        Ok(match &**v {
            Value::Bool(b) => Numeric::Int(BigInt::from_i64(*b as i64)),
            Value::Char(c) => Numeric::Int(BigInt::from_i64(*c as i64)),
            Value::Num(n, _) => n.clone(),
            _ => return err("not an ordered value"),
        })
    }
    fn set_kind(&mut self, v: &V) -> Result<Option<&'static str>> {
        let v = self.force(v)?;
        Ok(match &*v {
            Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..) => Some("sequence"),
            Value::Record(_) | Value::Map(_) => Some("graph"),
            // (A function is its clauses, a type only where one is expected.)
            Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) => Some("function"),
            _ if self.is_type_value(&v)? => Some("type"),
            Value::Num(..) | Value::Char(_) | Value::Bool(_) => Some("ordered"),
            _ => None,
        })
    }
    fn of_values(&mut self, vs: &[V]) -> Result<bool> {
        if vs.is_empty() {
            return Ok(false);
        }
        for v in vs {
            match self.set_kind(v)? {
                None | Some("type") => return Ok(false),
                _ => {}
            }
        }
        Ok(true)
    }
    // A value's (position or key, value) pairs.
    fn set_pairs(&mut self, v: &V) -> Result<Vec<(V, V)>> {
        let v = self.force(v)?;
        Ok(match &*v {
            Value::Record(fields) => fields.iter().map(|(k, x)| (string(k), x.clone())).collect(),
            Value::Map(pairs) => pairs.to_vec(),
            _ => self.elements(&v)?.into_iter().enumerate().map(|(i, x)| (int(i as i64), x)).collect(),
        })
    }
    fn set_at(&mut self, v: &V, key: &V) -> Result<Option<V>> {
        for (k, x) in self.set_pairs(v)? {
            if self.equal(&k, key)? {
                return Ok(Some(x));
            }
        }
        Ok(None)
    }
    // a <= b: a's set within b's.
    pub fn subset(&mut self, a: &V, b: &V) -> Result<bool> {
        let (ka, kb) = (self.set_kind(a)?, self.set_kind(b)?);
        // (Types compare as types, a list of types beside one too, [] being the
        // empty list's; a type beside a value compares nothing.)
        if ka == Some("type") || kb == Some("type") {
            let mut both = true;
            for v in [a, b] {
                both = both && (matches!(&*self.force(v)?, Value::Nil) || self.is_type_value(v)?);
            }
            if both {
                return self.within(a, b);
            }
        }
        let same = ka == kb && ka.is_some() && (ka != Some("sequence") || matches!(&*self.force(a)?, Value::Str(..)) == matches!(&*self.force(b)?, Value::Str(..)));
        if !same {
            if self.checking.is_some() {
                if self.through_dynamic(a)? || self.through_dynamic(b)? {
                    return Err(self.unknown());
                }
                let (x, y) = (self.checker_type(a)?, self.checker_type(b)?);
                let refused = self.refused(incomparable(&x, &y), &[a.clone(), b.clone()]);
                // (A list beside a value: each of its items may be meant.)
                return Err(if refused.hint.is_none() && (ka == Some("sequence")) != (kb == Some("sequence")) {
                    refused.hint("compare each item: `(< 2) * xs`, or `all (< 2) xs`")
                } else {
                    refused
                });
            }
            let (x, y) = (show::render(self, a, false)?, show::render(self, b, false)?);
            return Err(incomparable(&x, &y).hint("both are numbers, lists, strings, records, functions or types"));
        }
        match ka {
            Some("ordered") => {
                let (x, y) = (self.force(a)?, self.force(b)?);
                let (x, y) = (self.rank(&x)?, self.rank(&y)?);
                Ok(numbers::compare(&x, &y)? != Some(std::cmp::Ordering::Greater))
            }
            Some("sequence") => {
                let (mut x, mut y) = (a.clone(), b.clone());
                loop {
                    let Some((h, t)) = self.cell(&x)? else { return Ok(true) };
                    let Some((g, u)) = self.cell(&y)? else { return Ok(false) };
                    if !self.equal(&h, &g)? {
                        return Ok(false);
                    }
                    x = t;
                    y = u;
                }
            }
            Some("function") => self.functions_within(a, b),
            _ => {
                for (k, x) in self.set_pairs(a)? {
                    match self.set_at(b, &k)? {
                        Some(y) if self.equal(&x, &y)? => {}
                        _ => return Ok(false),
                    }
                }
                Ok(true)
            }
        }
    }
    // Whether every value of type a is one of b.
    fn within(&mut self, a: &V, b: &V) -> Result<bool> {
        let (a, b) = (self.force(a)?, self.force(b)?);
        let shaped = |x: &Value| matches!(x, Value::Type(u) if !u.choices.is_empty() && u.refine.is_none());
        if (shaped(&a) || shaped(&b)) && self.list_shaped(&a)? && self.list_shaped(&b)? {
            return self.shape_within(&a, &b, &mut HashSet::new());
        }
        // (A union's equality is read through within, below.)
        let union = |x: &Value| matches!(x, Value::Type(u) if !u.choices.is_empty() && u.refine.is_none());
        if Rc::ptr_eq(&a, &b) || !union(&a) && !union(&b) && self.equal(&a, &b)? {
            return Ok(true);
        }
        // (A union, a list or record of types beside one too: each member's.)
        if let Value::Type(x) = &*a {
            if union(&a) {
                for c in x.choices.clone() {
                    if !self.within(&c, &b)? {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
        }
        if let Value::Type(y) = &*b {
            if union(&b) {
                for c in y.choices.clone() {
                    if self.within(&a, &c)? {
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
        }
        let (Value::Type(x), Value::Type(y)) = (&*a, &*b) else {
            // (What a record's type holds are records.)
            if let (Value::Record(_), Value::Type(y)) = (&*a, &*b) {
                return Ok(matches!(&*y.name, "Record" | "_" | "$any" | "Dynamic") && y.family.is_none());
            }
            // (A list or record of types beside a type: each item's.)
            if let (Value::Nil | Value::Cons(..), Value::Type(y)) = (&*a, &*b) {
                if &*y.name == "List" {
                    // (An endless list of one type, [Int..], is that type's.)
                    if let Some(item) = self.repeated_type(&a)? {
                        return match y.arguments.first() {
                            Some(t) => self.within(&item, &t.clone()),
                            None => Ok(true),
                        };
                    }
                    let items = self.elements(&a)?;
                    return Ok(match y.arguments.first() {
                        Some(t) => {
                            let t = t.clone();
                            let mut all = true;
                            for i in items {
                                if !self.within(&i, &t)? {
                                    all = false;
                                }
                            }
                            all
                        }
                        None => true,
                    });
                }
            }
            return Ok(false);
        };
        if matches!(&*y.name, "_" | "$any" | "Dynamic") {
            return Ok(true);
        }
        if x.refine.is_some() && x.choices.len() == 1 {
            let base = x.choices[0].clone();
            return self.within(&base, &b);
        }
        // (A type given _ holds it given anything there: Option Int <= Option
        // _; given a type within another, the values it holds are within:
        // List Int <= List Number.)
        let same_family = match (&x.family, &y.family) {
            (Some(f), Some(g)) => Family::same(f, g),
            (None, None) => true,
            _ => false,
        };
        if !y.arguments.is_empty() && x.name == y.name && same_family && x.arguments.len() == y.arguments.len() {
            for (p, q) in x.arguments.clone().iter().zip(y.arguments.clone().iter()) {
                let any = matches!(&*self.force(q)?, Value::Type(t) if matches!(&*t.name, "_" | "$any") && t.family.is_none());
                if !any && !self.within(p, q)? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        if numbers::numeric_type_name(&x.name) && numbers::numeric_type_name(&y.name) {
            return Ok(numbers::numeric_within(&x.name, &y.name));
        }
        Ok(false)
    }
    // A function as its clauses, written alike: a lambda's one, curried
    // (x, y -> e is x -> y -> e).
    // A function's clauses, each through the lambdas written in its body:
    // x -> y -> e is the clause x, y -> e.
    // A function as written, compared as the set of its clauses: its
    // clauses (a lambda the one clause of its parameters, a builtin its
    // prelude definition), where its names are bound, and the arguments
    // given it so far.
    fn written_function(&mut self, f: &V) -> Result<Option<(Vec<Clause>, Env, Vec<V>)>> {
        let f = self.definition_of(f)?;
        Ok(match &*f {
            Value::Closure { params, body, env, applied, .. } => {
                Some((vec![Clause { params: params.iter().map(|p| Pattern::Var(p.clone())).collect(), body: body.clone(), guard: None }], env.clone(), applied.clone()))
            }
            Value::Clauses(cf, applied) => Some((cf.clauses.clone(), cf.env.clone(), applied.clone())),
            _ => None,
        })
    }
    // A function given no arguments yet as its clauses, to join or meet.
    fn function_clauses(&mut self, f: &V) -> Result<Option<(Vec<Clause>, Env)>> {
        Ok(self.written_function(f)?.filter(|(_, _, applied)| applied.is_empty()).map(|(clauses, env, _)| (clauses, env)))
    }
    // A clause as it is written, for comparing: its parameters through the
    // lambdas its body is, and the names they bind renamed in order, as
    // text ((+ 1) reads as x -> x + 1, f x = x + 1 as f = x -> x + 1), with
    // the names it reads from outside.
    fn clause_code(&self, c: &Clause, env: &Env) -> (String, Vec<Rc<str>>) {
        self.body_code(&self.flat_clause(c.clone(), env), env, None)
    }
    // (within: a clause this one takes all the arguments of, as whose own it
    // reads: x -> x + 1 within (n : Int) is (n : Int) -> n + 1. A name the
    // other has none for stays apart, as x does within 0.)
    fn body_code(&self, c: &Clause, env: &Env, within: Option<&Clause>) -> (String, Vec<Rc<str>>) {
        let lambda = self.prelude.get("Lambda");
        let is_lambda = |n: &str| env.get(n).zip(lambda.clone()).is_some_and(|(x, y)| Rc::ptr_eq(&x, &y));
        let (mut names, mut count) = (HashMap::new(), 0);
        let params: Vec<Pattern> = within.unwrap_or(c).params.iter().map(|p| canonical_pattern(p, &mut names, &mut count, &is_lambda)).collect();
        if let Some(a) = within {
            let theirs = std::mem::take(&mut names);
            for (q, p) in c.params.iter().zip(&a.params) {
                same_places(q, p, &mut |x, n| {
                    let place = n.and_then(|n| theirs.get(&n).cloned()).unwrap_or_else(|| format!("#only {x}").into());
                    names.insert(x, place);
                });
            }
        }
        let guard = c.guard.as_ref().map(|g| canonical_code(g, &names, &mut count, &is_lambda));
        let body = canonical_code(&c.body, &names, &mut count, &is_lambda);
        // (A name from outside is its place, compared by its value.)
        let mut free = vec![];
        for e in guard.iter().chain(std::iter::once(&body)) {
            free_names(e, &mut free);
        }
        free.retain(|n| !n.starts_with('#'));
        let places: HashMap<Rc<str>, Rc<str>> = free.iter().enumerate().map(|(k, n)| (n.clone(), format!("@{}", k).into())).collect();
        let (guard, body) = (guard.map(|g| crate::ast::rename_names(&g, &places)), crate::ast::rename_names(&body, &places));
        let text = format!("{} = {}", clause_key(&"".into(), &Clause { params, body: body.clone(), guard }), crate::printer::source(&body));
        (text, free)
    }
    // A clause's parameters through the lambdas its body is, up to a guard,
    // which ends them: x, y -> e, x -> y -> e and Lambda [x] [Lambda [y] [e]]
    // are each [x, y] and e.
    fn flat_clause(&self, mut c: Clause, env: &Env) -> Clause {
        let lambda = self.prelude.get("Lambda");
        while c.guard.is_none() {
            let mut body = c.body.clone();
            while let Expr::Block { stmts, .. } = &*body.clone() {
                match stmts.as_slice() {
                    [one] => body = one.clone(),
                    _ => break,
                }
            }
            let body = lambda_call(&body, &|n| env.get(n).zip(lambda.clone()).is_some_and(|(x, y)| Rc::ptr_eq(&x, &y))).unwrap_or(body);
            match &*body {
                Expr::Lambda { params, body } => {
                    c.params.extend(params.iter().map(|n| Pattern::Var(n.clone())));
                    c.body = body.clone();
                }
                Expr::PatternLambda { params, body, guard } => {
                    c.params.extend(params.iter().cloned());
                    c.body = body.clone();
                    c.guard = guard.clone();
                }
                _ => break,
            }
        }
        c
    }
    // Whether the names two pieces of code read from outside, in their
    // places, are bound alike: the same name unbound in both, or equal values.
    fn same_names(&mut self, xs: &[Rc<str>], ex: &Env, ys: &[Rc<str>], ey: &Env) -> Result<bool> {
        for (m, n) in xs.iter().zip(ys) {
            match (ex.get(m), ey.get(n)) {
                (None, None) if m == n => {}
                (Some(u), Some(v)) => {
                    if !Rc::ptr_eq(&u, &v) && !self.equal(&u, &v)? {
                        return Ok(false);
                    }
                }
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
    // Whether a clause is one of others, written alike.
    fn has_clause(&mut self, c: &Clause, ec: &Env, others: &[Clause], eo: &Env) -> Result<bool> {
        let (text, free) = self.clause_code(c, ec);
        for d in others {
            let (other, names) = self.clause_code(d, eo);
            if other == text && self.same_names(&free, ec, &names, eo)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    // Whether a clause is covered by others: the first of them to take every
    // argument it takes (the most specific) has no guard or the same, and the
    // same body.
    fn covered(&mut self, c: &Clause, ec: &Env, others: &[Clause], eo: &Env) -> Result<bool> {
        if self.has_clause(c, ec, others, eo)? {
            return Ok(true);
        }
        let c = self.flat_clause(c.clone(), ec);
        let mut first: Option<Clause> = None;
        for d in others {
            let d = self.flat_clause(d.clone(), eo);
            if self.takes_all(&d, &c, eo)? && match &first {
                Some(f) => self.more_specific(&d, f, eo)?,
                None => true,
            } {
                first = Some(d);
            }
        }
        let Some(d) = first else { return Ok(false) };
        let bare = Clause { guard: c.guard.clone().filter(|_| d.guard.is_some()), ..c.clone() };
        let ((text, free), (other, names)) = (self.body_code(&bare, ec, None), self.body_code(&d, eo, Some(&c)));
        Ok(text == other && self.same_names(&free, ec, &names, eo)?)
    }
    // Whether every clause of a is covered by b's, both given equal arguments
    // so far: a <= b for functions. A pair already being compared counts as
    // within (a function naming itself).
    fn functions_within(&mut self, a: &V, b: &V) -> Result<bool> {
        let (fa, fb) = (self.force(a)?, self.force(b)?);
        if Rc::ptr_eq(&fa, &fb) {
            return Ok(true);
        }
        let pair = (Rc::as_ptr(&fa) as usize, Rc::as_ptr(&fb) as usize);
        if self.comparing.contains(&pair) {
            return Ok(true);
        }
        let (Some((x, ex, p)), Some((y, ey, q))) = (self.written_function(&fa)?, self.written_function(&fb)?) else {
            // (A native no definition models is its name and arguments.)
            return Ok(match (&*fa, &*fb) {
                (Value::Native(Native { kind: NativeKind::Named(m), .. }, p), Value::Native(Native { kind: NativeKind::Named(n), .. }, q)) if m == n && p.len() == q.len() => {
                    let (p, q) = (p.clone(), q.clone());
                    let mut same = true;
                    for (u, v) in p.iter().zip(&q) {
                        same = same && self.equal(u, v)?;
                    }
                    same
                }
                _ => false,
            });
        };
        self.comparing.push(pair);
        let within = (|| {
            if p.len() != q.len() {
                return Ok(false);
            }
            for (u, v) in p.iter().zip(&q) {
                if !self.equal(u, v)? {
                    return Ok(false);
                }
            }
            for c in &x {
                if !self.covered(c, &ex, &y, &ey)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })();
        self.comparing.retain(|x| *x != pair);
        within
    }
    // Clauses written in one scope brought to another: a name they read that
    // is another there gets one of its own, in a scope over it.
    fn brought(&mut self, clauses: &mut [Clause], from: &Env, to: &Env) -> Env {
        let here = scope(Some(to), false);
        let mut names: HashMap<Rc<str>, Rc<str>> = HashMap::new();
        for c in clauses.iter() {
            let bound: Vec<Rc<str>> = c.params.iter().flat_map(pattern_names).collect();
            let mut free = vec![];
            for e in c.guard.iter().chain(std::iter::once(&c.body)) {
                free_names(e, &mut free);
            }
            for n in free {
                let Some(v) = from.get(&n).filter(|_| !bound.contains(&n) && !names.contains_key(&n)) else { continue };
                if to.get(&n).is_some_and(|w| Rc::ptr_eq(&v, &w)) {
                    continue;
                }
                let new: Rc<str> = match to.get(&n) {
                    None => n.clone(),
                    Some(_) => (2..).map(|k| format!("{n}{k}")).find(|m| here.get(m).is_none() && from.get(m).is_none()).unwrap().into(),
                };
                here.set(&new, v);
                names.insert(n, new);
            }
        }
        for c in clauses {
            let mut names = names.clone();
            names.retain(|n, _| !c.params.iter().flat_map(pattern_names).any(|p| p == *n));
            c.guard = c.guard.as_ref().map(|g| crate::ast::rename_free(g, &names));
            c.body = crate::ast::rename_free(&c.body, &names);
        }
        here
    }
    fn function_of(&mut self, clauses: Vec<Clause>, env: Env) -> V {
        let arity = clauses[0].params.len();
        Rc::new(Value::Clauses(Rc::new(ClauseFn { name: "<lambda>".into(), clauses, arity, env, fallback: None, shape: Default::default() }), vec![]))
    }

    // a | b of values: the greater of two ordered values, else both sets'
    // pairs (a list of which the other is a prefix, records agreeing).
    fn joined(&mut self, a: &V, b: &V) -> Result<V> {
        let (ka, kb) = (self.set_kind(a)?, self.set_kind(b)?);
        if ka == Some("function") && kb == Some("function") {
            let (Some((mut x, env)), Some((y, ey))) = (self.function_clauses(a)?, self.function_clauses(b)?) else {
                return err("'|' joins functions given no arguments yet");
            };
            let (m, n) = (x[0].params.len(), y[0].params.len());
            if m != n {
                return err(format!("'|' joins functions taking as many arguments: {m} and {n}"));
            }
            let mut missing = vec![];
            for c in y {
                if !self.has_clause(&c, &ey, &x, &env)? {
                    missing.push(c);
                }
            }
            let env = self.brought(&mut missing, &ey, &env);
            x.extend(missing);
            return Ok(self.function_of(x, env));
        }
        if ka != kb {
            let (x, y) = (show::render(self, a, false)?, show::render(self, b, false)?);
            return Err(runtime(format!("cannot apply '|' to {} and {}", x, y)).hint("both are numbers, lists, strings, records, functions or types"));
        }
        match ka {
            Some("ordered") => {
                let (x, y) = (self.force(a)?, self.force(b)?);
                let (p, q) = (self.rank(&x)?, self.rank(&y)?);
                Ok(if numbers::compare(&p, &q)? != Some(std::cmp::Ordering::Less) { x } else { y })
            }
            Some("sequence") => {
                if self.subset(a, b)? {
                    return Ok(b.clone());
                }
                if self.subset(b, a)? {
                    return Ok(a.clone());
                }
                let text = matches!(&*self.force(a)?, Value::Str(..));
                let (x, y) = (show::render(self, a, false)?, show::render(self, b, false)?);
                err(format!("{} | {} is no {}: neither starts the other", x, y, if text { "string" } else { "list" }))
            }
            _ => {
                for (k, x) in self.set_pairs(b)? {
                    if let Some(y) = self.set_at(a, &k)? {
                        if !self.equal(&x, &y)? {
                            let (p, q, r) = (show::render(self, a, false)?, show::render(self, b, false)?, show::render(self, &k, false)?);
                            return err(format!("{} | {} disagree at {}", p, q, r));
                        }
                    }
                }
                match (&*self.force(a)?, &*self.force(b)?) {
                    (Value::Record(f), Value::Record(g)) => {
                        let mut out = f.clone();
                        out.extend(g.iter().filter(|(k, _)| !f.iter().any(|(j, _)| j == k)).cloned());
                        Ok(Rc::new(Value::Record(out)))
                    }
                    _ => err("cannot apply '|' to these values"),
                }
            }
        }
    }
    // a & b of values: the lesser of two ordered values, the common prefix,
    // the fields both have alike.
    fn common(&mut self, a: &V, b: &V) -> Result<V> {
        let ka = self.set_kind(a)?;
        if ka == Some("function") {
            if let (Some((x, env)), Some((y, ey))) = (self.function_clauses(a)?, self.function_clauses(b)?) {
                let mut shared = vec![];
                for c in &x {
                    if self.covered(c, &env, &y, &ey)? {
                        shared.push(c.clone());
                    }
                }
                let mut others = vec![];
                for c in y {
                    if self.covered(&c, &ey, &x, &env)? && !self.has_clause(&c, &ey, &shared, &env)? {
                        others.push(c);
                    }
                }
                let env = self.brought(&mut others, &ey, &env);
                shared.extend(others);
                if !shared.is_empty() {
                    return Ok(self.function_of(shared, env));
                }
            } else if self.equal(a, b)? {
                return Ok(a.clone());
            }
            let (p, q) = (show::render(self, a, false)?, show::render(self, b, false)?);
            return err(format!("({}) & ({}) share no clause", p, q));
        }
        match ka {
            Some("ordered") => {
                let (x, y) = (self.force(a)?, self.force(b)?);
                let (p, q) = (self.rank(&x)?, self.rank(&y)?);
                Ok(if numbers::compare(&p, &q)? != Some(std::cmp::Ordering::Greater) { x } else { y })
            }
            Some("sequence") => {
                let text = matches!(&*self.force(a)?, Value::Str(..));
                let mut out = vec![];
                let (mut x, mut y) = (a.clone(), b.clone());
                while let (Some((h, t)), Some((g, u))) = (self.cell(&x)?, self.cell(&y)?) {
                    if !self.equal(&h, &g)? {
                        break;
                    }
                    out.push(h);
                    x = t;
                    y = u;
                }
                if text {
                    let mut s = String::new();
                    for c in &out {
                        if let Value::Char(ch) = &*self.force(c)? {
                            s.push(*ch);
                        }
                    }
                    return Ok(string(&s));
                }
                Ok(list_of(out))
            }
            _ => {
                let mut both = vec![];
                for (k, x) in self.set_pairs(a)? {
                    if let Some(y) = self.set_at(b, &k)? {
                        if self.equal(&x, &y)? {
                            both.push((k, x));
                        }
                    }
                }
                let mut fields = vec![];
                for (k, x) in both {
                    fields.push((Rc::<str>::from(self.text_of(&k)?.as_str()), x));
                }
                Ok(Rc::new(Value::Record(fields)))
            }
        }
    }

    // ---- natives

    // What the program prints: kept for its caller, or written out at once.
    pub fn write(&mut self, text: &str, newline: bool) {
        if self.echo {
            crate::host::print(text, newline);
            return;
        }
        self.stdout.push_str(text);
        if newline {
            self.stdout.push('\n');
        }
    }
    // What an action yields, as a type, found without running it: a native
    // action's own result, a chain's last step (a continuation that ignores
    // its argument, or is given a return's value), a return's value; a
    // chain whose step needs what an action yields yields some a.
    fn yields(&mut self, v: &V, depth: usize) -> Result<Option<V>> {
        if depth > 64 {
            return Ok(None);
        }
        let v = self.force(v)?;
        Ok(match &*v {
            Value::Io(_) => self.io_types.get(&(Rc::as_ptr(&v) as *const u8 as usize)).filter(|(w, _)| w.upgrade().is_some_and(|h| Rc::ptr_eq(&h, &v))).map(|(_, t)| t.clone()),
            Value::Pending(p) => match &**p {
                // (A function's argument is any a: its body is typed for all.)
                Pending::Return(x) if matches!(&**x, Value::Thunk(_, Some(w)) if w.call) => Some(type_named("a")),
                Pending::Return(x) => Some(self.type_of(&x.clone())?),
                Pending::Throw(_) | Pending::Call(..) => None,
                Pending::Bind(m, f) => {
                    let (m, f) = (self.force(m)?, self.force(f)?);
                    let ignores = matches!(&*f, Value::Clauses(cf, a) if a.is_empty() && cf.clauses.len() == 1 && matches!(cf.clauses[0].params.as_slice(), [Pattern::Wildcard]));
                    let given = match &*m {
                        Value::Pending(p) => match &**p {
                            Pending::Return(x) => Some(x.clone()),
                            _ => None,
                        },
                        _ => None,
                    };
                    let next = match (ignores, given) {
                        (true, _) => Some(self.apply_value(&f, nil())?),
                        (false, Some(x)) => Some(self.apply_value(&f, x)?),
                        _ => None,
                    };
                    match next {
                        Some(n) => self.yields(&n, depth + 1)?,
                        None => Some(type_named("a")),
                    }
                }
            },
            _ => None,
        })
    }
    // An action that yields a value of a known type.
    fn typed_action(&mut self, result: V, f: impl Fn(&mut Engine) -> Result<IoStep> + 'static) -> Step {
        let v = Rc::new(Value::Io(Rc::new(f)));
        if self.io_types.len() >= self.io_types_kept {
            self.io_types.retain(|_, (w, _)| w.strong_count() > 0);
            self.io_types_kept = (self.io_types.len() * 2).max(64);
        }
        self.io_types.insert(Rc::as_ptr(&v) as *const u8 as usize, (Rc::downgrade(&v), result));
        Step::Val(v)
    }
    // A function taking one more argument, as a resource's callbacks are.
    fn unary(&mut self, f: &V, role: &str) -> Result<V> {
        let g = self.force(f)?;
        let arity = match &*g {
            Value::Native(n, a) => n.arity as isize - a.len() as isize,
            Value::Clauses(cf, a) => cf.arity as isize - a.len() as isize,
            Value::Closure { params, at, .. } => (params.len() - at) as isize,
            _ => -1,
        };
        if arity != 1 {
            return err(format!("{role} must take one remaining argument"));
        }
        Ok(g)
    }
    // Lazy data finished while a resource is alive: callables, actions and
    // references cannot escape through it.
    fn scoped_data(&mut self, v: &V, ancestors: &mut Vec<usize>) -> Result<V> {
        let x = self.reference(v)?;
        let key = Rc::as_ptr(&x) as *const u8 as usize;
        if ancestors.contains(&key) {
            return err("resource scope cannot return cyclic data");
        }
        if matches!(&*x, Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) | Value::Mutable(_) | Value::Type(_) | Value::Io(_)) {
            return err("resource scope must return data, not a callable, action or reference");
        }
        ancestors.push(key);
        let made = match &*x {
            Value::Nil | Value::Cons(..) | Value::Range(..) => {
                let mut items = vec![];
                for i in self.elements(&x)? {
                    items.push(self.scoped_data(&i, ancestors)?);
                }
                list_of(items)
            }
            Value::Record(fields) => {
                let mut out = vec![];
                for (k, f) in fields.clone() {
                    out.push((k, self.scoped_data(&f, ancestors)?));
                }
                Rc::new(Value::Record(out))
            }
            Value::Variant { tag, fields, family } => {
                let mut out = vec![];
                for f in fields.clone() {
                    out.push(self.scoped_data(&f, ancestors)?);
                }
                Rc::new(Value::Variant { tag: tag.clone(), fields: out, family: family.clone() })
            }
            _ => x.clone(),
        };
        ancestors.pop();
        Ok(made)
    }
    fn action(&mut self, f: impl Fn(&mut Engine) -> Result<IoStep> + 'static) -> Step {
        Step::Val(Rc::new(Value::Io(Rc::new(f))))
    }

    fn call_native(&mut self, name: &str, mut args: Vec<V>) -> Result<Step> {
        let a = args[0].clone();
        let v = match name {
            "intrinsics.add" => self.operate("+", &args[0], &args[1])?,
            "intrinsics.sub" => self.operate("-", &args[0], &args[1])?,
            "intrinsics.mul" => self.operate("*", &args[0], &args[1])?,
            "intrinsics.div" => self.operate("/", &args[0], &args[1])?,
            "intrinsics.mod" => self.operate("%", &args[0], &args[1])?,
            "intrinsics.pow" => self.operate("^", &args[0], &args[1])?,
            "intrinsics.negate" => self.negate(&a)?,
            "intrinsics.eq" => boolean(self.equal(&args[0], &args[1])?),
            "intrinsics.ne" => boolean(!self.equal(&args[0], &args[1])?),
            "intrinsics.lt" | "intrinsics.gt" | "intrinsics.le" | "intrinsics.ge" => {
                // Values compare as sets: a <= b when a's is within b's, a < b
                // when b's also has more (ordered values by their places).
                let (l, r) = (self.force(&args[0])?, self.force(&args[1])?);
                let (l, r) = if self.named_operands(&l, &r)?.is_some() { (self.base_value(&l)?, self.base_value(&r)?) } else { (l, r) };
                let op = match name { "intrinsics.lt" => "<", "intrinsics.gt" => ">", "intrinsics.le" => "<=", _ => ">=" };
                if let Some(v) = self.promote(op, &l, &r)? {
                    return Ok(Step::Val(v));
                }
                let (small, large) = if name == "intrinsics.lt" || name == "intrinsics.le" { (l, r) } else { (r, l) };
                let strict = name == "intrinsics.lt" || name == "intrinsics.gt";
                // (Whether small and large are the operands in their written order.)
                let written_order = name == "intrinsics.lt" || name == "intrinsics.le";
                if self.ordered(&small) && self.ordered(&large) {
                    use std::cmp::Ordering::*;
                    let o = numbers::compare(&self.rank(&small)?, &self.rank(&large)?)?;
                    boolean(match o {
                        None => false,
                        Some(o) => if strict { o == Less } else { o != Greater },
                    })
                } else {
                    let within = match self.subset(&small, &large) {
                        // (The operands are named as written: a > b compares
                        // a and b.)
                        Err(mut e) if !written_order && e.fault == Fault::Incomparable => {
                            let (x, y) = if self.checking.is_some() {
                                (self.checker_type(&large)?, self.checker_type(&small)?)
                            } else {
                                (show::render(self, &large, false)?, show::render(self, &small, false)?)
                            };
                            e.message = incomparable(&x, &y).0.message;
                            return Err(e);
                        }
                        other => other?,
                    };
                    boolean(within && (!strict || !self.subset(&large, &small)?))
                }
            }
            "intrinsics.cons" => {
                // (A head written as code stays code: x + 1 :: [] is [x + 1].)
                if let Value::Thunk(_, Some(w)) = &*args[0] {
                    if !matches!(&*w.expr, Expr::Var(_)) {
                        w.item.set(true);
                    }
                }
                // (A tail that is no list is an error where it is read: head
                // (1 :: missing) is productive.)
                let tail = args[1].clone();
                let checked = if ready(&tail, 0) {
                    match self.tail_list(&tail)? {
                        // (A static run words it as the checker does: a list of the head's type.)
                        Err(_) if self.checking.is_some() => {
                            let (t, h) = (self.checker_type(&tail)?, self.checker_type(&args[0])?);
                            return Err(unfit(&t, &format!("List {h}")));
                        }
                        // (A tail written as a term stays it, for debug.)
                        Ok(_) if matches!(&*tail, Value::Thunk(_, Some(_))) => tail.clone(),
                        Ok(list) => list,
                        Err(v) => return Err(self.no_tail(&v)),
                    }
                } else {
                    Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Tail(tail)), None))
                };
                let made = cons(args[0].clone(), checked.clone());
                // (A Char onto text is text: 'x' :: "yz" is "xyz", and
                // (120 : Char) :: "yz", a Char as written.)
                let char_head = if ready(&args[0], 0) {
                    matches!(&*self.force(&args[0])?, Value::Char(_))
                } else {
                    matches!(&*args[0], Value::Thunk(_, Some(w)) if matches!(&*w.expr, Expr::App { f, ascribed: true, .. } if matches!(&**f, Expr::Var(n) if w.env().and_then(|env| env.get(n)).is_some_and(|t| matches!(&*t, Value::Type(u) if &*u.name == "Char" && u.family.is_none())))))
                };
                if char_head && ready(&checked, 0) && self.textual(&checked)? {
                    self.named_string(made)
                } else {
                    made
                }
            }
            "intrinsics.append" => {
                let x = self.force(&args[0])?;
                // (A static run joining what is no list: the checker's words.)
                // (Its right is read only if known already: joining stays
                // lazy, cycle xs = xs ++ cycle xs.)
                let scalar = |v: &Value| matches!(v, Value::Num(..) | Value::Bool(_) | Value::Char(_));
                if self.checking.is_some() && (scalar(&x) || known_now(&args[1]) && matches!(&*x, Value::Nil | Value::Cons(..) | Value::Str(..)) && scalar(&*self.force(&args[1])?)) {
                    let y = self.force(&args[1])?;
                    let (a, b) = (self.checker_type(&x)?, self.checker_type(&y)?);
                    return Err(mistyped(format!("cannot append {a} and {b}")));
                }
                // (A type is no list to join: String ++ "hi".)
                if let Value::Type(_) = &*x {
                    let y = self.force(&args[1])?;
                    return err(format!("cannot apply '++' to {} and {}", self.type_name(&x), self.type_name(&y)));
                }
                // (Text before what is still to come joins lazily, as text:
                // cycle "ab" is xs ++ cycle xs.)
                let written_list = matches!(&*args[1], Value::Thunk(_, Some(w)) if matches!(&*w.expr, Expr::List { .. } | Expr::Str(_)));
                // (Only a call may never end: what else follows is read now.)
                let call = matches!(&*args[1], Value::Thunk(c, _) if match &*c.borrow() {
                    Thunk::Pending(e, _) | Thunk::Read(_, e, _) => matches!(&**e, Expr::App { ascribed: false, .. } | Expr::Binop { .. }),
                    t => matches!(t, Thunk::Tree(..)),
                });
                if let Value::Str(..) = &*x {
                    if !ready(&args[1], 0) && call {
                        let text = self.text_of(&x)?;
                        let mut out = args[1].clone();
                        for c in text.chars().rev() {
                            out = cons(Rc::new(Value::Char(c)), out);
                        }
                        return Ok(Step::Val(self.named_string(out)));
                    }
                }
                // (Chars before text are text: ['a'] ++ "bc" is "abc".)
                if matches!(&*x, Value::Cons(..)) && ready(&args[1], 0) && self.textual(&args[1])? {
                    if let (Some(left), Some(right)) = (self.short_text(&x)?, self.short_text(&args[1])?) {
                        return Ok(Step::Val(string(&(left + &right))));
                    }
                }
                // (A named value joins as its base does, keeping its name with
                // its own or, for a named String, text: n ++ "c" is a Name.)
                let named = |v: &V| match &**v {
                    Value::Variant { family: Some(f), .. } if f.base.is_some() => Some(f.clone()),
                    _ => None,
                };
                // (Beside text or a named value, the right side is read for its name.)
                let right = if named(&x).is_some() || matches!(&*x, Value::Str(..)) { Some(self.force(&args[1])?) } else { None };
                if let Some(f) = named(&x).or_else(|| right.as_ref().and_then(named)) {
                    let y = right.unwrap();
                    if let (Some(a), Some(b)) = (named(&x), named(&y)) {
                        if !Rc::ptr_eq(&a, &b) {
                            return Err(mistyped(format!("cannot combine {} and {}", a.name, b.name)).hint(format!("convert one explicitly, as in `(x : {})`", b.name)));
                        }
                    }
                    let text_base = matches!(&*self.force(f.base.as_ref().unwrap())?, Value::Type(t) if &*t.name == "String" && t.family.is_none());
                    let plain = if named(&x).is_some() { &y } else { &x };
                    let keeps = named(plain).is_some() || text_base && matches!(&**plain, Value::Str(..));
                    let (bx, by) = (self.base_value(&x)?, self.base_value(&y)?);
                    let joined = match self.call_native("intrinsics.append", vec![bx, by])? {
                        Step::Val(v) => v,
                        Step::Tail(e, env) => self.eval(&e, &env)?,
                    };
                    return Ok(Step::Val(if keeps { Rc::new(Value::Variant { tag: f.name.clone(), fields: vec![joined], family: Some(f) }) } else { joined }));
                }
                // (A record ++ a record written there: its items see the
                // record's fields, as code joins code: r ++ [x = a + 1].)
                if let (Value::Record(fields), Some((e, env))) = (&*x, self.written_record(&args[1])) {
                    let here = scope(Some(&env), false);
                    for (k, v) in fields {
                        here.set(k, v.clone());
                    }
                    // (Names neither binds are the check's to report,
                    // whether or not the field is read.)
                    if let Some(error) = if self.checking.is_some() { unbound_expr(&e, &mut vec![], &here, self) } else { None } {
                        return Err(error);
                    }
                    let right = self.eval(&e, &here)?;
                    let right = self.force(&right)?;
                    return Ok(Step::Val(merge_records(&x, &right)));
                }
                // (The right side waits: xs ++ rest may be an endless list.)
                let y = if matches!(&*x, Value::Str(..) | Value::Record(_)) { self.force(&args[1])? } else { args[1].clone() };
                // (Text joins as text: "ab" ++ ['c'] is "abc", a list of Chars
                // read so far being text too.)
                if let Value::Str(..) = &*x {
                    if let Some(right) = self.short_text(&y)? {
                        let s = self.text_of(&x)? + &right;
                        return Ok(Step::Val(string(&s)));
                    }
                }
                if let (Value::Record(_), Value::Record(_)) = (&*x, &*y) {
                    return Ok(Step::Val(merge_records(&x, &y)));
                }
                // (A record is the code it keeps.)
                let x = match &*x {
                    Value::Record(_) => self.record_code_of(&x)?.unwrap_or(x),
                    _ => x,
                };
                if let Some(joined) = self.append_code(&x, &args[1])? {
                    return Ok(Step::Val(joined));
                }
                // (Text joined to more is text, as it is read.)
                let text = self.is_named_string(&x) && !written_list;
                let joined = append(self, x, y)?;
                if text { self.named_string(joined) } else { joined }
            }
            "intrinsics.apply" => return self.apply(&args[0], args[1].clone()),
            "intrinsics.compose" => {
                let (f, g) = (self.force(&args[0])?, self.force(&args[1])?);
                if !Engine::callable(&f) || !Engine::callable(&g) {
                    return err("composition expects functions on both sides of '\\'");
                }
                composed(f, g)
            }
            "intrinsics.and" => {
                boolean(self.truth(&args[0])? && self.truth(&args[1])?)
            }
            "intrinsics.or" => {
                boolean(self.truth(&args[0])? || self.truth(&args[1])?)
            }
            "intrinsics.truthy" => boolean(self.truthy(&a)?),
            "intrinsics.get" => {
                let v = self.force(&args[0])?;
                self.builtin_get(&v, args[1].clone())?
            }
            // while [condition] action: runs the code again before each pass,
            // its last item the condition (earlier ones may bind names), and
            // the action while that holds. for [start, condition, step]
            // action: start's bindings, then while the condition holds, the
            // action and the step, an action it runs or a binding the next
            // pass sees (i = i + 1). Each action reads the code's names.
            "while" | "for" => {
                let mut written = vec![];
                for x in self.elements(&args[0])? {
                    written.push(self.written(&x));
                }
                let shape = if name == "for" { "[start, condition, step]" } else { "[condition]" };
                if written.is_empty() || written.iter().any(|w| w.is_none()) || name == "for" && written.len() != 3 {
                    let hint = if name == "for" { "for [i = 0, i < 10, i = i + 1] { print i }" } else { "while [n < 10] { ... }" };
                    return Err(runtime(&format!("{name} takes code as written: {shape}")).hint(hint));
                }
                let written: Vec<(E, Env)> = written.into_iter().flatten().collect();
                let base = written[0].1.clone();
                let action = args[1].clone();
                let act = |e: &mut Engine, bound: &[(Rc<str>, V)]| -> Result<()> {
                    let run = match e.how_written(&action) {
                        Some((written, env)) => {
                            let sc = scope(Some(&env), false);
                            for (n, v) in bound {
                                sc.set(n, v.clone());
                            }
                            e.eval(&written, &sc)?
                        }
                        _ => action.clone(),
                    };
                    e.run_io(run)?;
                    Ok(())
                };
                if name == "while" {
                    loop {
                        let mut here = base.clone();
                        let mut last = nil();
                        for (x, _) in &written {
                            last = self.code_item(x, &mut here)?;
                        }
                        if !self.truthy(&last)? {
                            return Ok(Step::Val(nil()));
                        }
                        let bound = self.bound_since(&here, &base);
                        act(self, &bound)?;
                    }
                }
                let mut here = base.clone();
                self.code_item(&written[0].0, &mut here)?;
                let (condition, step) = (written[1].0.clone(), written[2].0.clone());
                loop {
                    let c = self.eval(&condition, &here)?;
                    if !self.truthy(&c)? {
                        return Ok(Step::Val(nil()));
                    }
                    let bound = self.bound_since(&here, &base);
                    act(self, &bound)?;
                    if !item_binds(&step) {
                        let v = self.eval(&step, &here)?;
                        self.run_io(v)?;
                        continue;
                    }
                    // (A step's new binding is computed now, and each pass
                    // reads it in a fresh scope, so a long loop builds no
                    // chain of versions.)
                    self.code_item(&step, &mut here)?;
                    let bound = self.bound_since(&here, &base);
                    here = scope(Some(&base), false);
                    for (n, v) in bound {
                        let v = self.force(&v)?;
                        here.set(&n, v);
                    }
                }
            }
            "set" => {
                let (target, value) = (args[0].clone(), args[1].clone());
                return Ok(self.action(move |e| {
                    let cell = e.reference(&target)?;
                    // (An allocation takes a value of the type it holds.)
                    if let Value::Pointer(p) = &*cell {
                        if e.checking.is_some() {
                            return Err(e.unknown());
                        }
                        let p = p.clone();
                        return Ok(IoStep::Done(crate::ffi::set(e, &p, &value)?));
                    }
                    let Value::Mutable(c) = &*cell else { return Err(runtime("set expects a Mutable target").hint("a value never changes: make a cell (`i = Mutable 0`), or bind a new version (`i = i + 1`)")) };
                    // (Read against the old contents before the cell changes,
                    // afresh at each run: set c (c + 1) run twice adds 2.)
                    // (A checked run keeps the payload's type, writes inside
                    // Dynamic too: set cell "bad" on an Int cell fails.)
                    let v = if e.checked {
                        let old = e.cell_value(c);
                        e.assign_slot(&old, fresh(&value))?
                    } else {
                        fresh(&value)
                    };
                    let v = e.force(&v)?;
                    // (A static run writes beside the cell, never in it.)
                    match &mut e.checking {
                        Some(c2) => {
                            c2.cells.insert(c as *const _ as usize, (cell.clone(), v));
                        }
                        None => *c.borrow_mut() = v,
                    }
                    Ok(IoStep::Done(nil()))
                }));
            }
            "to" => {
                let t = self.force(&args[0])?;
                let value = args[1].clone();
                if self.is_prelude_type(&t, "JSON")? {
                    return Ok(Step::Val(string(&self.to_json(&value, 0, "toJson")?)));
                }
                match &*t {
                    Value::Type(ty) if &*ty.name == "String" && ty.family.is_none() => string(&show::render(self, &value, false)?),
                    Value::Type(ty) if &*ty.name == "Record" && ty.family.is_none() => {
                        let mut fields: Vec<(Rc<str>, V)> = vec![];
                        for item in self.elements(&value)? {
                            let pair = self.elements(&item)?;
                            let key = pair.first().map(|k| self.text_of(k)).transpose().ok().flatten();
                            let (Some(key), 2) = (key, pair.len()) else {
                                return Err(runtime("to Record expects [String,value] pairs").hint("write each field as a pair: to Record [[\"x\", 1]]"));
                            };
                            match fields.iter_mut().find(|(k, _)| **k == *key) {
                                Some(f) => f.1 = pair[1].clone(),
                                None => fields.push((key.as_str().into(), pair[1].clone())),
                            }
                        }
                        Rc::new(Value::Record(fields))
                    }
                    _ if self.is_type_value(&t)? => self.ascribe(&t, value)?,
                    _ => {
                        let shown = show::render(self, &t, false)?;
                        return Err(runtime(format!("no to instance for {}", shown)).hint(format!("define one, such as `to {} x = ...`", shown)));
                    }
                }
            }
            "from" => {
                let t = self.force(&args[0])?;
                if self.is_prelude_type(&t, "JSON")? {
                    let text = self.text_of(&args[1])?;
                    return Ok(Step::Val(from_json(&text, "fromJson")?));
                }
                match &*t {
                    Value::Type(ty) if &*ty.name == "String" && ty.family.is_none() => return self.call_native("parse", vec![args[1].clone()]),
                    _ => {
                        // (A static run names a type as the checker does, a
                        // record type by its fields.)
                        let made = match self.written_type(&t) {
                            Some((_, _, made)) if self.checking.is_some() => made,
                            _ => t.clone(),
                        };
                        let shown = show::render(self, &made, false)?;
                        return Err(mistyped(format!("no from instance for {}", shown)).hint(format!("define one, such as `from {} x = ...`", shown)));
                    }
                }
            }
            "parse" => {
                let text = self.text_of(&a).map_err(|_| runtime("parse expects a string"))?;
                match text.trim() {
                    "True" => boolean(true),
                    "False" => boolean(false),
                    t => match numbers::parse_number_text(t) {
                        Some(n) => num(n),
                        None => return err(format!("from String: '{}' is not a Bool or number literal", t)),
                    },
                }
            }
            "pairs" => {
                let x = self.force(&a)?;
                match &*x {
                    Value::Record(fields) => list_of(fields.iter().map(|(k, v)| list_of(vec![string(k), v.clone()])).collect()),
                    Value::Map(pairs) => list_of(pairs.iter().map(|(k, v)| list_of(vec![k.clone(), v.clone()])).collect()),
                    Value::Nil => nil(),
                    _ => return err("pairs expects a record"),
                }
            }
            "format" => {
                let fmt = self.text_of(&args[0]).map_err(|_| runtime("format expects a string"))?;
                if !self.is_list(&args[1])? {
                    return err("format expects a list of arguments");
                }
                let chars: Vec<char> = fmt.chars().collect();
                let mut expected = 0;
                let mut i = 0;
                while i < chars.len() {
                    if chars[i] == '%' {
                        if chars.get(i + 1) == Some(&'%') { i += 1; } else { expected += 1; }
                    }
                    i += 1;
                }
                // (Only as many items are read as could fit, and one more.)
                let mut vals = vec![];
                let mut cur = args[1].clone();
                while let Some((h, t)) = self.cell(&cur)? {
                    vals.push(h);
                    if vals.len() > expected {
                        break;
                    }
                    cur = t;
                }
                if vals.len() != expected {
                    return err(format!("format expected {} arguments, got {}{}", expected, if vals.len() > expected { "at least " } else { "" }, if vals.len() > expected { expected + 1 } else { vals.len() }));
                }
                let mut out = String::new();
                let (mut i, mut vi) = (0, 0);
                while i < chars.len() {
                    if chars[i] == '%' {
                        if chars.get(i + 1) == Some(&'%') {
                            out.push('%');
                            i += 2;
                            continue;
                        }
                        out.push_str(&show::render(self, &vals[vi], true)?);
                        vi += 1;
                    } else {
                        out.push(chars[i]);
                    }
                    i += 1;
                }
                string(&out)
            }
            "intrinsics.with" => self.with(&args[0], &args[1], args[2].clone())?,
            // Source text as code: its statements as items, in the scope parse runs in.
            "intrinsics.parse" => {
                let text = self.text_of(&a).map_err(|_| runtime("parse expects a string"))?;
                let program = parser::parse(&text)?;
                let items: Vec<E> = program.statements.into_iter().map(stmt_expr).collect();
                let env = scope(Some(&self.program), false);
                self.code_list(&items, &env)?
            }
            "intrinsics.fixity" => {
                let op = self.text_of(&a).map_err(|_| runtime("fixity needs an operator name"))?;
                let f = self.fixities.get(&op).or_else(|| parser::prelude_fixities().get(&op)).copied().unwrap_or(parser::DEFAULT_FIXITY);
                list_of(vec![int(f.prec as i64), string(match f.assoc { parser::Assoc::Left => "left", parser::Assoc::Right => "right", parser::Assoc::None => "none" })])
            }
            "intrinsics.seq" => {
                self.force(&args[0])?;
                args[1].clone()
            }
            "intrinsics.range" => {
                let lo = self.force(&args[0])?;
                if matches!(&*lo, Value::Type(_)) {
                    return err("a range of a type repeats it, without a step or bound: [Int..]");
                }
                let lo = self.number(&lo)?;
                let second = self.force(&args[1])?;
                let step = match &*second {
                    Value::Nil => None,
                    _ => Some(numbers::arithmetic("-", &self.number(&second)?, &lo)?),
                };
                let hi = self.force(&args[2])?;
                let hi = match &*hi {
                    Value::Nil => None,
                    _ => Some(self.number(&hi)?),
                };
                let step = match (step, &hi) {
                    (Some(s), _) => s,
                    (None, Some(h)) if numbers::compare(h, &lo)? == Some(std::cmp::Ordering::Less) => Numeric::Int(BigInt::from_i64(-1)),
                    _ => Numeric::Int(BigInt::from_i64(1)),
                };
                range(lo, step, hi)
            }
            "intrinsics.record" => {
                let mut fields = vec![];
                for pair in self.elements(&a)? {
                    let items = self.elements(&pair)?;
                    let key = self.text_of(&items[0])?;
                    match fields.iter_mut().find(|(k, _): &&mut (Rc<str>, V)| **k == *key) {
                        Some(f) => f.1 = items[1].clone(),
                        None => fields.push((Rc::<str>::from(key.as_str()), items[1].clone())),
                    }
                }
                let keys = fields.iter().map(|(k, _)| k.clone()).collect();
                let made = Rc::new(Value::Record(fields));
                self.mark_bound(&made, keys);
                made
            }
            "intrinsics.import" => {
                let given = self.force(&a)?;
                let spec = match &*given {
                    Value::Str(..) => self.text_of(&given)?,
                    _ => return err("import reads one module, named by a path string"),
                };
                return Ok(self.action(move |e| Ok(IoStep::Done(e.import_module(&spec)?))));
            }
            // readFileFrom path: an action reading a file beside the running
            // one (found from where it is written, wherever it runs).
            "intrinsics.readFileFrom" => {
                let name = self.text_of(&a).map_err(|_| runtime("readFileFrom expects a file path string"))?;
                let dir = self.source_dir.clone();
                return Ok(self.action(move |e| {
                    let path = if name.starts_with('/') { std::path::PathBuf::from(&name) } else { dir.join(&name) };
                    match e.files.read(&path) {
                        Ok(text) => Ok(IoStep::Done(string(&text))),
                        Err(_) => err(format!("readFileFrom: cannot read '{}' (looked in '{}')", name, absolute_path(&path).display())),
                    }
                }));
            }
            "intrinsics.runFile" => {
                let name = self.text_of(&a)?;
                return Ok(self.action(move |e| {
                    let path = if name.starts_with('/') { std::path::PathBuf::from(&name) } else { e.source_dir.join(&name) };
                    if !e.files.is_file(&path) {
                        return err(format!("load: cannot read '{}' (looked in '{}')", name, absolute_path(&path).display()));
                    }
                    Ok(IoStep::Done(e.run_module_file(&path)?))
                }));
            }
            "intrinsics.syntax" => {
                // (A record written as items is the code it was written as:
                // toAST [f n = n * 2].)
                let given = self.force(&a)?;
                let a = match self.record_code_of(&given)? {
                    Some(code) => code,
                    None => a.clone(),
                };
                if !self.is_list(&a)? {
                    return Err(runtime("toAST reads code, a list").hint("write toAST [x + 1]"));
                }
                let mut terms = vec![];
                for x in self.elements(&a)? {
                    let t = match self.written(&x) {
                        Some((e, _)) => self.term_of(&e)?,
                        None => {
                            let text = self.written_text(&x)?;
                            let program = parser::parse(&text)?;
                            match program.statements.first() {
                                Some(TopLevel::Expr(e)) => self.term_of(e)?,
                                _ => return err("toAST reads code"),
                            }
                        }
                    };
                    terms.push(t);
                }
                list_of(terms)
            }
            "intrinsics.written" => string(&self.written_text(&a)?),
            "step" => return Ok(Step::Val(self.step_into(&args[0], &args[1])?)),
            "intrinsics.yields" => self.code_yields(a.clone(), vec![]),
            "intrinsics.runs" => boolean(matches!(self.written(&a).as_ref().map(|(e, _)| &**e), Some(Expr::PatDef { eager: true, .. }))),
            "intrinsics.binding" => boolean(self.written(&a).is_some_and(|(e, _)| item_binds(&e))),
            "intrinsics.bound" => {
                let Some((e, env)) = self.written(&a) else { return err("bound needs an x <- m item") };
                let Expr::PatDef { pattern, eager: true, .. } = &*e else { return err("bound needs an x <- m item") };
                let here = scope(Some(&env), false);
                here.set(" result", args[1].clone());
                let binding = rc(Expr::PatDef { pattern: pattern.clone(), value: var(" result"), eager: false, update: None });
                self.code_list(&[binding], &here)?
            }
            "intrinsics.eval" => {
                let x = self.force(&a)?;
                if !matches!(&*x, Value::Str(..)) {
                    return err("eval needs syntax data, as toAST gives");
                }
                let text = self.text_of(&x)?;
                let program = parser::parse(&text)?;
                let stmts: Vec<E> = program.statements.into_iter().map(stmt_expr).collect();
                let block = rc(Expr::Block { stmts, style: '{' });
                let env = self.program.clone();
                let v = self.eval(&block, &env)?;
                self.force(&v)?
            }
            "intrinsics.lambda" => {
                let patterns = self.written_list(&args[0])?;
                let body = self.written_list(&args[1])?;
                let (Some(patterns), Some(body)) = (patterns, body) else {
                    return Err(runtime("Lambda takes its patterns and one body, each written as code").hint("Lambda [x] [x + 1] is x -> x + 1, and Lambda [x,y] [x] is x, y -> x"));
                };
                if patterns.is_empty() || body.len() != 1 {
                    return Err(runtime("Lambda takes its patterns and one body, each written as code").hint("Lambda [x] [x + 1] is x -> x + 1, and Lambda [x,y] [x] is x, y -> x"));
                }
                let written: Vec<E> = patterns.iter().map(|(e, _)| e.clone()).collect();
                let lambda = lambda_code(&written, body[0].0.clone())?;
                let env = body[0].1.clone();
                let v = self.eval(&lambda, &env)?;
                self.force(&v)?
            }
            // (compile entry opts: an action writing an executable that runs
            // entry; a static run builds nothing.)
            "compile" => {
                let (entry, options) = (args[0].clone(), args[1].clone());
                return Ok(self.action(move |e| {
                    if e.checking.is_some() {
                        return Err(e.unknown());
                    }
                    // (A browser builds no executable.)
                    #[cfg(target_arch = "wasm32")]
                    {
                        let _ = (&entry, &options);
                        return err("compile runs in the command-line interpreter, not in a browser");
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        crate::compile::compile(e, &entry, &options)?;
                        Ok(IoStep::Done(nil()))
                    }
                }));
            }
            "debug" => {
                let x = a.clone();
                return Ok(self.typed_action(nil(), move |e| {
                    let mut text = e.layer_text(&x)?;
                    // (Code, highlighted on a terminal.)
                    if e.echo && crate::host::colors() {
                        let mut ternaries = vec![0];
                        text = text.split('\n').map(|l| crate::highlight::line(l, &mut ternaries)).collect::<Vec<_>>().join("\n");
                    }
                    if e.checking.is_none() {
                        e.write(&text, true);
                    }
                    Ok(IoStep::Done(nil()))
                }));
            }
            "currentTime" | "zoneOffset" | "entropy" | "getArgs" | "readStdin" | "readLine" => {
                let which = name.to_string();
                return Ok(self.action(move |e| {
                    // (A static run knows no clock, no chance, no terminal.)
                    if e.checking.is_some() && (matches!(which.as_str(), "currentTime" | "zoneOffset" | "entropy") || !e.run_follows) {
                        return e.typed_effect(&which);
                    }
                    Ok(IoStep::Done(match which.as_str() {
                        "currentTime" => int(crate::host::now_ms()),
                        "zoneOffset" => int(0),
                        "entropy" => int(crate::host::entropy()),
                        "getArgs" => list_of(e.args.iter().map(|a| string(a)).collect()),
                        _ => match e.input(which == "readLine") {
                            Some(text) => string(&text),
                            None => return e.typed_effect(&which),
                        },
                    }))
                }));
            }
            // bracket acquire release use: each may be an action, run in
            // turn; release runs however use ends, and use's result is
            // finished while the resource lives.
            "bracket" => {
                let (acquire, release, using) = (args[0].clone(), args[1].clone(), args[2].clone());
                return Ok(self.action(move |e| {
                    let release = e.unary(&release, "bracket release")?;
                    let using = e.unary(&using, "bracket callback")?;
                    let resource = e.run_io(acquire.clone())?;
                    let result = e.apply_value(&using, resource.clone()).and_then(|x| e.run_io(x)).and_then(|x| e.scoped_data(&x, &mut vec![]));
                    let released = e.apply_value(&release, resource).and_then(|x| e.run_io(x));
                    let r = result?;
                    released?;
                    Ok(IoStep::Done(r))
                }));
            }
            // withFile path use: use given [read = the file's text, an
            // action], the file closed however use ends.
            "withFile" => {
                let (path, using) = (args[0].clone(), args[1].clone());
                return Ok(self.action(move |e| {
                    let using = e.unary(&using, "withFile callback")?;
                    let path = e.text_of(&path).map_err(|_| runtime("withFile expects a path string"))?;
                    let file = std::fs::File::open(&path).map_err(|x| runtime(format!("withFile: {}", x)))?;
                    let open = Rc::new(std::cell::RefCell::new(Some(file)));
                    let held = open.clone();
                    let read = Rc::new(Value::Io(Rc::new(move |_e: &mut Engine| {
                        use std::io::Read;
                        let mut slot = held.borrow_mut();
                        let Some(f) = slot.as_mut() else { return err("file resource is closed") };
                        let mut text = String::new();
                        f.read_to_string(&mut text).map_err(|x| runtime(format!("withFile: {}", x)))?;
                        Ok(IoStep::Done(string(&text)))
                    })));
                    let resource = Rc::new(Value::Record(vec![("read".into(), read)]));
                    let result = e.apply_value(&using, resource).and_then(|x| e.run_io(x)).and_then(|x| e.scoped_data(&x, &mut vec![]));
                    *open.borrow_mut() = None;
                    Ok(IoStep::Done(result?))
                }));
            }
            // exit n: the program ends with status n, which a host takes as
            // a signed 32-bit integer.
            "exit" => {
                let n = self.number(&a)?;
                let Some(code) = (match &n {
                    Numeric::Int(i) => i.to_i64().and_then(|i| i32::try_from(i).ok()),
                    _ => None,
                }) else {
                    return err("exit status must fit a signed 32-bit integer");
                };
                return Ok(self.action(move |e| {
                    if e.checking.is_some() {
                        return Err(e.unknown());
                    }
                    use std::io::Write;
                    print!("{}", e.stdout);
                    let _ = std::io::stdout().flush();
                    std::process::exit(code)
                }));
            }
            // sendRequest url method headers body timeout: the request
            // lib/std/http.apn's fetch makes; its response a record of
            // status, ok, statusText, url, headers (by lowercase name) and body.
            "sendRequest" => {
                let url = self.text_of(&args[0])?;
                let method = self.text_of(&args[1])?;
                let mut headers = vec![];
                for pair in self.elements(&args[2])? {
                    let kv = self.elements(&pair)?;
                    if kv.len() != 2 {
                        return err("fetch: a header is a [name,value] pair");
                    }
                    headers.push((self.text_of(&kv[0])?, self.text_of(&kv[1])?));
                }
                let body = self.text_of(&args[3])?;
                let timeout = match &*self.force(&args[4])? {
                    Value::Num(Numeric::Int(k), _) => k.to_i64().unwrap_or(0).max(0) as u64,
                    _ => 0,
                };
                let request = crate::http::Request { url, method, headers, body: (!body.is_empty()).then_some(body), timeout };
                return Ok(self.action(move |e| {
                    // (A static run sends nothing.)
                    if e.checking.is_some() {
                        return Err(e.unknown());
                    }
                    let r = crate::http::send(&request).map_err(|m| if INTERRUPTED.load(std::sync::atomic::Ordering::Relaxed) { interrupted() } else { runtime(format!("fetch: {}: {}", request.url, m)) })?;
                    let headers = list_of(r.headers.iter().map(|(k, v)| list_of(vec![string(k), string(v)])).collect());
                    Ok(IoStep::Done(Rc::new(Value::Record(vec![
                        ("status".into(), int(r.status as i64)),
                        ("ok".into(), boolean((200..300).contains(&r.status))),
                        ("statusText".into(), string(&r.status_text)),
                        ("url".into(), string(&r.url)),
                        ("headers".into(), headers),
                        ("body".into(), string(&r.body)),
                    ]))))
                }));
            }
            // (C interop's natives; a static run touches no memory and
            // opens no library.)
            "withLibrary" | "allocate" | "peek" | "poke" | "offset" | "nullPointer" => {
                // (withLibrary and poke are actions, as set is: running one
                // opens the library or writes memory.)
                if matches!(name, "withLibrary" | "poke") {
                    let name = name.to_string();
                    return Ok(self.action(move |e| {
                        if e.checking.is_some() {
                            return Err(e.unknown());
                        }
                        let given: Vec<V> = args.iter().map(fresh).collect();
                        Ok(IoStep::Done(crate::ffi::native(e, &name, &given)?))
                    }));
                }
                if self.checking.is_some() && !matches!(name, "nullPointer" | "offset") {
                    return Err(self.unknown());
                }
                return Ok(Step::Val(crate::ffi::native(self, name, &args)?));
            }
            "p5Object" => {
                let make = self.text_of(&args[0])?;
                let given = self.elements(&args[1])?;
                return Ok(Step::Val(crate::p5::object(&make, given)?));
            }
            "p5SketchType" => return Ok(Step::Val(crate::p5::sketch_type())),
            "readFile" => {
                let path = self.text_of(&a).map_err(|_| runtime("readFile expects strings"))?;
                return Ok(self.action(move |e| match e.files.read(std::path::Path::new(&path)) {
                    Ok(t) => Ok(IoStep::Done(string(&t))),
                    Err(e) => Err(runtime(format!("readFile: {}: readfile '{}'", e, path)).of_run()),
                }));
            }
            "chars" => {
                let t = self.text_of(&a).map_err(|_| runtime("chars expects strings"))?;
                list_of(t.chars().map(|c| Rc::new(Value::Char(c))).collect())
            }
            "fromChars" => {
                let mut out = String::new();
                for x in self.elements(&a)? {
                    match &*self.force(&x)? {
                        Value::Char(c) => out.push(*c),
                        _ => return err("a String is a list of Char values"),
                    }
                }
                string(&out)
            }
            "upper" | "lower" => {
                let t = self.text_of(&a).map_err(|_| runtime(format!("{} expects strings", name)))?;
                string(&if name == "upper" { t.to_uppercase() } else { t.to_lowercase() })
            }
            "intrinsics.successor" => {
                let n = numbers::cast_numeric("UInt", &self.number(&a)?, false)?;
                num(numbers::arithmetic("+", &n, &Numeric::Int(BigInt::from_i64(1)))?)
            }
            "intrinsics.union" => {
                let types = std::mem::replace(&mut self.type_operands, false);
                let members = self.elements(&a)?;
                let mut forced = vec![];
                for m in &members {
                    forced.push(self.force(m)?);
                }
                if !types && self.of_values(&forced)? {
                    let mut acc = forced[0].clone();
                    for b in &forced[1..] {
                        acc = self.joined(&acc, b)?;
                    }
                    acc
                } else {
                    let mut choices: Vec<V> = vec![];
                    for t in forced {
                        if let Value::Type(u) = &*t {
                            if !u.choices.is_empty() && u.refine.is_none() {
                                choices.extend(u.choices.iter().cloned());
                                continue;
                            }
                        }
                        choices.push(t);
                    }
                    if choices.len() == 1 {
                        choices.pop().unwrap()
                    } else {
                        let mut names = vec![];
                        for c in &choices {
                            names.push(show::render(self, c, false)?);
                        }
                        Rc::new(Value::Type(Rc::new(TypeV { name: names.join(" | ").into(), arguments: vec![], family: None, choices, refine: None, counts: None, description: None, read: false })))
                    }
                }
            }
            "intrinsics.intersection" => {
                let types = std::mem::replace(&mut self.type_operands, false);
                let members = self.elements(&a)?;
                let mut forced = vec![];
                for m in &members {
                    forced.push(self.force(m)?);
                }
                if !types && self.of_values(&forced)? {
                    let mut acc = forced[0].clone();
                    for b in &forced[1..] {
                        acc = self.common(&acc, b)?;
                    }
                    acc
                } else {
                    // (Of types: the first's values that are in each other.)
                    for t in &forced {
                        if !self.is_type_value(t)? {
                            let shown = show::render(self, t, false)?;
                            return err(format!("an intersection is of types or of values, and {shown} is not a type"));
                        }
                    }
                    if forced.len() == 1 {
                        return Ok(Step::Val(forced[0].clone()));
                    }
                    let mut names = vec![];
                    for t in &forced {
                        names.push(show::render(self, t, false)?);
                    }
                    let test = Rc::new(Value::Native(Native { kind: NativeKind::Named("$intersection".into()), arity: 2 }, vec![list_of(forced[1..].to_vec())]));
                    Rc::new(Value::Type(Rc::new(TypeV { name: names.join(" & ").into(), arguments: vec![], family: None, choices: vec![forced[0].clone()], refine: Some(test), counts: None, description: None, read: false })))
                }
            }
            // A union of list types given its arguments: one type for each,
            // its alternatives read when they are unfolded.
            "$listShape" => {
                let name = self.text_of(&args[0])?;
                let arguments = self.elements(&args[1])?;
                let mut key = name.clone();
                for a in &arguments {
                    key.push(' ');
                    key.push_str(&show::render(self, a, false)?);
                }
                if let Some(t) = self.shape_cache.get(&key) {
                    return Ok(Step::Val(t.clone()));
                }
                let choices = self.elements(&args[2])?;
                let t = Rc::new(Value::Type(Rc::new(TypeV { name: name.as_str().into(), arguments, family: None, choices, refine: None, counts: None, description: None, read: false })));
                self.shape_cache.insert(key, t.clone());
                t
            }
            "$intersection" => {
                let mut all = true;
                for t in self.elements(&args[0])? {
                    if self.member(&t, &args[1])?.is_none() {
                        all = false;
                        break;
                    }
                }
                boolean(all)
            }
            "intrinsics.refine" => {
                let base = self.force(&args[0])?;
                Rc::new(Value::Type(Rc::new(TypeV { name: "".into(), arguments: vec![], family: None, choices: vec![base], refine: Some(args[1].clone()), counts: None, description: None, read: false })))
            }
            // x ~ alternatives: the clauses of every alternative, ranked as a
            // function's are (0 ~ [n -> "any", 0 -> "zero"] is "zero"), the
            // first that takes x run.
            "intrinsics.match" => {
                let value = args[0].clone();
                let mut ranked: Vec<(i32, usize, Option<(Clause, Env)>, V)> = vec![];
                for alt in self.elements(&args[1])? {
                    let f = self.force(&alt)?;
                    let clauses: Option<Vec<(Clause, Env)>> = match &*f {
                        Value::Clauses(cf, applied) if applied.is_empty() && cf.arity == 1 => Some(cf.clauses.iter().map(|c| (c.clone(), cf.env.clone())).collect()),
                        Value::Closure { params, at, body, env, .. } if params.len() - at == 1 => Some(vec![(Clause { params: vec![Pattern::Var(params[*at].clone())], body: body.clone(), guard: None }, env.clone())]),
                        Value::Native(n, applied) if n.arity == applied.len() + 1 => None,
                        _ => return err("match expects alternatives with one remaining argument"),
                    };
                    match clauses {
                        Some(cs) => {
                            for (c, env) in cs {
                                // (A value only the run knows ranks no clause
                                // above another: they are tried as written.)
                                let score = match self.pattern_score(&c.params[0], &value, &env) {
                                    Err(e) if e.kind == Kind::Unknown && self.checking.is_some() => 0,
                                    r => r?,
                                };
                                let n = ranked.len();
                                ranked.push((score, n, Some((c, env)), f.clone()));
                            }
                        }
                        None => {
                            let n = ranked.len();
                            ranked.push((0, n, None, f.clone()));
                        }
                    }
                }
                // (Ties go most specific first, as a function's clauses do; an
                // alternative that is no clause takes anything.)
                if ranked.len() > 1 {
                    let key: Vec<usize> = ranked.iter().map(|(_, _, c, f)| match c {
                        Some((c, _)) => Rc::as_ptr(&c.body) as *const u8 as usize,
                        None => Rc::as_ptr(f) as *const u8 as usize,
                    }).collect();
                    let places = match self.match_places.get(&key) {
                        Some((_, _, p)) => p.clone(),
                        None => {
                            let clauses: Vec<Clause> = ranked.iter().map(|(_, _, c, _)| match c {
                                Some((c, _)) => c.clone(),
                                None => Clause { params: vec![Pattern::Wildcard], body: rc(Expr::Placeholder), guard: None },
                            }).collect();
                            let env = ranked.iter().find_map(|(_, _, c, _)| c.as_ref().map(|(_, e)| e.clone())).unwrap_or_else(|| self.program.clone());
                            let p = self.clause_places(&clauses, &env)?;
                            if self.match_places.len() > 4096 {
                                self.match_places.clear();
                            }
                            let bodies = ranked.iter().filter_map(|(_, _, c, _)| c.as_ref().map(|(c, _)| c.body.clone())).collect();
                            let fs = ranked.iter().filter(|(_, _, c, _)| c.is_none()).map(|(_, _, _, f)| f.clone()).collect();
                            self.match_places.insert(key, (bodies, fs, p.clone()));
                            p
                        }
                    };
                    for (n, r) in ranked.iter_mut().enumerate() {
                        r.1 = places[n];
                    }
                }
                ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
                for (_, _, clause, f) in ranked {
                    let Some((c, env)) = clause else { return self.apply(&f, value) };
                    let mut binds = vec![];
                    if !self.matches_or_choose(Rc::as_ptr(&c.body) as usize, &c.params[0], &value, &env, &mut binds)? || !self.consistent(&binds)? {
                        continue;
                    }
                    let child = parameters(&env, vec![]);
                    for (n, v) in binds {
                        child.set(&n, v);
                    }
                    if let Some(g) = &c.guard {
                        let t = self.eval(g, &child)?;
                        if !self.truthy(&t)? {
                            continue;
                        }
                    }
                    return Ok(Step::Tail(c.body.clone(), child));
                }
                return Err(misvalued("non-exhaustive match: no alternative fits this value"));
            }
            "intrinsics.return" => Rc::new(Value::Pending(Rc::new(Pending::Return(a.clone())))),
            "intrinsics.throw" => Rc::new(Value::Pending(Rc::new(Pending::Throw(a.clone())))),
            "intrinsics.bind" => self.bind(&args[0], args[1].clone())?,
            // map f m: lazily over a list, an instance, or derived from m's
            // monad (m >>= x -> return (f x)).
            "map" => {
                let (f, m) = (args[0].clone(), self.force(&args[1])?);
                match &*m {
                    Value::Io(_) => {
                        return Ok(self.action(move |e| {
                            let r = e.run_io(m.clone())?;
                            Ok(IoStep::Done(e.apply_value(&f, r)?))
                        }))
                    }
                    // (A record is its pairs, as a HashMap is.)
                    Value::Nil | Value::Cons(..) | Value::Str(..) | Value::Range(..) | Value::Record(_) | Value::Map(_) => map_list(f, m),
                    Value::Pending(_) => {
                        let k = Rc::new(Value::Native(Native { kind: NativeKind::Named("$returned".into()), arity: 2 }, vec![f]));
                        self.bind(&m, k)?
                    }
                    // (A function holds its results.)
                    Value::Closure { .. } | Value::Clauses(..) | Value::Native(..) => composed(f, m),
                    _ => {
                        if self.monad_head(&m).is_none() {
                            return err(format!("map needs an action, a list or a functor, not {}", self.type_name(&m)));
                        }
                        match self.instance("map", &[f.clone(), m.clone()])? {
                            Some(v) => v,
                            None => {
                                let k = Rc::new(Value::Native(Native { kind: NativeKind::Named("$returned".into()), arity: 2 }, vec![f]));
                                self.bind(&m, k)?
                            }
                        }
                    }
                }
            }
            // x -> return (f x): what map makes of a monad without an instance.
            "$returned" => {
                let (f, x) = (args[0].clone(), args[1].clone());
                Rc::new(Value::Pending(Rc::new(Pending::Return(deferred(move |e| e.apply_value(&f, x.clone()))))))
            }
            // mf <*> mx: an instance, or derived from the monad.
            "intrinsics.ap" => {
                let (mf, mx) = (self.force(&args[0])?, args[1].clone());
                if let Value::Io(_) = &*mf {
                    return Ok(self.action(move |e| {
                        let f = e.run_io(mf.clone())?;
                        let x = e.run_io(mx.clone())?;
                        Ok(IoStep::Done(e.apply_value(&f, x)?))
                    }));
                }
                // (Two functions are given one argument: a function is no monad,
                // so one in a do-block is one missing an argument.)
                if matches!(&*mf, Value::Closure { .. } | Value::Clauses(..) | Value::Native(..)) {
                    let g = deferred(move |e| {
                        let g = e.force(&mx)?;
                        if !Engine::callable(&g) {
                            let t = e.type_of(&g)?;
                            return Err(unfit(&show::render(e, &t, false)?, "a -> b"));
                        }
                        Ok(g)
                    });
                    return Ok(Step::Val(shared(mf, g)));
                }
                let own = if matches!(&*mf, Value::Pending(_)) { None } else { self.instance("<*>", &[mf.clone(), mx.clone()])? };
                match own {
                    Some(v) => v,
                    None => {
                        let k = Rc::new(Value::Native(Native { kind: NativeKind::Named("$mapped".into()), arity: 2 }, vec![mx]));
                        self.bind(&mf, k)?
                    }
                }
            }
            "$mapped" => {
                let map = self.lookup("map", &self.prelude.clone())?;
                let g = self.apply_value(&map, args[1].clone())?;
                return self.apply(&g, args[0].clone());
            }
            // f given what a bind passes it, its result made in the monad.
            "$in_monad" => {
                let target = self.text_of(&args[1])?;
                let f = self.force(&args[0])?;
                if !Engine::callable(&f) {
                    let t = self.type_of(&f)?;
                    return Err(mistyped(format!("'>>=' needs a function on its right, not {}", show::render(self, &t, false)?)).hint("to run it after the left side, discarding that value, use `>>`"));
                }
                let r = self.apply_value(&args[0], args[2].clone())?;
                self.in_monad(&r, &target)?
            }
            // (A session on the running program, where the command line
            // gives one.)
            "repl" => {
                return Ok(self.typed_action(nil(), |e| match e.interactive {
                    // (A static run opens none: what is typed there is the run's.)
                    _ if e.checking.is_some() => Err(e.unknown()),
                    Some(session) => {
                        session(e);
                        Ok(IoStep::Done(nil()))
                    }
                    None => err("repl needs a terminal: run the program with apn"),
                }));
            }
            "print" | "emit" => {
                let x = a.clone();
                let newline = name == "print";
                return Ok(self.typed_action(nil(), move |e| {
                    // (What only the run knows is shown by the run: what
                    // follows is checked all the same.)
                    let text = match show::render(e, &fresh(&x), true) {
                        Err(met) if e.checking.is_some() && met.kind == Kind::Unknown && !spent(&met) => return Ok(IoStep::Done(nil())),
                        text => text?,
                    };
                    if e.checking.is_none() {
                        e.write(&text, newline);
                    }
                    Ok(IoStep::Done(nil()))
                }));
            }
            "fail" => {
                let text = show::render(self, &a, true)?;
                // (A static run reaching it: the call fails whenever it runs.)
                if self.checking.is_some() {
                    return Err(self.unknown());
                }
                return err(text);
            }
            "typeOf" => self.type_of(&a)?,
            "isType" => boolean(self.is_type(&args[0], &args[1])?),
            "head" => match self.cell(&a)? {
                Some((h, _)) => return Ok(Step::Val(self.force(&h)?)),
                None => return Err(self.failing("head of empty list")),
            },
            // (Text's tail is text.)
            "tail" => match self.cell(&a)? {
                Some((h, t)) => {
                    // (The rest of a one-item list holds its item's type.)
                    let rest = if ready(&t, 0) && matches!(&*self.force(&t)?, Value::Nil) {
                        let ty = self.type_of(&h)?;
                        self.empty_of(ty)
                    } else {
                        t
                    };
                    return Ok(Step::Val(self.text_like(a.clone(), rest)));
                }
                None => return Err(self.failing("tail of empty list")),
            },
            "null" if matches!(&*self.force(&a)?, Value::Map(_)) => boolean(matches!(&*self.force(&a)?, Value::Map(p) if p.is_empty())),
            "length" if matches!(&*self.force(&a)?, Value::Map(_)) => match &*self.force(&a)? {
                Value::Map(p) => int(p.len() as i64),
                _ => unreachable!(),
            },
            "null" => boolean(self.is_list(&a)? && self.cell(&a)?.is_none()),
            "length" => {
                let mut n = 0i64;
                let mut cur = a.clone();
                while let Some((_, t)) = self.cell(&cur)? {
                    n += 1;
                    cur = t;
                }
                int(n)
            }
            "take" => {
                let n = self.number(&args[0])?;
                let Numeric::Int(n) = n.clone() else { return err("take expects a non-negative int count") };
                if n.is_negative() {
                    return err("take expects a non-negative int count");
                }
                // (Taken from text, it is text: take 2 "abc" is "ab".)
                let made = take(n.to_i64().unwrap_or(i64::MAX), args[1].clone());
                let made = self.keep_item_type(args[1].clone(), made);
                self.text_like(args[1].clone(), made)
            }
            "drop" => {
                let n = self.number(&args[0])?;
                let Numeric::Int(n) = n.clone() else { return err("drop expects a non-negative int count") };
                if n.is_negative() {
                    return err("drop expects a non-negative int count");
                }
                let mut cur = args[1].clone();
                for _ in 0..n.to_i64().unwrap_or(0) {
                    match self.cell(&cur)? {
                        Some((_, t)) => cur = t,
                        None => break,
                    }
                }
                return Ok(Step::Val(self.text_like(args[1].clone(), cur)));
            }
            "filter" => {
                let (f, xs) = (args[0].clone(), args[1].clone());
                let made = filter_list(self, f, xs.clone())?;
                let made = self.keep_item_type(xs.clone(), made);
                return Ok(Step::Val(self.text_like(xs, made)));
            }
            "foldl" => {
                let (f, mut acc) = (args[0].clone(), args[1].clone());
                // (Read cell by cell, none kept.)
                let mut cur = std::mem::replace(&mut args[2], nil());
                while let Some((h, t)) = self.cell(&cur)? {
                    acc = match self.apply2(&f, acc, h)? {
                        Step::Val(v) => v,
                        Step::Tail(e, env) => self.eval(&e, &env)?,
                    };
                    acc = self.force(&acc)?;
                    cur = t;
                }
                acc
            }
            "foldr" => {
                let (f, z, xs) = (args[0].clone(), args[1].clone(), args[2].clone());
                return Ok(Step::Val(foldr(self, f, z, xs)?));
            }
            "iterate" => {
                let (f, x) = (args[0].clone(), args[1].clone());
                iterate(f, x)
            }
            "zipWith" => {
                let (f, xs, ys) = (args[0].clone(), args[1].clone(), args[2].clone());
                zip_with(f, xs, ys)
            }
            "enumerate" => {
                let xs = args[0].clone();
                zip_with(Rc::new(Value::Native(Native { kind: NativeKind::Named("$pair".into()), arity: 2 }, vec![])), range(Numeric::Int(BigInt::zero()), Numeric::Int(BigInt::from_i64(1)), None), xs)
            }
            "$pair" => list_of(vec![args[0].clone(), args[1].clone()]),
            _ if numbers::NUMBER_NATIVES.iter().any(|(n, _)| *n == name) => {
                let mut numbers = vec![];
                for x in &args {
                    numbers.push(match &*self.base_value(x)? {
                        Value::Num(n, _) => Some(n.clone()),
                        _ => None,
                    });
                }
                // (A static run words a non-number as the checker does.)
                if self.checking.is_some() {
                    if let Some(at) = numbers.iter().position(|n| n.is_none()) {
                        let t = self.checker_type(&args[at])?;
                        return Err(self.refused(unfit(&t, "Number"), &args[at..=at]));
                    }
                }
                match numbers::numeric_native(name, &numbers)? {
                    numbers::NumOrBool::Num(n) => num(n),
                    numbers::NumOrBool::Bool(b) => boolean(b),
                }
            }
            "insert" | "lookup" | "has" | "remove" => {
                let map = self.force(&args[1])?;
                let Value::Map(pairs) = &*map else { return err(format!("{name} expects a HashMap")) };
                if self.checking.is_some() {
                    self.takes(name, &args)?;
                }
                match name {
                    "insert" => {
                        let mut pairs = pairs.clone();
                        // (A key already there keeps its place.)
                        for (k, x) in self.associations(&args[0])? {
                            match self.map_position(&pairs, &k)? {
                                Some(n) => pairs.set(n, (k, x)),
                                None => pairs.push((k, x)),
                            }
                        }
                        Rc::new(Value::Map(pairs))
                    }
                    _ => {
                        let key = self.force(&args[0])?;
                        let at = self.map_position(pairs, &key)?;
                        match (name, at) {
                            ("lookup", Some(n)) => return Ok(Step::Val(self.force(&pairs[n].1)?)),
                            ("lookup", None) => return err("HashMap key not found"),
                            ("has", _) => boolean(at.is_some()),
                            (_, Some(n)) => {
                                let mut left = pairs.to_vec();
                                left.remove(n);
                                Rc::new(Value::Map(left.into()))
                            }
                            _ => map.clone(),
                        }
                    }
                }
            }
            "keys" | "values" => {
                let map = self.force(&a)?;
                let Value::Map(pairs) = &*map else { return err(format!("{name} expects a HashMap")) };
                list_of(pairs.iter().map(|(k, x)| if name == "keys" { k.clone() } else { x.clone() }).collect())
            }
            "toJson" | "prettyJson" => string(&self.to_json(&a, if name == "prettyJson" { 2 } else { 0 }, name)?),
            "fromJson" => {
                let text = self.text_of(&a)?;
                from_json(&text, "fromJson")?
            }
            "intrinsics.tag" => {
                let fields = self.elements(&args[2])?;
                let owner = self.force(&args[0])?;
                let tag = self.force(&args[1])?;
                // (A type named as its constructor is bound to the constructor.)
                let family = match &*owner {
                    Value::Type(t) => t.family.clone(),
                    Value::Native(Native { kind: NativeKind::Constructor { family, .. }, .. }, _) => family.clone(),
                    _ => None,
                };
                let tag_name: Rc<str> = match &*tag {
                    Value::Native(Native { kind: NativeKind::Constructor { tag, .. }, .. }, _) => tag.clone(),
                    Value::Variant { tag, .. } => tag.clone(),
                    _ => return err("intrinsics.tag needs a constructor"),
                };
                Rc::new(Value::Variant { tag: tag_name, fields, family })
            }
            _ => return err(format!("the Rust interpreter has no native '{}' yet", name)),
        };
        Ok(Step::Val(v))
    }
}

fn n_text(n: &Numeric) -> String {
    numbers::number_text(n, false)
}

fn binds(s: &E) -> bool {
    matches!(&**s, Expr::StmDef { .. } | Expr::TypeDef(_)) || matches!(&**s, Expr::PatDef { eager: false, .. }) || is_use(s).is_some()
}

// f \ g: x -> f (g x).
fn composed(f: V, g: V) -> V {
    of_two(f, g, app(var("$f"), app(var("$g"), var("$x"))))
}
// x -> f x (g x): S.
fn shared(f: V, g: V) -> V {
    of_two(f, g, app(app(var("$f"), var("$x")), app(var("$g"), var("$x"))))
}
fn of_two(f: V, g: V, body: E) -> V {
    let env = scope(None, false);
    env.set("$f", f);
    env.set("$g", g);
    Rc::new(Value::Closure { params: Rc::from(vec![Rc::<str>::from("$x")]), at: 0, body, env, applied: vec![] })
}

pub fn power(x: &Numeric, y: &Numeric) -> Result<Numeric> {
    numbers::expt(x, y)
}

// A range of machine integers: each cell its number, the next made when read.
fn int_range(lo: i64, step: i64, hi: Option<i64>) -> V {
    if let Some(h) = hi {
        if (step < 0 && lo < h) || (step >= 0 && lo > h) {
            return nil();
        }
    }
    let tail = match lo.checked_add(step) {
        Some(next) => deferred(move |_| Ok(int_range(next, step, hi))),
        None => {
            let (n, st) = (Numeric::Int(BigInt::from_i64(lo).add(&BigInt::from_i64(step))), Numeric::Int(BigInt::from_i64(step)));
            let h = hi.map(|h| Numeric::Int(BigInt::from_i64(h)));
            deferred(move |_| Ok(range(n, st, h)))
        }
    };
    cons(int(lo), tail)
}

fn range(lo: Numeric, step: Numeric, hi: Option<Numeric>) -> V {
    // (A bounded one with a float in it is all floats, each lo + n * step,
    // the last within a rounding of the bound taken as the bound.)
    if let Some(h) = &hi {
        if [&lo, &step, h].iter().any(|n| matches!(n, Numeric::Float(_))) {
            return float_range(numbers::as_float(&lo), numbers::as_float(&step), numbers::as_float(h), 0);
        }
    }
    // (An endless one is a range value; a float one steps in floats.)
    if hi.is_none() {
        return Rc::new(match (&lo, &step) {
            (Numeric::Float(_), _) | (_, Numeric::Float(_)) => Value::Range(Numeric::Float(numbers::as_float(&lo)), Numeric::Float(numbers::as_float(&step)), 0),
            _ => Value::Range(lo, step, 0),
        });
    }
    let small = |n: &Numeric| match n {
        Numeric::Int(i) => i.to_i64(),
        _ => None,
    };
    if let (Some(l), Some(st)) = (small(&lo), small(&step)) {
        match &hi {
            None => return int_range(l, st, None),
            Some(h) => {
                if let Some(h) = small(h) {
                    return int_range(l, st, Some(h));
                }
            }
        }
    }
    if let Some(h) = &hi {
        let past = match numbers::compare(&step, &Numeric::Int(BigInt::zero())) {
            Ok(Some(std::cmp::Ordering::Less)) => numbers::compare(&lo, h).ok().flatten() == Some(std::cmp::Ordering::Less),
            _ => numbers::compare(&lo, h).ok().flatten() == Some(std::cmp::Ordering::Greater),
        };
        if past {
            return nil();
        }
    }
    let next = numbers::arithmetic("+", &lo, &step).unwrap_or(lo.clone());
    let tail = deferred(move |_| Ok(range(next, step, hi)));
    cons(num(lo), tail)
}

fn append(e: &mut Engine, x: V, y: V) -> Result<V> {
    match e.cell(&x)? {
        None => Ok(y),
        Some((h, t)) => Ok(cons(h, deferred(move |e| append(e, t, y)))),
    }
}
fn take(n: i64, xs: V) -> V {
    if n <= 0 {
        return nil();
    }
    deferred(move |e| {
        Ok(match e.cell(&xs)? {
            None => nil(),
            Some((h, t)) => cons(h, take(n - 1, t)),
        })
    })
}
fn map_list(f: V, xs: V) -> V {
    deferred(move |e| {
        Ok(match e.cell(&xs)? {
            None => nil(),
            Some((h, t)) => {
                let g = f.clone();
                cons(deferred(move |e| e.apply_value(&g, h)), map_list(f, t))
            }
        })
    })
}
fn filter_list(e: &mut Engine, f: V, xs: V) -> Result<V> {
    let mut cur = xs;
    loop {
        match e.cell(&cur)? {
            None => return Ok(nil()),
            Some((h, t)) => {
                let keep = e.apply_value(&f, h.clone())?;
                if e.truthy(&keep)? {
                    let g = f.clone();
                    return Ok(cons(h, deferred(move |e| filter_list(e, g, t))));
                }
                cur = t;
            }
        }
    }
}
fn foldr(e: &mut Engine, f: V, z: V, xs: V) -> Result<V> {
    match e.cell(&xs)? {
        None => Ok(z),
        Some((h, t)) => {
            let g = f.clone();
            let rest = deferred(move |e| foldr(e, g, z, t));
            let fh = e.apply_value(&f, h)?;
            e.apply_value(&fh, rest)
        }
    }
}
fn iterate(f: V, x: V) -> V {
    let g = f.clone();
    let x2 = x.clone();
    cons(x, deferred(move |e| {
        let next = deferred(move |e| e.apply_value(&g, x2));
        let _ = e;
        Ok(iterate(f, next))
    }))
}
fn zip_with(f: V, xs: V, ys: V) -> V {
    deferred(move |e| {
        // (An empty first list demands nothing else.)
        let Some((x, xt)) = e.cell(&xs)? else { return Ok(nil()) };
        Ok(match (Some((x, xt)), e.cell(&ys)?) {
            (Some((x, xt)), Some((y, yt))) => {
                let g = f.clone();
                let item = deferred(move |e| {
                    let gx = e.apply_value(&g, x)?;
                    e.apply_value(&gx, y)
                });
                cons(item, zip_with(f, xt, yt))
            }
            _ => nil(),
        })
    })
}

pub fn error_kind(e: &Error) -> Kind {
    e.kind
}

// Values and scopes refer to each other in cycles (a recursive function's
// scope holds the function): dropping an engine empties every scope and
// thunk it reaches, so the cycles let go.
impl Drop for Engine {
    fn drop(&mut self) {
        let mut seen: HashSet<usize> = HashSet::new();
        let mut scopes: Vec<Env> = vec![self.program.clone()];
        let mut values: Vec<V> = vec![];
        let mut cells: Vec<V> = vec![];
        let mut all_scopes: Vec<Env> = vec![];
        loop {
            if let Some(s) = scopes.pop() {
                if !seen.insert(Rc::as_ptr(&s) as usize) {
                    continue;
                }
                values.extend(s.vars.borrow().values().cloned());
                if let Some(p) = &s.parent {
                    scopes.push(p.clone());
                }
                all_scopes.push(s);
                continue;
            }
            let Some(v) = values.pop() else { break };
            if !seen.insert(Rc::as_ptr(&v) as usize) {
                continue;
            }
            match &*v {
                Value::Cons(h, t) => values.extend([h.clone(), t.clone()]),
                Value::Record(f) => values.extend(f.iter().map(|(_, x)| x.clone())),
                Value::Variant { fields, family, .. } => {
                    values.extend(fields.iter().cloned());
                    if let Some(f) = family {
                        scopes.push(f.env.clone());
                    }
                }
                Value::Closure { env, applied, .. } => {
                    scopes.push(env.clone());
                    values.extend(applied.iter().cloned());
                }
                Value::Clauses(f, applied) => {
                    scopes.push(f.env.clone());
                    values.extend(applied.iter().cloned());
                    if let Some(x) = &f.fallback {
                        values.push(x.clone());
                    }
                }
                Value::Native(n, applied) => {
                    values.extend(applied.iter().cloned());
                    if let NativeKind::Constructor { logic: Some(l), family, .. } = &n.kind {
                        values.push(l.clone());
                        if let Some(f) = family {
                            scopes.push(f.env.clone());
                        }
                    }
                }
                Value::Type(t) => {
                    values.extend(t.arguments.iter().cloned());
                    values.extend(t.choices.iter().cloned());
                    if let Some(f) = &t.family {
                        scopes.push(f.env.clone());
                    }
                }
                Value::Thunk(cell, _) => {
                    if let Ok(state) = cell.try_borrow() {
                        match &*state {
                            Thunk::Done(x) | Thunk::Tail(x) => values.push(x.clone()),
                            Thunk::Pending(_, env) => scopes.push(env.clone()),
                            _ => {}
                        }
                    }
                    cells.push(v.clone());
                }
                Value::Mutable(cell) => values.push(cell.borrow().clone()),
                Value::Map(pairs) => values.extend(pairs.iter().flat_map(|(k, x)| [k.clone(), x.clone()])),
                _ => {}
            }
        }
        for s in all_scopes {
            s.vars.borrow_mut().clear();
        }
        for c in cells {
            if let Value::Thunk(cell, _) = &*c {
                if let Ok(mut state) = cell.try_borrow_mut() {
                    *state = Thunk::Busy;
                }
            }
        }
    }
}

// A top-level statement as a block's.
fn stmt_expr(t: TopLevel) -> E {
    match t {
        TopLevel::Def { name, clauses } => rc(Expr::StmDef { name, clauses, declared: false }),
        TopLevel::Expr(e) => e,
        TopLevel::Type(d) => rc(Expr::TypeDef(d)),
        TopLevel::PatDef { pattern, value, eager, update } => rc(Expr::PatDef { pattern, value, eager, update }),
    }
}

// A number and each item of a list, combined by op (the number on its side).
fn broadcast_list(op: String, scalar: V, collection: V, scalar_left: bool) -> V {
    deferred(move |e| {
        Ok(match e.cell(&collection)? {
            None => nil(),
            Some((h, t)) => {
                let (o, sc) = (op.clone(), scalar.clone());
                let head = deferred(move |e| if scalar_left { e.array_arithmetic(&o, &sc, &h, true) } else { e.array_arithmetic(&o, &h, &sc, true) });
                cons(head, broadcast_list(op, scalar, t, scalar_left))
            }
        })
    })
}

// The items of a list at a list of indices.
fn select_list(values: V, indices: V) -> V {
    deferred(move |e| {
        Ok(match e.cell(&indices)? {
            None => nil(),
            Some((h, t)) => {
                let vs = values.clone();
                cons(deferred(move |e| e.builtin_get(&vs, h)), select_list(values, t))
            }
        })
    })
}

// Whether an item binds names (a definition, a pattern binding, a type, an opening).
pub fn item_binds(x: &E) -> bool {
    matches!(&**x, Expr::StmDef { .. } | Expr::TypeDef(_) | Expr::PatDef { eager: false, .. }) || is_use(x).is_some()
}

// A list of types given a list, slot by slot: a shape error appears when the
// spine is read.
fn template_list(templates: V, values: V) -> V {
    deferred(move |e| {
        Ok(match (e.cell(&templates)?, e.cell(&values)?) {
            (None, None) => nil(),
            (Some((slot, ts)), Some((x, xs))) => cons(deferred(move |e| e.fill(&slot, &x)), template_list(ts, xs)),
            _ => return err("list template and input must have the same length"),
        })
    })
}

// A clause's patterns and guard, names renamed in order (f (x : Int) and
// f (y : Int) are one clause; _ is a name nothing else uses).
pub fn clause_key(own: &Rc<str>, c: &Clause) -> String {
    // (The definition's own name is itself, no parameter: x x = 1 tests x.)
    let mut names: Vec<Rc<str>> = vec![own.clone()];
    let mut unused = 0;
    fn key(p: &Pattern, names: &mut Vec<Rc<str>>, unused: &mut usize) -> String {
        let name = |n: &Rc<str>, names: &mut Vec<Rc<str>>| -> String {
            match names.iter().position(|m| m == n) {
                Some(i) => format!("#{}", i),
                None => {
                    names.push(n.clone());
                    format!("#{}", names.len() - 1)
                }
            }
        };
        match p {
            Pattern::Var(n) => name(n, names),
            Pattern::Wildcard => {
                *unused += 1;
                format!("_{}", unused)
            }
            Pattern::TypeBind { name: n, value } => format!("({}:{})", key(value, names, unused), name(n, names)),
            Pattern::As { left, right } => format!("{}.{}", key(left, names, unused), key(right, names, unused)),
            Pattern::Schema { type_, value, .. } => format!("({}:{})", key(value, names, unused), crate::printer::source(type_)),
            Pattern::List(v) => format!("[{}]", v.iter().map(|q| key(q, names, unused)).collect::<Vec<_>>().join(",")),
            Pattern::Cons { head, tail, op } => format!("({}{}{})", key(head, names, unused), op.as_deref().unwrap_or("::"), key(tail, names, unused)),
            Pattern::Constr { tag, args, typed, .. } => format!("({}{} {})", tag, if *typed { ":" } else { "" }, args.iter().map(|q| key(q, names, unused)).collect::<Vec<_>>().join(" ")),
            Pattern::RecPat(v) => format!("[{}]", v.iter().map(|(k, b)| format!("{}={}", name(b, names), k)).collect::<Vec<_>>().join(",")),
            Pattern::Guarded { value, guard } => format!("({}|{})", key(value, names, unused), crate::printer::source(guard)),
            other => crate::printer::pattern_source(other),
        }
    }
    let params: Vec<String> = c.params.iter().map(|p| key(p, &mut names, &mut unused)).collect();
    format!("{}|{}", params.join(" "), c.guard.as_ref().map(crate::printer::source).unwrap_or_default())
}

// A parameter read as the index it writes (arr i = 9): its expression.
fn ascribed(t: E, x: E) -> E {
    rc(Expr::App { f: t, a: x, ascribed: true, types: false, field: false })
}
fn assignment_key(p: &Pattern) -> Result<E> {
    Ok(match p {
        Pattern::Var(n) => rc(Expr::Var(n.clone())),
        Pattern::Int(v) => rc(Expr::Int(v.clone())),
        Pattern::Str(v) => rc(Expr::Str(v.clone())),
        Pattern::Bool(v) => rc(Expr::Bool(*v)),
        Pattern::Char(v) => rc(Expr::Char(*v)),
        Pattern::Float(v) => rc(Expr::Float(*v)),
        Pattern::List(v) => list(v.iter().map(assignment_key).collect::<Result<_>>()?),
        Pattern::Constr { tag, args, typed: false, .. } => {
            let mut head = var(tag);
            for a in args {
                head = app(head, assignment_key(a)?);
            }
            head
        }
        // (An ascribed index is that ascription: arr (i : Int32) = 2,
        // arr (0 : next) = 2.)
        Pattern::Constr { tag, args, typed: true, .. } if args.len() == 1 => ascribed(var(tag), assignment_key(&args[0])?),
        Pattern::TypeBind { name, value } => ascribed(var(name), assignment_key(value)?),
        Pattern::Schema { type_, value, .. } => ascribed(type_.clone(), assignment_key(value)?),
        _ => return err("collection assignment needs an index expression, not a destructuring pattern"),
    })
}

// The free lowercase names within a type's arguments ((List (List a)) has a),
// each a type variable.
fn type_variables(t: &E, inner: bool, out: &mut Vec<Rc<str>>) {
    match &**t {
        Expr::Var(n) if inner && lower(n) => {
            if !out.contains(n) {
                out.push(n.clone());
            }
        }
        Expr::App { f, a, .. } => {
            type_variables(a, true, out);
            type_variables(f, inner, out);
        }
        Expr::List { v, .. } => v.iter().for_each(|x| type_variables(x, true, out)),
        Expr::Record { v, .. } => v.iter().for_each(|(_, x)| type_variables(x, true, out)),
        Expr::Block { stmts, .. } if stmts.len() == 1 => type_variables(&stmts[0], inner, out),
        _ => {}
    }
}

// A type's text with its variables named in order of appearance, so types
// differing only in variable names read alike.
fn canonical_type_text(text: &str) -> String {
    let mut names: Vec<String> = vec![];
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_alphabetic() && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_')) {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if c.is_lowercase() {
                let n = names.iter().position(|w| *w == word).unwrap_or_else(|| {
                    names.push(word.clone());
                    names.len() - 1
                });
                out.push_str(&format!("t{n}"));
            } else {
                out.push_str(&word);
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

// Whether a value is known without running anything: evaluated, or a name
// for one that is.
// Whether a value is known without running anything: evaluated, or
// written as a literal.
// A family of lists, known by the length its index makes: those counting n
// are one type, Vect.
fn list_family(name: &Rc<str>, step: usize) -> V {
    let shown: Rc<str> = if step == 1 { "Vect".into() } else { name.clone() };
    Rc::new(Value::Type(Rc::new(TypeV { name: shown, arguments: vec![], family: None, choices: vec![], refine: None, counts: Some(step), description: None, read: false })))
}
fn known_now(x: &V) -> bool {
    known_within(x, 0)
}
// (A name passes on what it names: an argument naming an item is as known.)
fn known_within(x: &V, depth: usize) -> bool {
    ready(x, 0) || match &**x {
        Value::Thunk(c, _) => match &*c.borrow() {
            Thunk::Pending(e, _) if literal(e) => true,
            Thunk::Pending(e, env) if depth < 64 => match &**e {
                Expr::Var(n) => env.get(n).is_some_and(|y| known_within(&y, depth + 1)),
                _ => false,
            },
            _ => false,
        },
        _ => false,
    }
}
fn ready(x: &V, depth: usize) -> bool {
    match &**x {
        Value::Thunk(cell, _) => match &*cell.borrow() {
            Thunk::Done(_) => true,
            Thunk::Tail(t) if depth < 64 => ready(t, depth + 1),
            Thunk::Pending(e, env) if depth < 64 => match &**e {
                Expr::Var(n) => env.get(n).is_some_and(|y| ready(&y, depth + 1)),
                _ => false,
            },
            _ => false,
        },
        _ => true,
    }
}

// Whether an expression makes a value of a type declared here: its head is
// a constructor of one (Some, Parser ...).
fn makes_declared(e: &E, env: &Env) -> bool {
    let mut head = e.clone();
    while let Expr::App { f, .. } = &*head.clone() {
        head = f.clone();
    }
    let Expr::Var(n) = &*head else { return false };
    if !upper(n) {
        return false;
    }
    &**n == "List" || env.get(n).is_some_and(|v| matches!(&*v, Value::Native(Native { kind: NativeKind::Constructor { family: Some(_), .. }, .. }, _) | Value::Variant { family: Some(_), .. }) || matches!(&*v, Value::Type(t) if t.family.is_some()))
}

// An action, as a value.
fn io_value(f: impl Fn(&mut Engine) -> Result<IoStep> + 'static) -> V {
    Rc::new(Value::Io(Rc::new(f)))
}

// An expression without the parentheses around it: (x = 10) is x = 10.
fn bare_block(e: &E) -> E {
    let mut e = e.clone();
    while let Expr::Block { stmts, .. } = &*e.clone() {
        if stmts.len() != 1 {
            break;
        }
        e = stmts[0].clone();
    }
    e
}

// Whether an expression names n.
fn mentions(e: &E, n: &str) -> bool {
    match &**e {
        Expr::Var(m) => &**m == n,
        _ => children(e).iter().chain(&crate::ast::clause_bodies(e)).any(|c| mentions(c, n)),
    }
}
// The names an expression reads, its operators' among them.
fn names_read(e: &E, out: &mut Vec<Rc<str>>) {
    let name = match &**e {
        Expr::Var(n) => Some(n.clone()),
        Expr::Binop { op, .. } => Some(op.clone()),
        _ => None,
    };
    if let Some(n) = name.filter(|n| !out.contains(n)) {
        out.push(n);
    }
    children(e).iter().for_each(|c| names_read(c, out));
}
// Whether two values are one, or plain ones (a number, text, a Bool) of the
// same type, whose types tell nothing more.
fn same_typed(a: &V, b: &V) -> bool {
    let computed = |v: &V| {
        let mut v = v.clone();
        loop {
            let next = match &*v {
                Value::Thunk(cell, _) => match &*cell.borrow() {
                    Thunk::Done(x) => x.clone(),
                    _ => return v.clone(),
                },
                _ => return v.clone(),
            };
            v = next;
        }
    };
    if Rc::ptr_eq(a, b) {
        return true;
    }
    let (a, b) = (computed(a), computed(b));
    Rc::ptr_eq(&a, &b) || match (&*a, &*b) {
        (Value::Num(x, t), Value::Num(y, u)) => numbers::numeric_type(x, t.as_deref()) == numbers::numeric_type(y, u.as_deref()),
        (Value::Str(..), Value::Str(..)) | (Value::Char(_), Value::Char(_)) | (Value::Bool(_), Value::Bool(_)) => true,
        _ => false,
    }
}
// The names an expression holds that a scope does not bind (one the
// expression binds itself among them), each with its first place.
fn names_unbound(e: &E, env: &Env, out: &mut Vec<(Rc<str>, E)>) {
    if let Expr::Var(n) = &**e {
        if env.get(n).is_none() && !out.iter().any(|(m, _)| m == n) {
            out.push((n.clone(), e.clone()));
        }
    }
    children(e).iter().chain(&crate::ast::clause_bodies(e)).for_each(|c| names_unbound(c, env, out));
}
// Which use of a condition a choice is: its code, and that of what its names
// were given, as far as depth. So each call of a helper that asks one (when,
// unless) asks its own, and each turn of a loop the same.
fn code_site(e: &E, env: Option<Env>, depth: usize) -> usize {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (Rc::as_ptr(e) as usize).hash(&mut h);
    if let Some(env) = env.filter(|_| depth > 0) {
        let mut names = vec![];
        free_names(e, &mut names);
        for n in names {
            if let Some(Value::Thunk(_, Some(w))) = env.get(&n).as_deref() {
                code_site(&w.expr, w.env(), depth - 1).hash(&mut h);
            }
        }
    }
    h.finish() as usize
}
// The names an expression reads.
fn free_names(e: &E, out: &mut Vec<Rc<str>>) {
    match &**e {
        Expr::Var(m) => {
            if !out.contains(m) {
                out.push(m.clone());
            }
        }
        _ => children(e).iter().chain(&crate::ast::clause_bodies(e)).for_each(|c| free_names(c, out)),
    }
}

// An endless range's nth item: lo + n * step (a float one so computed, as
// adding the step each time would drift); one that no longer advances at its
// precision is an error.
fn range_item(lo: &Numeric, step: &Numeric, n: u64) -> Result<Numeric> {
    if n == 0 {
        return Ok(lo.clone());
    }
    if let (Numeric::Float(l), Numeric::Float(st)) = (lo, step) {
        let current = l + n as f64 * st;
        if !current.is_finite() || (*st != 0.0 && current == l + (n - 1) as f64 * st) {
            return err("float range cannot advance at this precision");
        }
        return Ok(Numeric::Float(current));
    }
    if let (Numeric::Int(l), Numeric::Int(st)) = (lo, step) {
        let small = l.to_i64().zip(st.to_i64()).and_then(|(l, st)| i64::try_from(n).ok()?.checked_mul(st)?.checked_add(l));
        if let Some(x) = small {
            return Ok(Numeric::Int(BigInt::from_i64(x)));
        }
    }
    numbers::arithmetic("+", lo, &numbers::arithmetic("*", &Numeric::Int(BigInt::from_u64(n)), step)?)
}

// An APN value for JSON text: objects their [key,value]
// pairs (a repeated key keeps its last value), arrays lists, integers exact,
// other numbers Floats, null [].
pub fn from_json(text: &str, name: &str) -> Result<V> {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0;
    let fail = |m: String, pos: usize| -> Result<V> { err(format!("{name}: {m} at position {pos}")) };
    fn space(c: &[char], pos: &mut usize) {
        while *pos < c.len() && " \t\n\r".contains(c[*pos]) {
            *pos += 1;
        }
    }
    fn starts(c: &[char], pos: usize, lit: &str) -> bool {
        lit.chars().enumerate().all(|(i, x)| c.get(pos + i) == Some(&x))
    }
    fn string(c: &[char], pos: &mut usize) -> Option<String> {
        if c.get(*pos) != Some(&'"') {
            return None;
        }
        let mut i = *pos + 1;
        let mut out = String::new();
        loop {
            let ch = *c.get(i)?;
            match ch {
                '"' => {
                    *pos = i + 1;
                    return Some(out);
                }
                '\\' => {
                    let e = *c.get(i + 1)?;
                    match e {
                        '"' | '\\' | '/' => out.push(e),
                        'b' => out.push('\x08'),
                        'f' => out.push('\x0c'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let hex: String = c.get(i + 2..i + 6)?.iter().collect();
                            let mut code = u32::from_str_radix(&hex, 16).ok()?;
                            i += 4;
                            // (A surrogate pair is one character.)
                            if (0xD800..0xDC00).contains(&code) && c.get(i + 2) == Some(&'\\') && c.get(i + 3) == Some(&'u') {
                                let low: String = c.get(i + 4..i + 8)?.iter().collect();
                                let low = u32::from_str_radix(&low, 16).ok()?;
                                if (0xDC00..0xE000).contains(&low) {
                                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                    i += 6;
                                }
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        _ => return None,
                    }
                    i += 2;
                }
                c if (c as u32) < 0x20 => return None,
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
    }
    fn value(c: &[char], pos: &mut usize, fail: &dyn Fn(String, usize) -> Result<V>) -> Result<V> {
        space(c, pos);
        let expect = |pos: &mut usize, lit: char| -> Result<()> {
            if c.get(*pos) == Some(&lit) {
                *pos += 1;
                Ok(())
            } else {
                fail(format!("expected {}", crate::json::quote(&lit.to_string())), *pos).map(|_| ())
            }
        };
        match c.get(*pos) {
            Some('{') => {
                *pos += 1;
                let mut fields: Vec<(String, V)> = vec![];
                space(c, pos);
                if c.get(*pos) == Some(&'}') {
                    *pos += 1;
                } else {
                    loop {
                        space(c, pos);
                        if c.get(*pos) != Some(&'"') {
                            return fail("expected a string key".into(), *pos);
                        }
                        let Some(key) = string(c, pos) else { return fail("invalid string".into(), *pos) };
                        space(c, pos);
                        expect(pos, ':')?;
                        let item = value(c, pos, fail)?;
                        fields.retain(|(k, _)| *k != key);
                        fields.push((key, item));
                        space(c, pos);
                        if c.get(*pos) == Some(&',') {
                            *pos += 1;
                            continue;
                        }
                        expect(pos, '}')?;
                        break;
                    }
                }
                Ok(list_of(fields.into_iter().map(|(k, x)| list_of(vec![crate::value::string(&k), x])).collect()))
            }
            Some('[') => {
                *pos += 1;
                let mut items = vec![];
                space(c, pos);
                if c.get(*pos) == Some(&']') {
                    *pos += 1;
                    return Ok(list_of(items));
                }
                loop {
                    items.push(value(c, pos, fail)?);
                    space(c, pos);
                    if c.get(*pos) == Some(&',') {
                        *pos += 1;
                        continue;
                    }
                    expect(pos, ']')?;
                    return Ok(list_of(items));
                }
            }
            Some('"') => match string(c, pos) {
                Some(s) => Ok(crate::value::string(&s)),
                None => fail("invalid string".into(), *pos),
            },
            _ if starts(c, *pos, "true") => {
                *pos += 4;
                Ok(boolean(true))
            }
            _ if starts(c, *pos, "false") => {
                *pos += 5;
                Ok(boolean(false))
            }
            _ if starts(c, *pos, "null") => {
                *pos += 4;
                Ok(nil())
            }
            _ => {
                // -?(0|[1-9]d*)(.d+)?([eE][+-]?d+)?
                let start = *pos;
                let mut i = start;
                let digits = |i: &mut usize| {
                    let s = *i;
                    while c.get(*i).is_some_and(|d| d.is_ascii_digit()) {
                        *i += 1;
                    }
                    *i > s
                };
                if c.get(i) == Some(&'-') {
                    i += 1;
                }
                let int_start = i;
                if c.get(i) == Some(&'0') {
                    i += 1;
                } else if !digits(&mut i) {
                    let m = if *pos >= c.len() { "unexpected end of input".to_string() } else { format!("unexpected {}", crate::json::quote(&c[*pos].to_string())) };
                    return fail(m, *pos);
                }
                let _ = int_start;
                let mut float = false;
                if c.get(i) == Some(&'.') && c.get(i + 1).is_some_and(|d| d.is_ascii_digit()) {
                    i += 1;
                    digits(&mut i);
                    float = true;
                }
                if matches!(c.get(i), Some('e' | 'E')) {
                    let mut j = i + 1;
                    if matches!(c.get(j), Some('+' | '-')) {
                        j += 1;
                    }
                    if digits(&mut j) {
                        i = j;
                        float = true;
                    }
                }
                let text: String = c[start..i].iter().collect();
                *pos = i;
                Ok(if float {
                    num(Numeric::Float(text.parse().unwrap_or(f64::NAN)))
                } else {
                    num(Numeric::Int(BigInt::parse_radix(text.trim_start_matches('-'), 10).map(|n| if text.starts_with('-') { n.neg() } else { n }).unwrap()))
                })
            }
        }
    }
    let result = value(&chars, &mut pos, &fail)?;
    space(&chars, &mut pos);
    if pos < chars.len() {
        return fail(format!("unexpected {}", crate::json::quote(&chars[pos].to_string())), pos);
    }
    Ok(result)
}

// An action's argument as written, to evaluate again at each run (the
// expressions written in the call, not a value passed in by a name).
fn fresh(v: &V) -> V {
    match &**v {
        Value::Thunk(_, Some(w)) if w.call => w.env().map_or_else(|| v.clone(), |env| call_thunk(&w.expr, &env)),
        _ => v.clone(),
    }
}

// A record ++ a record: the left's fields in their places, the right's
// values for the keys both have, then the right's new keys.
fn merge_records(l: &V, r: &V) -> V {
    let (Value::Record(f), Value::Record(g)) = (&**l, &**r) else { return l.clone() };
    let mut out = f.clone();
    for (k, v) in g {
        match out.iter_mut().find(|(n, _)| n == k) {
            Some(slot) => slot.1 = v.clone(),
            None => out.push((k.clone(), v.clone())),
        }
    }
    Rc::new(Value::Record(out))
}

// A bounded float range from its nth item on.
fn float_range(lo: f64, step: f64, hi: f64, n: u64) -> V {
    deferred(move |_| {
        let current = lo + n as f64 * step;
        let tolerance = if step == 0.0 { 0.0 } else { (step.abs() / 2.0).min(4.0 * f64::EPSILON * 1f64.max(current.abs()).max(hi.abs())) };
        if if step >= 0.0 { current > hi + tolerance } else { current < hi - tolerance } {
            return Ok(nil());
        }
        if !current.is_finite() || (n > 0 && step != 0.0 && current == lo + (n - 1) as f64 * step) {
            return err("float range cannot advance at this precision");
        }
        let value = if (current - hi).abs() <= tolerance { hi } else { current };
        Ok(cons(num(Numeric::Float(value)), float_range(lo, step, hi, n + 1)))
    })
}

// A clause with the lambdas written in its body taken as its parameters.
// A type with each _ written as an item or field read as any type.
fn any_items(t: &E) -> E {
    let item = |x: &E| if matches!(&**x, Expr::Placeholder) { var(" any") } else { any_items(x) };
    match &**t {
        Expr::List { v, types } => rc(Expr::List { v: v.iter().map(item).collect(), types: *types }),
        Expr::Record { v, items, declared } => rc(Expr::Record {
            v: v.iter().map(|(k, x)| (k.clone(), item(x))).collect(),
            items: items.as_ref().map(|xs| xs.iter().map(|x| match &**x {
                Expr::StmDef { name, clauses, declared } => rc(Expr::StmDef { name: name.clone(), clauses: clauses.iter().map(|c| Clause { params: c.params.clone(), body: item(&c.body), guard: c.guard.clone() }).collect(), declared: *declared }),
                _ => x.clone(),
            }).collect()),
            declared: declared.clone(),
        }),
        Expr::Block { stmts, style: '(' } if stmts.len() == 1 => rc(Expr::Block { stmts: vec![any_items(&stmts[0])], style: '(' }),
        _ => t.clone(),
    }
}
// Lambda [p] [e], where Lambda is the prelude's, as the lambda p -> e it
// spells (-> being its sugar, as a written list is the prelude's ::).
fn lambda_call(e: &E, is_lambda: &dyn Fn(&str) -> bool) -> Option<E> {
    let Expr::App { f, a, .. } = &**e else { return None };
    let (Expr::App { f: head, a: patterns, .. }, Expr::List { v: body, .. }) = (&**f, &**a) else { return None };
    let (Expr::Var(n), Expr::List { v: patterns, .. }) = (&**head, &**patterns) else { return None };
    if body.len() != 1 || patterns.is_empty() || !is_lambda(n) {
        return None;
    }
    lambda_code(patterns, body[0].clone()).ok()
}
// The lambda Lambda's patterns and body write: p, q -> e.
fn lambda_code(patterns: &[E], body: E) -> Result<E> {
    let written = || patterns.iter().map(crate::printer::source).collect::<Vec<_>>().join(", ");
    let text = format!("{} -> 0", patterns.iter().map(|e| format!("({})", crate::printer::source(e))).collect::<Vec<_>>().join(", "));
    let program = parser::parse(&text)?;
    match program.statements.first() {
        Some(TopLevel::Expr(e)) => match &**e {
            Expr::Lambda { params, .. } => Ok(rc(Expr::Lambda { params: params.clone(), body })),
            Expr::PatternLambda { params, guard, .. } => Ok(rc(Expr::PatternLambda { params: params.clone(), body, guard: guard.clone() })),
            _ => err(format!("Lambda's patterns are patterns, not {}", written())),
        },
        _ => err(format!("Lambda's patterns are patterns, not {}", written())),
    }
}
// Code with the names its patterns and lambdas bind renamed in the order
// they are bound (#0, #1, ...), so code written alike reads alike; a
// Lambda call read as the lambda it spells.
fn canonical_code(e: &E, names: &HashMap<Rc<str>, Rc<str>>, count: &mut usize, is_lambda: &dyn Fn(&str) -> bool) -> E {
    if let Some(l) = lambda_call(e, is_lambda) {
        return canonical_code(&l, names, count, is_lambda);
    }
    match &**e {
        Expr::Var(n) => names.get(n).map(|m| rc(Expr::Var(m.clone()))).unwrap_or_else(|| e.clone()),
        Expr::Lambda { params, body } => {
            let mut inner = names.clone();
            let params = params.iter().map(|p| renamed(p, &mut inner, count)).collect();
            rc(Expr::Lambda { params, body: canonical_code(body, &inner, count, is_lambda) })
        }
        Expr::PatternLambda { params, body, guard } => {
            let mut inner = names.clone();
            let params = params.iter().map(|p| canonical_pattern(p, &mut inner, count, is_lambda)).collect();
            let guard = guard.as_ref().map(|g| canonical_code(g, &inner, count, is_lambda));
            rc(Expr::PatternLambda { params, body: canonical_code(body, &inner, count, is_lambda), guard })
        }
        _ => map_children(e, &mut |c| canonical_code(c, names, count, is_lambda)),
    }
}
// The names a pattern q binds with the name p, which it takes all of, binds
// at the same place, if any.
fn same_places(q: &Pattern, p: &Pattern, each: &mut dyn FnMut(Rc<str>, Option<Rc<str>>)) {
    // (The name a pattern gives the whole value.)
    fn whole(p: &Pattern) -> Option<Rc<str>> {
        match p {
            Pattern::Var(n) | Pattern::TypeBind { name: n, .. } => Some(n.clone()),
            Pattern::As { left, right } => whole(left).or_else(|| whole(right)),
            Pattern::Schema { value, .. } | Pattern::Guarded { value, .. } => whole(value),
            Pattern::Constr { args, typed: true, .. } if args.len() == 1 => whole(&args[0]),
            _ => None,
        }
    }
    let typed = |p: &Pattern| match p {
        Pattern::Schema { value, .. } => (**value).clone(),
        Pattern::Constr { args, typed: true, .. } if args.len() == 1 => args[0].clone(),
        _ => p.clone(),
    };
    match (q, p) {
        (Pattern::Var(x), _) => each(x.clone(), whole(p)),
        (Pattern::TypeBind { name, value }, _) => {
            each(name.clone(), whole(p));
            same_places(value, p, each);
        }
        (Pattern::As { left, right }, _) => {
            same_places(left, p, each);
            same_places(right, p, each);
        }
        (Pattern::Schema { .. } | Pattern::Constr { typed: true, .. }, _) => same_places(&typed(q), &typed(p), each),
        (_, Pattern::As { left, right }) => {
            // (Each name of q is where one side has it.)
            let mut found: Vec<(Rc<str>, Option<Rc<str>>)> = vec![];
            for side in [left, right] {
                same_places(q, side, &mut |x, n| match found.iter_mut().find(|(y, _)| *y == x) {
                    Some((_, m)) => *m = m.take().or(n),
                    None => found.push((x, n)),
                });
            }
            found.into_iter().for_each(|(x, n)| each(x, n));
        }
        (Pattern::List(qs), Pattern::List(ps)) => qs.iter().zip(ps).for_each(|(q, p)| same_places(q, p, each)),
        (Pattern::Constr { args: qs, .. }, Pattern::Constr { args: ps, .. }) => qs.iter().zip(ps).for_each(|(q, p)| same_places(q, p, each)),
        (Pattern::Cons { head, tail, .. }, Pattern::Cons { head: h, tail: t, .. }) => {
            same_places(head, h, each);
            same_places(tail, t, each);
        }
        (Pattern::Cons { head, tail, .. }, Pattern::List(ps)) if !ps.is_empty() => {
            same_places(head, &ps[0], each);
            same_places(tail, &Pattern::List(ps[1..].to_vec()), each);
        }
        (Pattern::RecPat(qs), Pattern::RecPat(ps)) => qs.iter().for_each(|(k, x)| each(x.clone(), ps.iter().find(|(o, _)| o == k).map(|(_, n)| n.clone()))),
        _ => pattern_names(q).into_iter().for_each(|x| each(x, None)),
    }
}
fn renamed(n: &Rc<str>, names: &mut HashMap<Rc<str>, Rc<str>>, count: &mut usize) -> Rc<str> {
    let m: Rc<str> = format!("#{}", count).into();
    *count += 1;
    names.insert(n.clone(), m.clone());
    m
}
// A pattern with the names it binds renamed in order (see canonical_code).
fn canonical_pattern(p: &Pattern, names: &mut HashMap<Rc<str>, Rc<str>>, count: &mut usize, is_lambda: &dyn Fn(&str) -> bool) -> Pattern {
    let each = |q: &Pattern, names: &mut HashMap<Rc<str>, Rc<str>>, count: &mut usize| canonical_pattern(q, names, count, is_lambda);
    match p {
        Pattern::Var(n) => Pattern::Var(names.get(n).cloned().unwrap_or_else(|| renamed(n, names, count))),
        Pattern::As { left, right } => {
            let left = Box::new(each(left, names, count));
            Pattern::As { left, right: Box::new(each(right, names, count)) }
        }
        Pattern::Schema { type_, value, written_first } => {
            let type_ = canonical_code(type_, names, count, is_lambda);
            Pattern::Schema { type_, value: Box::new(each(value, names, count)), written_first: *written_first }
        }
        Pattern::List(v) => Pattern::List(v.iter().map(|q| each(q, names, count)).collect()),
        Pattern::Cons { head, tail, op } => {
            let head = Box::new(each(head, names, count));
            Pattern::Cons { head, tail: Box::new(each(tail, names, count)), op: op.clone() }
        }
        Pattern::TypeBind { name, value } => {
            let value = Box::new(each(value, names, count));
            Pattern::TypeBind { name: renamed(name, names, count), value }
        }
        Pattern::Constr { tag, args, typed, head } => Pattern::Constr { tag: tag.clone(), args: args.iter().map(|q| each(q, names, count)).collect(), typed: *typed, head: *head },
        Pattern::RecPat(v) => Pattern::RecPat(v.iter().map(|(k, b)| (k.clone(), renamed(b, names, count))).collect()),
        Pattern::Guarded { value, guard } => {
            let value = Box::new(each(value, names, count));
            Pattern::Guarded { value, guard: canonical_code(guard, names, count, is_lambda) }
        }
        other => other.clone(),
    }
}

// A type value's fields, to make a changed copy.
fn clone_type(t: &TypeV) -> TypeV {
    TypeV { name: t.name.clone(), arguments: t.arguments.clone(), family: t.family.clone(), choices: t.choices.clone(), refine: t.refine.clone(), counts: t.counts, description: t.description.clone(), read: t.read }
}

// A new value holding what v holds, so it can be told apart from v.
fn shallow_copy(v: &V) -> V {
    Rc::new(match &**v {
        Value::Type(t) => Value::Type(t.clone()),
        Value::Record(f) => Value::Record(f.clone()),
        Value::Cons(h, t) => Value::Cons(h.clone(), t.clone()),
        Value::Nil => Value::Nil,
        Value::Variant { tag, fields, family } => Value::Variant { tag: tag.clone(), fields: fields.clone(), family: family.clone() },
        Value::Map(p) => Value::Map(p.clone()),
        _ => return v.clone(),
    })
}

// An applied type's head (Vect 2 Int is a List).
fn applied_to(t: &V) -> Option<V> {
    match &**t {
        Value::Type(u) if u.counts.is_some() => Some(type_named("List")),
        Value::Type(u) if !u.arguments.is_empty() => Some(Rc::new(Value::Type(Rc::new(TypeV { arguments: vec![], ..clone_type(u) })))),
        _ => None,
    }
}
// How many type parameters a type still takes: Option 1, Option Int none,
// HashMap and a family of lists (Vect n a) 2, List and IO 1.
pub fn type_arity(t: &TypeV) -> usize {
    let takes = match &t.family {
        Some(f) => f.def.parameters.len(),
        None if t.counts.is_some() || &*t.name == "HashMap" => 2,
        None if matches!(&*t.name, "List" | "IO") => 1,
        None => 0,
    };
    takes.saturating_sub(t.arguments.len())
}

// What a name in a declaration's alternatives is bound to (see alternative).
#[derive(PartialEq, Clone, Copy)]
enum Alternative {
    New,
    Declared,
    Constructor,
    Type,
}

// The natives a pattern takes apart, as it does a declared constructor's
// value: a natural (S k), a function or type (Lambda, Union, Refine), a
// list (::).
const TAKEN_APART: [&str; 5] = ["intrinsics.successor", "intrinsics.lambda", "intrinsics.union", "intrinsics.refine", "intrinsics.cons"];

// Nothing named the type an undecided value should have.
fn ambiguous(p: &Pending) -> crate::error::Error {
    match p {
        Pending::Bind(..) => runtime("ambiguous: nothing decides which monad this is").hint("name it, as in `({ ... } : Option Int)` or `({ ... } : IO [])`"),
        Pending::Return(_) | Pending::Throw(_) | Pending::Call(..) => {
            let (name, ty): (&str, _) = match p {
                Pending::Return(_) => ("return", "Option Int"),
                Pending::Call(cf, ..) => (&cf.name, "Int"),
                _ => ("throw", "Option Int"),
            };
            runtime(format!("ambiguous: nothing decides which {name}")).hint(format!("name the type it should have, as in `({name} ... : {ty})`"))
        }
    }
}

// What a dot on a list is told.
const LIST_FIELDS: &str = "a list's items are its positions (xs 0); apply each function to its value with zipWith ($) fs xs";

// The lowercase name heading a type expression applied to arguments (t x,
// t1 1), if it is one.
fn free_head(t: &E) -> Option<Rc<str>> {
    let mut head = parser::bare_type(t);
    while let Expr::App { f, .. } = &*head.clone() {
        head = f.clone();
    }
    match &*head {
        Expr::Var(n) if lower(n) => Some(n.clone()),
        _ => None,
    }
}
// An expression written where a pattern goes: a name, a literal.
fn expr_pattern(e: &E) -> Option<Pattern> {
    Some(match &**e {
        Expr::Var(n) if &**n == "_" => Pattern::Wildcard,
        Expr::Var(n) if lower(n) => Pattern::Var(n.clone()),
        Expr::Var(n) => Pattern::Constr { tag: n.clone(), args: vec![], typed: false, head: false },
        Expr::Int(k) => Pattern::Int(k.clone()),
        Expr::Placeholder => Pattern::Wildcard,
        _ => return None,
    })
}

// A path made absolute and normal, its . and .. read (as an error names a
// file it looked for).
fn absolute_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let whole = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(path) };
    let mut out = std::path::PathBuf::new();
    for c in whole.components() {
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
// Whether a body is fail message, written there: what it gives is its
// failure.
fn fails_directly(body: &E) -> bool {
    match &**body {
        Expr::Block { stmts, style: '(' } if stmts.len() == 1 => fails_directly(&stmts[0]),
        Expr::App { f, .. } => matches!(&**f, Expr::Var(n) if &**n == "fail"),
        _ => false,
    }
}
// Set where an evaluation is to stop (the REPL's Ctrl+C): the next step
// fails with "interrupted".
pub static INTERRUPTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// What a static run keeps (see check).
#[derive(Default)]
struct Checking {
    // What the run wrote in each cell, beside the cell (held, so its address
    // stays its own).
    cells: FastMap<usize, (V, V)>,
    // Probing a function the run did not call: a cell it did not write
    // holds what it will when the function runs, not known now.
    probing: bool,
    unknown: bool,
    // The functions the run called, by their clauses' (or body's) address.
    called: FastSet<usize>,
    // The functions given a function's type and not yet run for it, each by
    // its code with what it takes (see probe_contract); and the code of all.
    contracts: Vec<(usize, V, V)>,
    contracted: FastSet<usize>,
    // The values that crossed a Dynamic boundary, by address.
    dynamic: FastMap<usize, std::rc::Weak<Value>>,
    // A choice the run cannot decide (a condition or a pattern on what it
    // cannot know) is taken each way it may go, a statement run once for
    // each path: the alternative to take at each choice, in order, and the
    // choices this path met (the one taken, and how many it had).
    plan: Vec<usize>,
    path: Vec<Choice>,
    // What the paths read together, and as what (see together).
    together: together::Together,
    // Which pattern of the program's a value is being matched with.
    pattern: usize,
    // How many paths took each way of each choice, by where it is written and
    // by what it is given there.
    tried: FastMap<(usize, usize), usize>,
    // Type variables (a parameter of a function probed, ?0 ?1 ...): the
    // type each turned out to be, once a use decides it.
    vars: Vec<Option<V>>,
    // Each binding of a variable with what it held before, so a case tried
    // and refused is undone to a mark instead of the variables copied.
    trail: Vec<(usize, Option<V>)>,
    // A variable that is one of several types, the call it reaches deciding
    // which (v * 100 for an open v: a number or a list).
    allowed: FastMap<usize, Vec<V>>,
    // Matching the parameters of a function of one clause, whose typed
    // patterns choose nothing: they decide what a variable is.
    constraining: bool,
    // What this path has learned about values only the run knows: a term
    // and the truth it took (null xs taken as False).
    facts: Vec<(Rc<typed::Term>, bool)>,
    // Whether an argument's type is being worked out.
    typing: bool,
    // The constructor this path takes each value of a declared type as.
    constructed: Vec<(Rc<typed::Term>, V, Option<usize>)>,
    // The member this path takes each value of a union as.
    members: Vec<(Rc<typed::Term>, V, Option<usize>)>,
    // The types of the applications of values only the run knows, by term.
    applied: Vec<(Rc<typed::Term>, V)>,
    // The terms of the parameters of the function probed: what it needs of
    // them is its calls' to show, each with its own values.
    parameters: Vec<Rc<typed::Term>>,
    // Those no type is written for.
    open: Vec<Rc<typed::Term>>,
    // The whole numbers this path met, by term, and what their types hold.
    whole: FastMap<usize, (Rc<typed::Term>, typed::Range)>,
    // The calls this path has made given values only the run knows: the
    // function, the types and arguments it was given, and the value it gave
    // (typed::repeated_call).
    entered: typed::Calls,
    // Reading a list through, the calls that gave the part of it read so far
    // (see force_spine).
    spine: Option<Vec<typed::Made>>,
    // Looking at a value apart (see look): the calls it makes are not the
    // program's, so none is recorded.
    looking: bool,
    // Inside one of the checker's own small budgets (see with_steps): what
    // runs out there is only unknown.
    bounded: usize,
    // Whether this statement's path has spent the check's budget once: the
    // value it was computing became one of a type of its own, the rest given
    // an allowance to go on with it in place.
    spent: bool,
    // The budget this statement's path started with: a value whose computing
    // took most of it is the one that spent it.
    statement_budget: u64,
    // How many statements deep the static run is: a statement of the
    // program it checks (not one of a module it imports) has the budget
    // anew.
    statements: usize,
    // The bindings nothing read that this path has checked apart, by their
    // code (typed::check_unforced).
    unforced: FastSet<usize>,
    // The values computed since the path's first choice, and their code where
    // they do not hold it.
    chosen: Vec<Computed>,
    // The scopes of the inputs run before this one, and what the check
    // computed of their values: the run after it computes them itself.
    earlier: FastSet<*const Scope>,
    held: Vec<Computed>,
    // The operands compared whose types are shown to agree (typed::one_type),
    // by their code.
    agreeing: FastSet<(usize, usize)>,
    // The actions run, by where they are.
    ran: FastSet<usize>,
    // The unions values were ascribed (x : Int | String = 1), by the value,
    // whose own type tells less.
    unions: FastMap<usize, (std::rc::Weak<Value>, V)>,
    // How much of the input this path has read (see input).
    stdin_read: usize,
    // Whether a function given to a native is being applied to learn the
    // type it returns (see typed::function_result).
    applying: bool,
    // The budgets the checker's own small ones were taken from (with_steps),
    // the statement's first.
    outer: Vec<Option<u64>>,
    // The values marked Dynamic the static run did not compute, by their
    // terms, each with its computation, for the names [..] reads of it.
    skipped: FastMap<usize, V>,
}
impl Checking {
    fn times(&self, site: usize, way: usize) -> usize {
        self.tried.get(&(site, way)).copied().unwrap_or(0)
    }
}
// A choice a path met: which, the way it took, and how many it had.
#[derive(Clone, Copy)]
struct Choice {
    code: usize,
    site: usize,
    // What is chosen: the term decided, or the site and how many times the
    // path met it before.
    at: (usize, usize),
    // How many facts the path knew when it was made.
    facts: usize,
    chosen: usize,
    count: usize,
}
// (A failed deferred value fails again where it is read.)
fn failed_thunk(error: &Error) -> Thunk {
    let again = error.clone();
    Thunk::Deferred(Box::new(move |_| Err(again)))
}
// What a loop of calls in tail position leaves to do with its value: the last
// expression it came to run, in its scope, and the types it is to be given
// (each with the ascription writing it), the last first.
#[derive(Default)]
struct Tail {
    last: Option<(E, Env)>,
    results: Vec<(V, E)>,
}
// Whether a static run spent its budget, which fails until the value being
// computed takes it (see force).
// (Where the budget ran out is no condition to take both ways: the value
// whose computation spent it is the one the run alone knows.)
fn spent(e: &Error) -> bool {
    e.fault == Fault::Spent
}
// The steps of the check's budget an action takes.
const ACTION_STEPS: u64 = 100;
// A value already computed, through the thunks that were (None for one still to
// compute, and for a C function, which is called where it is read).
#[inline]
fn already(v: &V) -> Option<V> {
    match &**v {
        Value::Thunk(cell, _) => match &*cell.borrow() {
            Thunk::Done(x) => already_done(x),
            _ => None,
        },
        Value::Native(Native { kind: NativeKind::Foreign(_), arity: 0 }, _) => None,
        _ => Some(v.clone()),
    }
}
fn already_done(v: &V) -> Option<V> {
    let mut v = v.clone();
    loop {
        let next = match &*v {
            Value::Thunk(cell, _) => match &*cell.borrow() {
                Thunk::Done(x) => x.clone(),
                _ => return None,
            },
            Value::Native(Native { kind: NativeKind::Foreign(_), arity: 0 }, _) => return None,
            _ => return Some(v),
        };
        v = next;
    }
}
// Whether a computed value is of a built-in type as it is, which has nothing to
// convert: 5 of Int, 'a' of Char.
fn plainly(t: &Value, x: &Value) -> bool {
    let Value::Type(u) = t else { return false };
    if u.family.is_some() || u.read || u.refine.is_some() || !u.arguments.is_empty() || !u.choices.is_empty() {
        return false;
    }
    match x {
        Value::Num(Numeric::Int(_), None) => &*u.name == "Int",
        Value::Num(Numeric::Float(_), None) => &*u.name == "Float",
        Value::Bool(_) => &*u.name == "Bool",
        Value::Char(_) => &*u.name == "Char",
        _ => false,
    }
}
// What a native operator makes of two whole numbers, where that is one of
// machine size (None where it is not, or fails); None for an operator that may
// not read both its operands.
fn whole(name: &str) -> Option<fn(i64, i64) -> Option<V>> {
    Some(match name {
        "intrinsics.add" => |x, y| x.checked_add(y).map(int),
        "intrinsics.sub" => |x, y| x.checked_sub(y).map(int),
        "intrinsics.mul" => |x, y| x.checked_mul(y).map(int),
        "intrinsics.mod" => |x, y| x.checked_rem(y).map(int),
        "intrinsics.eq" => |x, y| Some(boolean(x == y)),
        "intrinsics.ne" => |x, y| Some(boolean(x != y)),
        "intrinsics.lt" => |x, y| Some(boolean(x < y)),
        "intrinsics.gt" => |x, y| Some(boolean(x > y)),
        "intrinsics.le" => |x, y| Some(boolean(x <= y)),
        "intrinsics.ge" => |x, y| Some(boolean(x >= y)),
        _ => return None,
    })
}
// How far a static run goes in each statement before what it computes is
// left to the run (--check-budget=N; u64::MAX, from none, for no limit).
pub static CHECK_BUDGET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(2_000_000);
fn check_steps() -> Option<u64> {
    let n = CHECK_BUDGET.load(std::sync::atomic::Ordering::Relaxed);
    (n != u64::MAX).then_some(n)
}
// Whether a type's constructors are all names alone, with no fields and no
// type or value of their own.
fn names_alone(def: &DataDef) -> bool {
    def.parameters.is_empty() && def.variants.iter().all(|v| v.arity == 0 && v.result.is_none() && v.logic.is_none())
}
// Several such names are an enumeration, each with its position; one is a
// symbol (x = _), which stands for itself.
fn enumeration(def: &DataDef) -> bool {
    def.variants.len() > 1 && names_alone(def)
}
fn symbol(def: &DataDef) -> bool {
    def.variants.len() == 1 && names_alone(def)
}
// Whether a type is a variable (a) or _, which take any value as it is.
fn takes_any(t: &Value) -> bool {
    matches!(t, Value::Type(u) if u.family.is_none() && u.arguments.is_empty() && (lower(&u.name) || &*u.name == "_"))
}
const PROBE_STEPS: u64 = 100_000;
fn interrupted() -> Error {
    runtime("interrupted").of(Fault::Interrupted).of_run()
}
fn incomparable(a: &str, b: &str) -> Error {
    runtime(format!("cannot compare {a} and {b}")).of(Fault::Incomparable)
}
// How far a typed parameter's argument is read.
const SETTLE_STEPS: u64 = 1000;
// How many times a path meets one choice (a loop's), and how many paths a
// statement runs once each way of each choice is taken.
const CHOICES: usize = 16;
const PATHS: usize = 32;
// How many more it runs for each use of a choice and what is read together,
// and the steps they take.
const MORE: usize = 128;
const MORE_STEPS: u64 = 30_000;

// The definition a name is defined directly inside, and whether as a record's
// field: code in f = { code = [1]; ... }, size in config = [size = 3].
fn defined_inside(statements: &[TopLevel], name: &str) -> Option<(Rc<str>, bool)> {
    statements.iter().find_map(|s| {
        let TopLevel::Def { name: owner, clauses } = s else { return None };
        clauses.iter().find_map(|c| {
            let (items, field) = match &*c.body {
                Expr::Block { stmts, .. } => (stmts, false),
                Expr::Record { items: Some(items), .. } => (items, true),
                _ => return None,
            };
            let defines = items.iter().any(|x| match &**x {
                Expr::StmDef { name: n, .. } => **n == *name,
                Expr::PatDef { pattern, .. } => pattern_names(pattern).iter().any(|n| **n == *name),
                _ => false,
            });
            defines.then(|| (owner.clone(), field))
        })
    })
}
// The first name a program reads that nothing binds, or constructor a
// pattern names that nothing declares, as the checker reports it. A
// scope's definitions are in scope for all of it; a block that opens a
// record ([..] = r) may bind any name, so its names are not judged.
fn unbound_in(statements: &[TopLevel], env: &Env, e: &mut Engine) -> Option<Error> {
    let mut bound: Vec<Rc<str>> = vec![];
    for s in statements {
        let found = match s {
            // (An item set in a list, code 1 = x * 3, is code run in the
            // list: open, as its items are.)
            TopLevel::Def { name, clauses } if sets_item(name, clauses, env, e) => None,
            TopLevel::Def { clauses, .. } => clauses.iter().find_map(|c| unbound_clause(c, &mut bound, env, e)),
            TopLevel::PatDef { pattern, value, .. } => unknown_constructor(pattern, &bound, env, e).or_else(|| unbound_expr(value, &mut bound, env, e)),
            TopLevel::Expr(x) => match is_use(x) {
                Some(opened) => unbound_expr(opened, &mut bound, env, e),
                None => unbound_expr(x, &mut bound, env, e),
            },
            TopLevel::Type(def) => unbound_fields(def, &mut bound, env, e),
        };
        if found.is_some() {
            return found;
        }
    }
    None
}
// A declaration's fields name types: its parameters, or names bound.
// (A variant with a result, VCons a (Vec k a) -> Vec (S k) a, binds the
// indices it names.)
fn unbound_fields(def: &DataDef, bound: &mut Vec<Rc<str>>, env: &Env, e: &mut Engine) -> Option<Error> {
    let at = bound.len();
    bound.extend(def.parameters.iter().cloned());
    bound.push(def.name.clone());
    let found = def.variants.iter().filter(|v| v.result.is_none() && v.logic.is_none()).find_map(|v| v.fields.iter().find_map(|f| unbound_expr(f, bound, env, e)));
    bound.truncate(at);
    found
}
fn known_name(n: &str, bound: &[Rc<str>], env: &Env) -> bool {
    n == "_" || bound.iter().any(|b| &**b == n) || env.get(n).is_some()
}
fn unbound_clause(c: &Clause, bound: &mut Vec<Rc<str>>, env: &Env, e: &mut Engine) -> Option<Error> {
    for p in &c.params {
        if let Some(m) = unknown_constructor(p, bound, env, e) {
            return Some(m);
        }
    }
    let at = bound.len();
    for p in &c.params {
        bound.extend(pattern_names(p));
        bound.extend(free_heads(p));
    }
    let found = c.guard.as_ref().and_then(|g| unbound_expr(g, bound, env, e)).or_else(|| unbound_expr(&c.body, bound, env, e));
    bound.truncate(at);
    found
}
// The names a pattern binds for types: a's in (a x), and a free name heading
// it binds a type's head (t1 in t1 1 t2, which takes Vect 1 Int apart), and one in a
// typed pattern's type captures the value's (elementType in ([item] :
// [elementType])).
fn free_heads(p: &Pattern) -> Vec<Rc<str>> {
    match p {
        Pattern::Constr { tag, args, head, .. } => {
            let mut out: Vec<Rc<str>> = if *head && lower(tag) { vec![tag.clone()] } else { vec![] };
            out.extend(args.iter().flat_map(free_heads));
            out
        }
        Pattern::List(v) => v.iter().flat_map(free_heads).collect(),
        Pattern::Cons { head, tail, .. } => [free_heads(head), free_heads(tail)].concat(),
        Pattern::As { left, right } => [free_heads(left), free_heads(right)].concat(),
        Pattern::Schema { type_, value, .. } => {
            let mut out = vec![];
            free_names(type_, &mut out);
            out.retain(|n| lower(n));
            out.extend(free_heads(value));
            out
        }
        Pattern::TypeBind { name, value } => {
            let mut out = if lower(name) { vec![name.clone()] } else { vec![] };
            out.extend(free_heads(value));
            out
        }
        Pattern::Guarded { value, .. } => free_heads(value),
        _ => vec![],
    }
}
// The name in scope (of those that count) a misspelled one is nearest to.
fn near(name: &str, env: &Env, counts: fn(&str) -> bool) -> Option<String> {
    let mut names = vec![];
    let mut s = Some(env.clone());
    while let Some(sc) = s {
        names.extend(sc.vars.borrow().keys().filter(|k| counts(k)).map(|k| k.to_string()));
        s = sc.parent.clone();
    }
    crate::error::did_you_mean(name, &names).map(|n| format!("did you mean '{n}'?"))
}
fn unknown_constructor(p: &Pattern, bound: &[Rc<str>], env: &Env, e: &mut Engine) -> Option<Error> {
    match p {
        Pattern::Constr { tag, args, typed, head: false } => {
            if !known_name(tag, bound, env) {
                let e = mistyped(format!("unknown constructor '{tag}' in a pattern")).named(tag.clone());
                return Some(e.hint(near(tag, env, upper).unwrap_or_else(|| format!("declare a type with `{tag}` first"))));
            }
            // (A name is written with the arguments it takes everywhere.)
            if !typed && !bound.contains(tag) {
                if let Some(Ok(made)) = env.get(tag).map(|b| e.force(&b)) {
                    if let Value::Native(Native { kind: NativeKind::Constructor { family: Some(f), tag, .. }, .. }, applied) = &*made {
                        let takes = f.def.variants.iter().find(|v| v.tag == *tag).map(|v| v.arity).filter(|_| applied.is_empty());
                        if let Some(n) = takes.filter(|n| *n != args.len()) {
                            let fields: String = ["x", "y", "z"].iter().cycle().take(n).map(|x| format!(" {x}")).collect();
                            return Some(runtime(format!("'{tag}' in a pattern takes {n} field{}", if n == 1 { "" } else { "s" })).hint(if n == 0 { format!("write {tag}") } else { format!("write ({tag}{fields})") }));
                        }
                    }
                }
            }
            args.iter().find_map(|a| unknown_constructor(a, bound, env, e))
        }
        Pattern::Constr { args, .. } => args.iter().find_map(|a| unknown_constructor(a, bound, env, e)),
        Pattern::List(ps) => ps.iter().find_map(|a| unknown_constructor(a, bound, env, e)),
        Pattern::Cons { head, tail, op } => {
            if let Some(op) = op.as_ref().filter(|op| !bound.contains(op)) {
                let made = env.get(op).map(|b| e.force(&b));
                if !matches!(made.as_ref().map(|m| m.as_deref()), Some(Ok(Value::Native(Native { kind: NativeKind::Constructor { .. }, .. }, _)) | Err(_))) {
                    return Some(runtime(format!("'{op}' is not a constructor, so it cannot take a value apart")));
                }
            }
            unknown_constructor(head, bound, env, e).or_else(|| unknown_constructor(tail, bound, env, e))
        }
        Pattern::As { left, right } => unknown_constructor(left, bound, env, e).or_else(|| unknown_constructor(right, bound, env, e)),
        Pattern::Schema { value, .. } | Pattern::TypeBind { value, .. } => unknown_constructor(value, bound, env, e),
        Pattern::Guarded { value, .. } => unknown_constructor(value, bound, env, e),
        _ => None,
    }
}
// The statements of a block, a record written as items or a list of code:
// each name one binds is in scope for all of them.
fn unbound_block(stmts: &[E], bound: &mut Vec<Rc<str>>, env: &Env, e: &mut Engine) -> Option<Error> {
    if stmts.iter().any(|s| is_use(s).is_some()) {
        return None;
    }
    let at = bound.len();
    for s in stmts {
        match &**s {
            // (Some v = Some 3 takes a value apart, binding v.)
            Expr::StmDef { name, clauses, .. } => {
                bound.push(name.clone());
                if upper(name) {
                    bound.extend(clauses.iter().flat_map(|c| c.params.iter().flat_map(pattern_names)));
                }
            }
            Expr::PatDef { pattern, .. } => bound.extend(pattern_names(pattern)),
            Expr::TypeDef(def) => {
                bound.push(def.name.clone());
                bound.extend(def.variants.iter().map(|v| v.tag.clone()));
            }
            _ => {}
        }
    }
    let mut found = None;
    let mut values: HashSet<Rc<str>> = HashSet::new();
    for s in stmts {
        found = match &**s {
            // (A block's own list, as a program's: only a run knows what the
            // name is of, so one bound to a value is taken for a list.)
            Expr::StmDef { name, clauses, .. } if clauses[0].params.is_empty() => {
                values.insert(name.clone());
                clauses.iter().find_map(|c| unbound_clause(c, bound, env, e))
            }
            Expr::StmDef { name, .. } if values.contains(name) => None,
            Expr::StmDef { clauses, .. } => clauses.iter().find_map(|c| unbound_clause(c, bound, env, e)),
            Expr::PatDef { pattern, value, update, .. } => unknown_constructor(pattern, bound, env, e)
                .or_else(|| unbound_expr(value, bound, env, e))
                .or_else(|| update.as_ref().and_then(|u| unbound_expr(&u.value, bound, env, e))),
            Expr::TypeDef(_) => None,
            _ => unbound_expr(s, bound, env, e),
        };
        if found.is_some() {
            break;
        }
    }
    bound.truncate(at);
    found
}
// Whether a definition sets an item of a list bound before it.
fn sets_item(name: &str, clauses: &[Clause], env: &Env, e: &mut Engine) -> bool {
    !clauses[0].params.is_empty() && env.get(name).and_then(|v| e.force(&v).ok()).is_some_and(|v| matches!(&*v, Value::Cons(..) | Value::Nil))
}
// Whether an argument is a cell's head written as code (n + 1 :: [] is
// [n + 1]).
fn cell_item(f: &E, a: &E, bound: &[Rc<str>], env: &Env, e: &mut Engine) -> bool {
    !matches!(&**a, Expr::Var(_)) && names_native(f, "intrinsics.cons", bound, env, e)
}
// Whether an argument is a record written after what it is joined to, whose
// names it may read (r ++ [x = a + 1]): open code, as a list's items are.
fn joined_record(f: &E, a: &E, bound: &[Rc<str>], env: &Env, e: &mut Engine) -> bool {
    matches!(&*bare_block(a), Expr::Record { .. }) && names_native(f, "intrinsics.append", bound, env, e)
}
// Whether an expression is a name for a native, whatever the name.
fn names_native(f: &E, native: &str, bound: &[Rc<str>], env: &Env, e: &mut Engine) -> bool {
    let Expr::Var(n) = &**f else { return false };
    !bound.contains(n) && env.get(n).and_then(|v| e.force(&v).ok()).is_some_and(|v| matches!(&*v, Value::Native(Native { kind: NativeKind::Named(n), .. }, a) if a.is_empty() && &**n == native))
}
fn unbound_expr(x: &E, bound: &mut Vec<Rc<str>>, env: &Env, e: &mut Engine) -> Option<Error> {
    match &**x {
        Expr::Var(n) => (!known_name(n, bound, env)).then(|| placed(crate::error::unbound(n), x)),
        // (A type's names may be its variables: only the value is read, and
        // not one ascribed Dynamic, whose names the run meets if it reads
        // them.)
        Expr::App { f, a, ascribed: true, .. } => {
            let dynamic = match &**f {
                Expr::Var(n) => env.get(n).and_then(|t| e.force(&t).ok()).is_some_and(|t| matches!(&*t, Value::Type(u) if &*u.name == "Dynamic" && u.family.is_none())),
                _ => false,
            };
            if dynamic { None } else { unbound_expr(a, bound, env, e) }
        }
        Expr::App { types: true, .. } => None,
        // (v.x's key is no name.)
        Expr::App { f, field: true, .. } => unbound_expr(f, bound, env, e),
        Expr::Binop { op, l, r, .. } if cell_item(&var(op), l, bound, env, e) => unbound_expr(r, bound, env, e),
        Expr::App { f, a, .. } if cell_item(f, a, bound, env, e) => None,
        Expr::Binop { op, l, r, .. } if joined_record(&var(op), r, bound, env, e) => unbound_expr(l, bound, env, e),
        Expr::App { f, a, .. } if matches!(&**f, Expr::App { f: g, .. } if joined_record(g, a, bound, env, e)) => unbound_expr(f, bound, env, e),
        // (Code written as an argument binds names for the arguments after
        // it, as for code joined after it: for [i = 0, i < 3, i = i + 1]
        // (emit i).)
        Expr::App { f, a, .. } => {
            if let Some(found) = unbound_expr(f, bound, env, e) {
                return Some(found);
            }
            let at = bound.len();
            let mut head = f;
            while let Expr::App { f: g, a: earlier, .. } = &**head {
                if let Expr::List { v, types: false } = &**earlier {
                    for item in v {
                        match &**item {
                            Expr::StmDef { name, .. } => bound.push(name.clone()),
                            Expr::PatDef { pattern, .. } => bound.extend(pattern_names(pattern)),
                            _ => {}
                        }
                    }
                }
                head = g;
            }
            let found = unbound_expr(a, bound, env, e);
            bound.truncate(at);
            found
        }
        Expr::Lambda { params, body } => {
            let at = bound.len();
            bound.extend(params.iter().cloned());
            let found = unbound_expr(body, bound, env, e);
            bound.truncate(at);
            found
        }
        Expr::PatternLambda { params, body, guard } => unbound_clause(&Clause { params: params.clone(), body: body.clone(), guard: guard.clone() }, bound, env, e),
        Expr::Block { stmts, .. } => unbound_block(stmts, bound, env, e),
        Expr::Record { items: Some(items), .. } => unbound_block(items, bound, env, e),
        Expr::Record { v, items: None, .. } => {
            let at = bound.len();
            let mut found = None;
            for (k, value) in v {
                if &**k == "_" {
                    return None;
                }
                found = unbound_expr(value, bound, env, e);
                if found.is_some() {
                    break;
                }
                bound.push(k.clone());
            }
            bound.truncate(at);
            found
        }
        // (A list's items are open code: they may read a name bound nowhere
        // where they are written, which code joined before them completes;
        // where the run needs such an item's value it reads its names. The
        // constructors its alternatives take are declared, or none are.)
        Expr::List { v, .. } => {
            let at = bound.len();
            for item in v {
                match &**item {
                    Expr::StmDef { name, .. } => bound.push(name.clone()),
                    Expr::TypeDef(def) => bound.extend(def.variants.iter().map(|v| v.tag.clone()).chain([def.name.clone()])),
                    _ => {}
                }
            }
            let found = v.iter().find_map(|item| match &**item {
                Expr::PatternLambda { params, .. } => params.iter().find_map(|p| unknown_constructor(p, bound, env, e)),
                _ => None,
            });
            bound.truncate(at);
            found
        }
        // (A dot's keys are no names the program must bind: r.x reads x where
        // it is bound and is the key "x" else; r.{...} reads r's fields.)
        Expr::RecordAccess { rec, .. } | Expr::Pluck { rec, .. } => unbound_expr(rec, bound, env, e),
        Expr::StmDef { clauses, .. } => clauses.iter().find_map(|c| unbound_clause(c, bound, env, e)),
        Expr::TypeDef(_) => None,
        _ => crate::ast::children(x).iter().find_map(|c| unbound_expr(c, bound, env, e)),
    }
}
// What a static run reports where a condition it needed could not be decided.
// What only the run knows, of no type the static run knows either: a
// failure that met a value of a known type while computing another.
fn untyped(mut error: Error) -> Error {
    error.typed = None;
    error.term = None;
    error
}
// A failure with no place of its own (fail "x", head [], a value a pattern
// refuses) is where the expression the program wrote that ran it is.
fn placed(mut error: Error, e: &E) -> Error {
    if error.pos.is_none() && matches!(error.kind, Kind::Runtime | Kind::Type) {
        if let Some((start, end, src)) = crate::ast::location(e).filter(|(_, _, s)| !s.library) {
            error.pos = Some(start);
            error.len = Some(end - start);
            error.src = Some(src);
        }
    }
    error
}
// A value computed, and the code it is computed from again (None where the
// value keeps it).
type Computed = (std::rc::Weak<Value>, Option<(E, Env)>);
// Values as they were before they were computed.
fn uncomputed(values: Vec<Computed>) {
    for (v, code) in values {
        let Some(v) = v.upgrade() else { continue };
        if let Value::Thunk(cell, written) = &*v {
            if let Some((e, env)) = code.or_else(|| written.as_ref().and_then(|w| Some((w.expr.clone(), w.env()?)))) {
                *cell.borrow_mut() = Thunk::Pending(e, env);
            }
        }
    }
}

// What a value is, said in a message: a number of any kind is a number.
fn value_noun(v: &Value) -> &'static str {
    match v {
        Value::Num(..) => "number",
        _ => show::kind_name(v),
    }
}
// The run as a translation asks of it, in a function's scope.
struct EngineHost<'a> {
    engine: &'a mut Engine,
    env: Env,
}
impl crate::sk::Host for EngineHost<'_> {
    fn runs(&self) -> bool {
        true
    }
    fn binds(&mut self, p: &Pattern, before: &[Rc<str>]) -> Vec<Rc<str>> {
        // (It binds its names and the type variables it introduces, not those
        // bound before it: n in copy n (values : Ints n).)
        let mut names: Vec<Rc<str>> = pattern_names(p).into_iter().filter(|n| !before.contains(n)).collect();
        names.dedup();
        fn types(p: &Pattern, out: &mut Vec<Rc<str>>) {
            match p {
                Pattern::Schema { type_, value, .. } => {
                    type_variables(type_, true, out);
                    types(value, out);
                }
                Pattern::As { left, right } => {
                    types(left, out);
                    types(right, out);
                }
                Pattern::List(v) => v.iter().for_each(|q| types(q, out)),
                Pattern::Cons { head, tail, .. } => {
                    types(head, out);
                    types(tail, out);
                }
                // (The head of f x is what is taken apart: t1 1 t2.)
                Pattern::Constr { tag, args, head, .. } => {
                    if *head {
                        out.push(tag.clone());
                    }
                    args.iter().for_each(|q| types(q, out));
                }
                Pattern::Guarded { value, .. } | Pattern::TypeBind { value, .. } => types(value, out),
                _ => {}
            }
        }
        let mut free = vec![];
        types(p, &mut free);
        for n in free {
            if !before.contains(&n) && self.env.get(&n).is_none() && !names.contains(&n) {
                names.push(n);
            }
        }
        names
    }
    fn written_match(&mut self, e: &E) -> Option<(E, Vec<Clause>)> {
        let Expr::App { f, a: alternatives, .. } = &**e else { return None };
        let Expr::App { f: op, a: value, .. } = &**f else { return None };
        let Expr::Var(name) = &**op else { return None };
        let Expr::List { v, .. } = &**alternatives else { return None };
        if v.is_empty() {
            return None;
        }
        let bound = self.env.get(name)?;
        let builtin = matches!(&*self.engine.force(&bound).ok()?, Value::Native(Native { kind: NativeKind::Named(n), .. }, a) if &**n == "intrinsics.match" && a.is_empty());
        if !builtin || !self.engine.prelude_cons(&self.env).ok()? {
            return None;
        }
        let mut clauses = vec![];
        for x in v {
            clauses.push(match &**x {
                Expr::PatternLambda { params, body, guard } if params.len() == 1 => Clause { params: params.clone(), body: body.clone(), guard: guard.clone() },
                Expr::Lambda { params, body } if params.len() == 1 => {
                    let p = if &*params[0] == "_" { Pattern::Wildcard } else { Pattern::Var(params[0].clone()) };
                    Clause { params: vec![p], body: body.clone(), guard: None }
                }
                _ => return None,
            });
        }
        Some((value.clone(), clauses))
    }
    fn visible(&self, name: &str) -> bool {
        self.env.get(name).is_some()
    }
}
impl Engine {
    // What a tree takes from the run, given all its arguments, in the
    // function's scope.
    fn run_given(&mut self, f: &crate::sk::Given, mut args: Vec<V>, env: &Env) -> Result<V> {
        use crate::sk::Given;
        Ok(match f {
            Given::Fits(p, before) => boolean(self.fitted(p, before, env, &args)?.is_some()),
            Given::Binds(p, before, name) => {
                let binds = self.fitted(p, before, env, &args)?.unwrap_or_default();
                binds.into_iter().find(|(n, _)| n == name).map(|(_, v)| v).unwrap_or_else(|| type_named(name))
            }
            Given::Tries { clauses, failure, shape } => {
                let arity = clauses[0].params.len();
                let held = shape.borrow().as_ref().filter(|(at, _)| at.as_ptr() == Rc::as_ptr(env)).map(|(_, s)| s.clone());
                let order = match held.as_ref().and_then(|s| s.fixed_order.clone()) {
                    Some(order) => order,
                    None => {
                        let cf = Rc::new(ClauseFn { name: "<tree>".into(), clauses: clauses.clone(), arity, env: env.clone(), fallback: None, shape: held.map_or_else(Default::default, |s| s.into()) });
                        let order = self.clause_sequence(&cf, &args[..arity])?;
                        *shape.borrow_mut() = Some((Rc::downgrade(env), self.shape(&cf)?));
                        order
                    }
                };
                let message = failure.clone();
                let failed: V = deferred(move |_| Err(runtime(message)));
                order.into_iter().rev().fold(failed, |rest, n| tree(Part::Value(args[arity + n].clone()), vec![Part::Value(rest)]))
            }
            Given::Condition(false) => args.swap_remove(if self.truthy(&args[0])? { 1 } else { 2 }),
            Given::Condition(true) => {
                let truthy = self.lookup("truthy", env)?;
                let t = self.apply_value(&truthy, args[0].clone())?;
                let t = self.force(&t)?;
                match self.chosen(&t, env)? {
                    Some(holds) => args.swap_remove(if holds { 1 } else { 2 }),
                    None => self.apply_value(&t, handlers(args[1].clone(), args[2].clone()))?,
                }
            }
            // (fix f is f (fix f), the one value: a cycle, shared.)
            Given::Fix(_) => {
                let body = args.pop().unwrap();
                let cell: Rc<std::cell::RefCell<Vec<V>>> = Default::default();
                let fixed = |f: V, all: &[V]| tree(Part::Value(f), all.iter().rev().cloned().map(Part::Value).collect());
                let values: Vec<V> = args.into_iter().map(|f| {
                    let held = cell.clone();
                    deferred(move |_| Ok(fixed(f, &held.borrow())))
                }).collect();
                *cell.borrow_mut() = values.clone();
                fixed(body, &values)
            }
        })
    }
    // A pattern matched against the last of args, the names before it the others.
    fn fitted(&mut self, p: &Pattern, before: &[Rc<str>], env: &Env, args: &[V]) -> Result<Option<Vec<(Rc<str>, V)>>> {
        let mut binds: Vec<_> = before.iter().cloned().zip(args.iter().cloned()).collect();
        let fits = self.matches(p, args.last().unwrap(), env, &mut binds)? && self.consistent(&binds)?;
        Ok(fits.then(|| binds.split_off(before.len())))
    }
}
// What a conditional gives a condition: truthy c [True = a, False = b].
fn handlers(then: V, els: V) -> V {
    Rc::new(Value::Record(vec![("True".into(), then), ("False".into(), els)]))
}
// A tree applied to arguments, the last first, when it is read.
fn tree(head: Part, args: Vec<Part>) -> V {
    Rc::new(Value::Thunk(std::cell::RefCell::new(Thunk::Tree(head, Box::new(args), false)), None))
}
fn tree_applied(t: &Rc<crate::sk::Tree>, here: &Env, args: Vec<V>) -> V {
    tree(Part::Tree(t.clone(), here.clone()), args.into_iter().rev().map(Part::Value).collect())
}
fn part_value(x: Part) -> V {
    use crate::sk::Tree;
    match x {
        Part::Value(v) => v,
        Part::Tree(t, here) => match &*t {
            Tree::Leaf(e) => literal_value(e).unwrap_or_else(|| thunk(e, &here)),
            _ => tree(Part::Tree(t, here), vec![]),
        },
    }
}
// An argument read more than once: computed once.
fn read_twice(x: Part) -> Part {
    use crate::sk::Tree;
    match &x {
        Part::Tree(t, _) if matches!(&**t, Tree::App(..) | Tree::Leaf(_)) => Part::Value(part_value(x)),
        _ => x,
    }
}
// g x, for the f x (g x) of S: K c x is c and S K K x is x at once.
fn given_to(g: Part, x: &Part) -> Part {
    use crate::sk::Tree;
    if let Part::Tree(t, here) = &g {
        if let Tree::App(f, a) = &**t {
            match (&**f, &**a) {
                (Tree::K, _) => return Part::Tree(a.clone(), here.clone()),
                (Tree::App(s, k), Tree::K) if matches!((&**s, &**k), (Tree::S, Tree::K)) => return x.clone(),
                _ => {}
            }
        }
    }
    Part::Value(tree(g, vec![x.clone()]))
}
// Code a tree is given the names of; a name is the value it names, as written.
fn quoted(code: &E, names: &[Rc<str>], values: Vec<V>, here: &Env) -> V {
    let done = matches!(&**code, Expr::Var(_)).then(|| computed(&values[0])).flatten();
    let names = bound(names, values, here);
    match done {
        Some(x) => known(x, code, &names),
        None => thunk(code, &names),
    }
}
// A tree's value, read as that of the code it was made from.
fn elaborated(x: V, code: &E, names: &Env) -> V {
    let state = match computed(&x) {
        Some(v) if !matches!(&*v, Value::Pending(_)) => Thunk::Done(v),
        _ => Thunk::Read(x, code.clone(), names.clone()),
    };
    Rc::new(Value::Thunk(std::cell::RefCell::new(state), Some(Written::new(code, names, false, false))))
}
// A value already computed.
fn computed(v: &V) -> Option<V> {
    let mut v = v.clone();
    loop {
        let next = match &*v {
            Value::Thunk(cell, _) => match &*cell.borrow() {
                Thunk::Done(x) => x.clone(),
                _ => return None,
            },
            _ => return Some(v.clone()),
        };
        v = next;
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    // A program that never ends starts soon: its check ends with its budget,
    // in a time (generous here) no one waits for. A step that costs more than
    // the budget counts, or one not counted, made loop (print "hi") wait 38
    // seconds.
    #[test]
    fn endless_programs_start_soon() {
        let sources = [
            "loop (print \"hi\")",
            "c = Mutable 0\nloop {\n    set c (c + 1)\n    when (c % 2 == 0) (print c)\n}",
            "go n = { print n; go (n + 1) }\ngo 0",
        ];
        std::thread::Builder::new().stack_size(crate::STACK).spawn(move || {
            for source in sources {
                let started = std::time::Instant::now();
                Engine::with_prelude(true, true).unwrap().check_only(source).unwrap();
                let took = started.elapsed().as_secs_f64();
                assert!(took < 5.0, "checking took {took:.1} s: {source}");
            }
        }).unwrap().join().unwrap();
    }
}
