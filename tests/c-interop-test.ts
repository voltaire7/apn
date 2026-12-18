import { Interpreter } from "../src/interp.ts";
import { parseDocument } from "../src/parser.ts";

const library = Deno.args[0];
const signatures = `[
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
]`;
function run(source: string): string {
    const interpreter = new Interpreter();
    // The library's path on a line of its own: a temporary directory's may be long.
    const prelude = `ffi <- import "std/ffi"\nlibrary = ${JSON.stringify(library ?? "")}\n`;
    // The value and its type: what C returns is the subject.
    const value = interpreter.run(parseDocument(prelude + source));
    return `${interpreter.renderString(value)} : ${interpreter.typeText(value)}`;
}
function call(body: string): string {
    return `ffi.withLibrary library ${signatures} c -> {\n${body.split('\n').map((s) => '    ' + s).join('\n')}\n}`;
}
for (const [name, body, expected] of [
    ['signed integers', 'c.add 12 30', '42 : Int32'],
    ['partial application', 'addTen = c.add 10\naddTen 32', '42 : Int32'],
    ['uint64 stays exact', 'c.echo_u64 18446744073709551615', '18446744073709551615 : UInt64'],
    ['float64', 'c.half 5', '2.5 : Float'],
    ['numeric defaults', 'v = [] : [a : Int32, b : Int32]\nc.add v.a v.b', '0 : Int32'],
    ['pointer default', 'p = [] : [value : Pointer]\nc.echo_pointer p.value == p.value', 'True : Bool'],
    ['boolean default', 'v = [] : [flag : Bool]\nc.invert v.flag', 'True : Bool'],
    ['string default', 'v = [] : [text : String]\nc.text_length v.text', '0 : Int32'],
    ['float32', 'c.half_f32 .5', '0.25 : Float32'],
    ['booleans', 'c.invert True', 'False : Bool'],
    ['no C arguments', 'c.answer', '42 : Int32'],
    ['bare C action repeats', 'c.tick_void\nc.tick_void\nreturn c.cell_value', '2 : Int32'],
    ['an IO call is an action, run each time it runs', 'act = c.tick_void\nact\nact\nreturn c.cell_value', '2 : Int32'],
    ['bare C calls in arithmetic', 'c.tick + c.tick', '3 : Int32'],
    ['bare C call shares an argument thunk', 'twice x = x + x\ntwice c.tick', '2 : Int32'],
    ['unused bare C calls remain lazy', 'unused = [c.tick]\nc.cell_value', '0 : Int32'],
    ['UTF8 input', 'c.text_length "hé😀"', '7 : Int32'],
    ['UTF8 result', 'c.greeting', '"hello from C" : String'],
    ['null pointer', 'isType Pointer c.null_pointer', 'True : Bool'],
    ['managed pointer mutation', 'p = ffi.allocate Int32 1\nset p $ 41\nc.increment p\nreturn (ffi.peek Int32 p)', '42 : Int32'],
    ['byte offset', 'p = ffi.allocate Int32 2\nffi.poke Int32 9 (ffi.offset 4 p)\nreturn (ffi.peek Int32 (ffi.offset 4 p))', '9 : Int32'],
    ['pointer identity through C', 'p = ffi.allocate Int32 1\nc.echo_pointer p == p', 'True : Bool'],
    ['external C memory writes', 'p = c.cell_pointer\nffi.poke Int32 42 p\nreturn c.cell_value', '42 : Int32'],
    ['pointer keeps argument alive', 'p = c.echo_pointer (ffi.allocate Int32 1)\nc.increment p\nreturn (ffi.peek Int32 p)', '1 : Int32'],
] as const) {
    Deno.test({ name: `C interop: ${name}`, ignore: !library, fn() {
        const actual = run(call(body));
        if (actual !== expected) throw new Error(`${actual} != ${expected}`);
    } });
}
for (const [body, error] of [
    ['c.add 2147483648 0', 'Int32'],
    ['c.add 1.5 0', 'lossy conversion'],
    ['c.half_f32 .1', 'lossy conversion'],
    ['c.invert 1', 'Bool argument expected'],
    ['c.text_length "a\u0000b"', 'embedded NUL'],
    ['c.answer 1', 'takes no arguments'],
    ['c.answer []', 'takes no arguments'],
    ['ffi.peek Int32 c.null_pointer', 'null pointer'],
    ['p = ffi.allocate Int32 1\nffi.peek Int64 p', 'exceeds allocated memory'],
    ['p = c.echo_pointer (ffi.allocate Int32 1)\nffi.peek Int64 p', 'exceeds allocated memory'],
    ['p = ffi.allocate Int32 1\nffi.offset 5 p', 'exceeds allocated memory'],
] as const) {
    Deno.test({ name: `C interop rejects ${body}`, ignore: !library, fn() {
        try { run(call(body)); } catch (e) { if (String(e).includes(error)) return; throw e; }
        throw new Error(`Expected ${error}`);
    } });
}
Deno.test({ name: 'escaped C functions cannot call unloaded code', ignore: !library, fn() {
    try { run(`escaped <- ${call('c.add')}\nescaped 1 2`); }
    catch (e) { if (String(e).includes('library is closed')) return; throw e; }
    throw new Error('Expected closed-library error');
} });
Deno.test({ name: 'escaped C pointers cannot access unloaded storage', ignore: !library, fn() {
    try { run(`escaped <- ${call('c.null_pointer')}\nffi.peek Int32 escaped`); }
    catch (e) { if (String(e).includes('closed library')) return; throw e; }
    throw new Error('Expected closed-library error');
} });
Deno.test('C interop rejects ambiguous Int ABI before loading a library', () => {
    try { run('ffi.withLibrary "missing" [f = ffi.function [Int] []] (c -> [])'); }
    catch (e) { if (String(e).includes('fixed-width')) return; throw e; }
    throw new Error('Expected a fixed-width ABI error');
});

Deno.test({ name: 'escaped lazy nullary C action rejects use after library closure', ignore: !library, fn() {
    try { run(`escaped <- ${call('[c.answer]')}\nhead escaped`); }
    catch (e) { if (String(e).includes('library is closed')) return; throw e; }
    throw new Error('Expected closed-library error');
} });

Deno.test({ name: "C interop: a field's name is its symbol's, read by a string too", ignore: !library, fn() {
    const result = run('ffi.withLibrary library [add = ffi.function [Int32,Int32] Int32] c -> c "add" 20 22');
    if (result !== "42 : Int32") throw new Error(result);
} });
