import { Interpreter } from "../src/interp.ts";
import { parseDocument } from "../src/parser.ts";

for (const checked of [false, true]) {
    for (
        const [source, expected] of [
            ["[x = 1] ~ [([x] : [t]) -> x, _ -> 0]", "1"],
            ["[answer = 1] ~ [([x] : [t]) -> x, _ -> 0]", "0"],
            ["([x = 1] : [Float])", "[x = 1.0]"],
            ["([1] : [Float])", "[1.0]"],
            ["r : [Float] = [x = 1]; r.x + .5", "1.5"],
            [
                "unused = missing : Dynamic; r : [Int,Int] = [good = 1, bad = unused]; r.good",
                "1",
            ],
            [
                "source = [x = 1]; r : [Float] = source; [source,r]",
                "[[x = 1], [x = 1.0]]",
            ],
            ['([name = "a", age = 2] : [String,Int])', '[name = "a", age = 2]'],
            ["([nested = [x = 1]] : [[Float]])", "[nested = [x = 1.0]]"],
            ["f ([x] : [t]) = [t,x]; f [x = 1]", "[Int,1]"],
            ["f ([x] : [t]) = [t,x]; f [extra = 2, x : Int32 = 1]", "[Int32,1]"],
            [
                'f ([x,y] : [a,b]) = [a,b,x,y]; f [y = "hi", x = 1]',
                '[Int, String, 1, "hi"]',
            ],
            ["f ([x] : [Int]) = x; f [x = 1]", "1"],
            ["f ([x] : [Float]) = x; f [x = 1]", "1.0"],
            [
                "f whole.([x] : [t]) = [whole,t,x]; f [x = 1, y = 2]",
                "[[x = 1, y = 2], Int, 1]",
            ],
            ["([x] : [t]) <- return [x = 1]; [t,x]", "[Int,1]"],
            [
                'f ([x] : [t]) = [t,x]; [f [1], f [x = "hi"]]',
                '[[Int,1],[String,"hi"]]',
            ],
        ]
    ) {
        Deno.test(`collection shapes checked=${checked}: ${source}`, () => {
            const i = new Interpreter();
            if (checked) i.enableChecking();
            const actual = i.renderString(i.run(parseDocument(source)));
            if (actual !== expected) {
                throw new Error(`${actual} != ${expected}`);
            }
        });
    }
    for (
        const source of [
            "([x = 1, y = 2] : [Int])",
            "([x = 1] : [Int,Int])",
            "f ([x] : [t]) = x; f [answer = 1]",
            "f ([x] : [Int]) = x; f [x = .2]",
            'f ([x,y] : [t,t]) = x; f [x = 1, y = "hi"]',
        ]
    ) {
        Deno.test(`collection shape rejection checked=${checked}: ${source}`, () => {
            const i = new Interpreter();
            if (checked) i.enableChecking();
            try {
                i.renderString(i.run(parseDocument(source)));
            } catch {
                return;
            }
            throw new Error("Expected rejection");
        });
    }
}
