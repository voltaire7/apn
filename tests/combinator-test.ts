import { Interpreter } from "../src/interp.ts";
import { parse } from "../main.ts";

const cases: [string, string][] = [
    ['I 42', '42'],
    ['K 42 (head [])', '42'],
    ['KI (head []) 42', '42'],
    ['S (x, y -> [x,y]) (+1) 4', '[4,5]'],
    ['S K K 42', '42'],
    ['B (*2) (+1) 20', '42'],
    ['C (x, y -> [x,y]) 1 2', '[2,1]'],
    ['W (x, y -> [x,y]) 4', '[4,4]'],
    ['M (x -> 42)', '42'],
    ['T 21 (*2)', '42'],
    ['V 20 22 (+)', '42'],
    ['B1 (*2) (+) 10 11', '42'],
    ['Q (+1) (*2) 20', '42'],
    ['U (x -> 42)', '42'],
    ['fix (ignored -> 42)', '42'],
    ['take 4 (fix (xs -> 1 :: xs))', '[1,1,1,1]'],
    ['take 4 (Y (xs -> 1 :: xs))', '[1,1,1,1]'],
    ['take 4 (Theta (xs -> 1 :: xs))', '[1,1,1,1]'],
    ['(self -> n -> self self n) (self -> n -> n == 0 ? 1 : n * self self (n - 1)) 5', '120'],
];
for (const combinator of ['Y', 'Z', 'Theta', 'fix']) {
    cases.push([`${combinator} (recurse, n -> n == 0 ? 1 : n * recurse (n - 1)) 0`, '1']);
    cases.push([`${combinator} (recurse, n -> n == 0 ? 1 : n * recurse (n - 1)) 6`, '720']);
    cases.push([`${combinator} (recurse, x, y -> x + y) 20 22`, '42']);
}
for (const [source, expected] of cases) Deno.test(`combinator: ${source}`, () => {
    const i = new Interpreter();
    const actual = i.renderString(i.run(parse(source)));
    if (actual !== expected) throw new Error(`Expected ${expected}, got ${actual}`);
});
// Only S and K are given; every other combinator is a term in them.
Deno.test("the combinators are S and K", () => {
    const i = new Interpreter();
    for (const [source, expected] of [["I == S K K", "True"], ["B == S (K S) K", "True"], ["typeOf K", "a -> b -> a"]]) {
        const actual = i.renderString(i.run(parse(source)));
        if (actual !== expected) throw new Error(`${source}: expected ${expected}, got ${actual}`);
    }
});
