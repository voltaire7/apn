# Advent of Code in APN

Three first-part solutions exercise text input, sequence processing, exact
counting and graph traversal, all written in APN.

Run from the repository root:

```sh
apn examples/advent-of-code/run-sonar.apn examples/advent-of-code/samples/sonar.input
# 7
apn examples/advent-of-code/run-fish.apn examples/advent-of-code/samples/fish.input
# 5934
cat examples/advent-of-code/samples/hill.input | apn examples/advent-of-code/run-hill.apn
# Some 31
```

Replace the sample path with your downloaded puzzle input. No login, input
download, or answer submission is automated. These examples cover part one;
`fishPopulation days text` also supports longer simulations such as 256 days.

| Puzzle | Solver | Published sample answer |
| --- | --- | --- |
| [2021 day 1: Sonar Sweep](https://adventofcode.com/2021/day/1) | `sonar-sweep.apn` | 7 |
| [2021 day 6: Lanternfish](https://adventofcode.com/2021/day/6) | `lanternfish.apn` | 5934 after 80 days |
| [2022 day 12: Hill Climbing](https://adventofcode.com/2022/day/12) | `hill-climbing.apn` | 31 steps |

Samples are small public examples from the linked puzzle pages, stored as raw
`.input` data. Solver files define functions without reading input; `run-*.apn`
files supply the input and print the answer. Unreachable hill paths return None.

## Input

```apn
std <- import "std"
[..] = std.io
text <- readFile "input.input"
args <- getArgs
input <- readInput
```

`apn program.apn first second` makes `getArgs` return `["first","second"]`.
`readInput` reads the first argument as a file, or all stdin when there is no
argument or the first argument is `"-"`. `readStdin` explicitly reads stdin
to EOF, giving what is left, as a stream is read in other languages: a second
call on a pipe or a file gives `""`, and on a terminal what is typed next, up to
Ctrl+D. `readLine` reads the next line, newline included, and `""` at the end
of input (a blank line is `"\n"`), from the same input: `examples/repl.apn`
reads its lines so. File paths resolve against the process working directory. Text input is
UTF-8; stdin decoding handles multibyte characters spanning read buffers.

Input calls are IO actions: `x <- action` runs one and binds what it read,
once; `input = readInput` only names the action.

## Library functions

| API | Behavior |
| --- | --- |
| `integers text` | Whitespace-separated exact integers, including signs |
| `parseInt text` | Parse an exact integer; reject fractional/inexact values |
| `nonEmptyLines text` | Trim lines and discard blanks; accepts CRLF |
| `count predicate xs` | Count matching elements with a strict fold |
| `repeatApply n f seed` | Apply f exactly n times; require a nonnegative integer count |
| `forceList xs` | Demand each element of a finite list to its outer value |
| `bfsDistances neighbors starts` | Multi-source unweighted shortest-path distances as a HashMap |

BFS visits each discovered key once, marking it before enqueueing. It uses
level frontiers and handles duplicate edges, duplicate starts, cycles, and an
empty set of starts. The hill
solver maps grid coordinates to integer indexes and stores characters in a map,
so repeated coordinate lookup does not traverse a list.

The fish solver stores nine timer counts instead of individual fish. It forces
those nine counts at each step, preventing a long deferred arithmetic chain.
BFS similarly demands each level's depth before the next iteration.

## Validation and practical limits

```sh
./apn --corpus advent-of-code.jsonl
```

Tests check all three published sample answers, malformed input, CRLF, empty
and singleton sonar data, unreachable grids, cycles and duplicate BFS edges,
2,000 increasing sonar measurements, 256 fish generations, a 2,000-character
field, and a 1,000-edge path.

A HashMap update copies the map, so BFS work grows quadratically with the visited
set. The library has no sets or priority queues. Solutions assume the expected
shape of the puzzle's input.
