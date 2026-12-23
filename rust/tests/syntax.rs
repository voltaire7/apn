// The layout of groups and blocks, and which parentheses a program needs.
use apn::parser::parse;

fn message(source: &str) -> String {
    parse(source).err().map_or(String::new(), |e| e.0.message)
}
fn findings(source: &str) -> Vec<String> {
    apn::style::findings(source).into_iter().map(|f| format!("{} {}", f.message, f.hint.unwrap_or_default())).collect()
}
// Whether the language or the house style refuses a program.
fn rejected(source: &str) -> bool {
    parse(source).is_err() || !findings(source).is_empty()
}
fn each(sources: &[&str], holds: impl Fn(&str) -> bool) {
    let failed: Vec<&&str> = sources.iter().filter(|s| !holds(s)).collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn a_closing_parenthesis_aligns() {
    each(&[
        "vec * (\n    print\n    )",
        "f (\n    x\n  )",
        "f (\n    + 1\n    )",
        "f (\n    )",
        "f = {\n    g (\n        x\n)\n}",
    ], |s| message(s).contains("closing ) must align"));
    each(&[
        "(\n    vec + 1\n) * print",
        "f (\n    x y)",
        "f (x +\n    y)",
        "f (\n    + 1\n)",
        "f = {\n    g (\n        x y\n    )\n}",
        "f (\n    g (\n        x y\n    )\n)",
    ], |s| parse(s).is_ok());
}
#[test]
fn a_block_opens_on_its_line_and_closes_aligned() {
    each(&[
        "    func = {\n        print \"hi\"\n    print \"hi\"\n}",
        "func = {\n    print \"hi\"\nprint \"hi\"\n}",
        "func = {\n    print \"hi\"\n    print \"hi\"\n    }",
        "func =\n    {\n        print \"hi\"\n    print \"hi\"\n}",
        "func =\n    { print \"hi\"; print \"hi\" }",
        "func =\n    {\n        print \"hi\"\n        print \"hi\"\n    }",
        "outer = {\n    inner =\n        { 1 }\n}",
    ], rejected);
    each(&[
        "func = {\n    print \"hi\"\n    print \"hi\"\n}",
        "func = { print \"hi\"; print \"hi\" }",
        "func =\n    print \"hi\"",
        "outer = {\n    inner = {\n        1\n    }\n    inner\n}",
    ], |s| parse(s).is_ok());
}
#[test]
fn parentheses_that_change_nothing_are_a_style_finding() {
    each(&[
        "print (5)",
        "list >>= (x -> x * 2)",
        "f ((g x))",
        "(a * b) + c",
        "a + (b * c)",
        "(f x) y",
        "print (-1)",
        "print (!b)",
        "print (r.x)",
        "-(f x)",
        "y = (a + b)",
        "c ? ((a ? 1 : 2)) : 3",
        "(Some x) >>= f = f x",
        "a + (Some b) = a",
        "f (None) = 1",
        "f (-1) = 1",
        "f = (Some x) -> x",
        "xs ~ [(x :: _) -> x]",
        "(Some v) <- m",
        "n = (\"ab\" : String)",
        "f x = (x : Int)",
        "r = [x = (1 : Int8), y = 2]",
    ], |s| parse(s).is_ok() && findings(s).iter().any(|f| f.contains("unnecessary parentheses")));
    each(&[
        "c ? (a ? 1 : 2) : 3",
        "c ? 1 : (a ? 2 : 3)",
        "(c ? a : b) ? 1 : 2",
        "(a + b) * c",
        "a - (b - c)",
        "(a :: b) :: c",
        "a == (b == c)",
        "f (g x)",
        "(-2) ^ 2",
        "-(a + b)",
        "-(-x)",
        "!(!b)",
        "(x -> x) 1",
        "xs >>= (x -> f x) >>= g",
        "f = (x -> x)",
        "run (x -> x)",
        "withFile \"notes\" (file -> file.read)",
        "(x -> x) (y -> y)",
        "[(x, y -> x)]",
        "xs (i) = 2",
        "c ? (a $ b) : d",
        "f (Some x) = x",
        "f (x :: xs) = x",
        "(x :: xs) ++ ys = ys",
        "a - (-1) = a",
        "IS = (Int | String)",
    ], |s| !rejected(s));
}
#[test]
fn a_ternary_inside_a_ternary_needs_parentheses() {
    each(&[
        "c ? a ? 1 : 2 : 3",
        "c ? 1 : a ? 2 : 3",
        "c ? 1 : 2 ? 3 : 4",
        "c\n    ? a ? 1 : 2\n    : 3",
    ], |s| message(s).contains("a ternary inside a ternary needs parentheses"));
}
#[test]
fn a_parameter_is_one_pattern() {
    each(&[
        "len _ :: rest = 1",
        "f x y :: ys = y",
    ], |s| message(s).contains("is one pattern"));
    each(&[
        "Option a = Some a | None\nf (Some x) = x\nf None = 0",
        "len (_ :: rest) = 1",
        "f (x : Int) y = x",
        "Option a = Some a | None\ng = Some x -> x",
        "Option a = Some a | None\nSome v = Some 1",
        "Money = | Money Int\nMoney a + Money b = Money (a + b)",
        "print (\"ab\" : String)",
        "n = (\"ab\" : String) ++ \"c\"",
        "n = (\"hi\" : String) : List Char",
        "n : String = \"ab\"",
        "n = \"ab\" : String",
    ], |s| parse(s).is_ok());
}
#[test]
fn a_constructor_pattern_takes_its_fields() {
    each(&[
        "std <- import \"std\"; [..] = std.option\nf Some x = x",
        "std <- import \"std\"; [..] = std.option\ng = Some -> 1",
    ], |s| {
        let e = apn::cli::new_engine().unwrap().check_only(s).unwrap_err();
        e.message.contains("'Some' in a pattern takes 1 field") && e.hint.as_deref() == Some("write (Some x)")
    });
}
// An expression's source, as a function prints, reads as the same expression.
#[test]
fn an_expression_printed_reads_the_same() {
    use apn::ast::TopLevel;
    each(&[
        "f x + 1",
        "(1 + 2) * 3",
        "a - (b - c)",
        "(a :: b) :: c",
        "a ^ b ^ c",
        "(a ^ b) ^ c",
        "f (g x) -1",
        "f -(a + b)",
        "-(-x)",
        "!f x",
        "-x ^ 2",
        "(-x) ^ 2",
        "r.x.y",
        "xs.(i + 1)",
        "(f x).y",
        "c ? (d ? 1 : 2) : 3",
        "c ? 1 : (d ? 2 : 3)",
        "(c ? 1 : 2) + 3",
        "a $ b ? c : d",
        "c ? (a $ b) : d",
        "f $ g $ x",
        "xs >>= x -> f x",
        "xs >>= (x -> f x) >>= g",
        "(x -> x) 1",
        "f (x -> x) y",
        "run (x -> x)",
        "[(x, y -> x)]",
        "[x -> x]",
        "map (+ 1) xs",
        "(+)",
        "(10 -)",
        "[1 + 1, 2]",
        "[x = f 1]",
        "x | x > 0 -> y -> y",
        "{ a <- return 1; print (a + 1) }",
        "a && (b || c)",
        "[a + 1..b]",
    ], |s| {
        let tree = |s: &str| apn::dump::plain_program(&parse(s).unwrap());
        let program = parse(s).unwrap();
        let TopLevel::Expr(e) = &program.statements[0] else { return false };
        tree(&apn::printer::source(e)) == tree(s)
    });
}
