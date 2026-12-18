"""C interop against a compiled fixture: tests/run-c-interop-tests builds it
and runs this with its path. Each case runs in ./apn inside withLibrary."""
import os
import pathlib
import shlex
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parent.parent
library = sys.argv[1]
# (The interpreter to run, APN naming another: an emulated build, say.)
APN = shlex.split(os.environ["APN"]) if "APN" in os.environ else [str(root / "apn")]
SIGNATURES = """[
    add = ffi.function [Int32,Int32] Int32
    echo_u64 = ffi.function [UInt64] UInt64
    half = ffi.function [Float] Float
    half_f32 = ffi.function [Float32] Float32
    invert = ffi.function [Bool] Bool
    answer = ffi.function [] Int32
    text_length = ffi.function [String] Int32
    greeting = ffi.function [] String
    increment = ffi.function [Pointer] (IO [])
    echo_pointer = ffi.function [Pointer] Pointer
    tick = ffi.function [] Int32
    tick_void = ffi.function [] (IO [])
    cell_pointer = ffi.function [] Pointer
    cell_value = ffi.function [] Int32
    null_pointer = ffi.function [] Pointer
]"""


def call(body):
    lines = "\n".join("    " + line for line in body.split("\n"))
    return "ffi.withLibrary library " + SIGNATURES + " c -> {\n" + lines + "\n}"


def run(program):
    """The program's value and type as `value : type`, or its error."""
    source = 'ffi <- import "std/ffi"\nlibrary = %s\nv <- %s\ndebug v\nprint (typeOf v)\n' % (
        '"' + library + '"', program)
    with tempfile.NamedTemporaryFile("w", suffix=".apn", delete=False) as f:
        f.write(source)
    try:
        r = subprocess.run(APN + [f.name], capture_output=True, text=True, timeout=120)
    finally:
        os.unlink(f.name)
    if r.returncode != 0:
        return "error: " + r.stderr
    return " : ".join(r.stdout.strip().split("\n"))


failures = []


def expect(name, got, wanted):
    if got != wanted:
        failures.append("%s: got %r, not %r" % (name, got, wanted))


def rejects(name, got, error):
    if not (got.startswith("error: ") and error in got):
        failures.append("%s: got %r, not an error naming %r" % (name, got, error))


VALUES = [
    ("signed integers", "c.add 12 30", "42 : Int32"),
    ("partial application", "addTen = c.add 10\naddTen 32", "42 : Int32"),
    ("uint64 stays exact", "c.echo_u64 18446744073709551615", "18446744073709551615 : UInt64"),
    ("float64", "c.half 5", "2.5 : Float"),
    ("numeric defaults", "v = [] : [a : Int32, b : Int32]\nc.add v.a v.b", "0 : Int32"),
    ("pointer default", "p = [] : [value : Pointer]\nc.echo_pointer p.value == p.value", "True : Bool"),
    ("boolean default", "v = [] : [flag : Bool]\nc.invert v.flag", "True : Bool"),
    ("string default", "v = [] : [text : String]\nc.text_length v.text", "0 : Int32"),
    ("float32", "c.half_f32 .5", "0.25 : Float32"),
    ("booleans", "c.invert True", "False : Bool"),
    ("no C arguments", "c.answer", "42 : Int32"),
    ("bare C action repeats", "c.tick_void\nc.tick_void\nreturn c.cell_value", "2 : Int32"),
    ("an IO call is an action, run each time it runs", "act = c.tick_void\nact\nact\nreturn c.cell_value", "2 : Int32"),
    ("bare C calls in arithmetic", "c.tick + c.tick", "3 : Int32"),
    ("bare C call shares an argument thunk", "twice x = x + x\ntwice c.tick", "2 : Int32"),
    ("unused bare C calls remain lazy", "unused = [c.tick]\nc.cell_value", "0 : Int32"),
    ("UTF8 input", "c.text_length \"hé😀\"", "7 : Int32"),
    ("UTF8 result", "c.greeting", "\"hello from C\" : String"),
    ("null pointer", "isType Pointer c.null_pointer", "True : Bool"),
    ("managed pointer mutation", "p = ffi.allocate Int32 1\nset p $ 41\nc.increment p\nreturn (ffi.peek Int32 p)", "42 : Int32"),
    ("byte offset", "p = ffi.allocate Int32 2\nffi.poke Int32 9 (ffi.offset 4 p)\nreturn (ffi.peek Int32 (ffi.offset 4 p))", "9 : Int32"),
    ("pointer identity through C", "p = ffi.allocate Int32 1\nc.echo_pointer p == p", "True : Bool"),
    ("external C memory writes", "p = c.cell_pointer\nffi.poke Int32 42 p\nreturn c.cell_value", "42 : Int32"),
    ("pointer keeps argument alive", "p = c.echo_pointer (ffi.allocate Int32 1)\nc.increment p\nreturn (ffi.peek Int32 p)", "1 : Int32"),
]
for name, body, expected in VALUES:
    expect(name, run(call(body)), expected)

ERRORS = [
    ("c.add 2147483648 0", "Int32"),
    ("c.add 1.5 0", "lossy conversion"),
    ("c.half_f32 .1", "lossy conversion"),
    ("c.invert 1", "Bool argument expected"),
    ("c.text_length \"a\u0000b\"", "embedded NUL"),
    ("c.answer 1", "cannot apply a number"),  # (read, it is called: its value takes none)
    ("c.answer []", "cannot apply a number"),  # (read, it is called: its value takes none)
    ("ffi.peek Int32 c.null_pointer", "null pointer"),
    ("p = ffi.allocate Int32 1\nffi.peek Int64 p", "exceeds allocated memory"),
    ("p = c.echo_pointer (ffi.allocate Int32 1)\nffi.peek Int64 p", "exceeds allocated memory"),
    ("p = ffi.allocate Int32 1\nffi.offset 5 p", "exceeds allocated memory"),
]
for body, error in ERRORS:
    rejects("rejects " + body, run(call(body)), error)
rejects("escaped C functions cannot call unloaded code",
        run(call("c.add") + "\nescaped = v\nr <- return (escaped 1 2)\nprint r"), "library is closed")
rejects("escaped C pointers cannot access unloaded storage",
        run(call("c.null_pointer") + "\nprint (ffi.peek Int32 v)"), "closed library")
rejects("ambiguous Int ABI is rejected before loading a library",
        run('ffi.withLibrary "missing" [f = ffi.function [Int] []] (c -> return [])'), "fixed-width")
rejects("an escaped lazy nullary C call rejects use after the library closes",
        run(call("[c.answer]") + "\nprint (head v)"), "library is closed")
expect("a field's name is its symbol's, read by a string too",
       run('ffi.withLibrary library [add = ffi.function [Int32,Int32] Int32] c -> return (c "add" 20 22)'),
       "42 : Int32")

for failure in failures:
    print(failure)
print("%d C interop cases, %d failed" % (len(VALUES) + len(ERRORS) + 5, len(failures)))
sys.exit(1 if failures else 0)
