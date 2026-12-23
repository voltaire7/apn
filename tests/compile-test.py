"""compile writes an executable that runs its entry (docs/runtime-compilation.md):
python3 tests/compile-test.py. Each case compiles a program whose entry prints
r, runs the executable, and compares what it prints (or compile's error). Needs cargo; the first
build compiles the interpreter, later ones reuse it."""
import pathlib
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parent.parent

CASES = [
    # Definitions, recursion and constructors travel as code.
    ("fact 0 = 1\nfact n = n * fact (n - 1)\nr = fact 20", "2432902008176640000"),
    ("Shape = Circle Float | Square Float\narea (Circle r) = 3 * r * r\narea (Square s) = s * s\n"
     "r = map area [Circle 1.0, Square 2.0]", "[3.0,4.0]"),
    ("add n = x -> x + n\nr = map (add 10) [1,2]", "[11,12]"),
    # What an action gave is data; a cell, its contents when compile ran.
    ("g <- return \"made before\"\nr = g", "made before"),
    ("c = Mutable 10\nset c 42\nr = c + 0", "42"),
    ("Answer = Yes Int | No\nxs <- return [Yes 1, No]\nr = xs", "[Yes 1, No]"),
    # A redefined prelude name is the program's.
    ("map f xs = \"mine\"\nr = map (+ 1) [1]", "mine"),
    # A value that cannot travel is compile's error where the entry reaches it.
    ("xs <- return (map (* 2) [1..])\nr = 5", "5"),
    ("xs <- return (map (* 2) [1..])\nr = take 2 xs", "error: type error: xs cannot be compiled: it is an endless"),
    ("c = Mutable (x -> x)\nset c (x -> x + 1)\nr = map c [1]", "error: type error: the cell c cannot be compiled"),
    # (Code marked Dynamic is checked when it runs.)
    ("c = Mutable (x -> x)\nset c (x -> x + 1)\nr = (c : Dynamic) 1", "error: runtime error: the cell c cannot be compiled"),
    # An action is not run again; a module's import is.
    ("print \"once, when compiling\"\nstd <- import \"std\"\n[..] = std.text\nr = upper \"hi\"", "HI"),
]

failures = []
with tempfile.TemporaryDirectory() as folder:
    folder = pathlib.Path(folder)
    for n, (body, expected) in enumerate(CASES):
        program = folder / f"case{n}.apn"
        program.write_text(f"{body}\nmain = print r\ncompile main [name = \"case{n}\"]\n")
        built = subprocess.run([str(root / "apn"), program.name], cwd=folder, capture_output=True, text=True)
        if built.returncode != 0:
            got = "error: " + built.stderr.strip()
            if not (expected.startswith("error:") and got.startswith(expected)):
                failures.append(f"{body!r}: compile failed: {built.stderr.strip()}")
            continue
        ran = subprocess.run([str(folder / f"case{n}")], cwd=folder, capture_output=True, text=True, timeout=60)
        got = ran.stdout.strip() if ran.returncode == 0 else "error: " + ran.stderr.strip()
        if not got.startswith(expected) if expected.startswith("error: runtime") else got != expected:
            failures.append(f"{body!r}: got {got!r}, not {expected!r}")
    # The executable takes its own arguments.
    program = folder / "arguments.apn"
    program.write_text("std <- import \"std\"\n[..] = std.io\nmain = {\n    args <- getArgs\n    print args\n}\n"
                       "compile main [name = \"arguments\"]\n")
    subprocess.run([str(root / "apn"), program.name], cwd=folder, capture_output=True, text=True)
    ran = subprocess.run([str(folder / "arguments"), "one", "two"], capture_output=True, text=True, timeout=60)
    if ran.stdout.strip() != '["one","two"]':
        failures.append(f"arguments: got {ran.stdout.strip()!r} {ran.stderr.strip()!r}")

    # An entry written as an expression of the program's definitions.
    program = folder / "expression.apn"
    program.write_text("greet who = print (\"hello, \" ++ who)\ncompile (greet \"there\") [name = \"expression\"]\n")
    subprocess.run([str(root / "apn"), program.name], cwd=folder, capture_output=True, text=True)
    ran = subprocess.run([str(folder / "expression")], capture_output=True, text=True, timeout=60)
    if ran.stdout.strip() != "hello, there":
        failures.append(f"expression entry: got {ran.stdout.strip()!r} {ran.stderr.strip()!r}")

    # An entry of the wrong kind for its target is an error before anything is
    # built, as is one that fails with other arguments than this run's.
    WRONG = [
        ("compile (1 + 2) []", "compile's entry must be an action"),
        ("compile (print 5) [target = \"browser\"]", "a page shows a view"),
        ("std <- import \"std\"\nxs <- return (map (* 2) [1..])\nmain = {\n    args <- std.io.getArgs\n"
         "    print (args == [\"x\"] ? take 1 xs : [])\n}\ncompile main []", "xs cannot be compiled"),
    ]
    for source, expected in WRONG:
        program = folder / "wrong.apn"
        program.write_text(source + "\n")
        built = subprocess.run([str(root / "apn"), program.name], cwd=folder, capture_output=True, text=True)
        if expected not in built.stderr:
            failures.append(f"{source!r}: got {built.stderr.strip()!r}, not {expected!r}")

for failure in failures:
    print(failure)
print("%d compile cases, %d failed" % (len(CASES) + 2 + len(WRONG), len(failures)))
sys.exit(1 if failures else 0)
