import { parseDocument, type StyleFinding } from "../src/parser.ts";

// The house style is no part of the language: the parser reads any spacing and
// layout it can, and the linter reports what the style writes otherwise.
export function styleFindings(source: string): StyleFinding[] {
    const findings: StyleFinding[] = [];
    parseDocument(source, "<repl>", findings);
    return findings;
}
// Whether the house style rejects source: a style finding, or a syntax error
// where the spelling reads as something else (an unspaced ':' is a ternary's).
export function rejected(source: string): boolean {
    try { return styleFindings(source).length > 0; } catch (error) {
        if (["lex", "parse"].includes((error as { kind?: string }).kind ?? "")) return true;
        throw error;
    }
}
