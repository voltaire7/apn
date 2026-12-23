// The APN interpreter as a library: the native command line (main.rs) and,
// compiled to WebAssembly, the browser's runtime (web.rs) use it. What
// needs the host (the command line, the REPL, the corpus runner) is left
// out of the WebAssembly build.
// (Parts are built before the engine uses them.)
#![allow(dead_code)]

// The stack of a thread that runs programs: deep recursion is their right.
#[cfg(not(target_arch = "wasm32"))]
pub const STACK: usize = 4 << 30;

mod alloc;
pub mod ast;
pub mod bigint;
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
pub mod collect;
#[cfg(not(target_arch = "wasm32"))]
pub mod compile;
#[cfg(not(target_arch = "wasm32"))]
pub mod corpus;
pub mod describe;
#[cfg(not(target_arch = "wasm32"))]
pub mod diagnostics;
pub mod dump;
#[cfg(not(target_arch = "wasm32"))]
pub mod editor;
pub mod engine;
pub mod ffi;
pub mod files;
pub mod error;
pub mod highlight;
pub mod host;
pub mod http;
pub mod json;
pub mod lexer;
#[cfg(not(target_arch = "wasm32"))]
pub mod lint;
#[cfg(not(target_arch = "wasm32"))]
pub mod lsp;
pub mod numbers;
pub mod p5;
#[cfg(not(target_arch = "wasm32"))]
pub mod page;
pub mod parser;
pub mod printer;
#[cfg(not(target_arch = "wasm32"))]
pub mod repl;
pub mod show;
pub mod sk;
pub mod snapshot;
pub mod style;
pub mod value;
#[cfg(not(target_arch = "wasm32"))]
pub mod word_motion;
#[cfg(target_arch = "wasm32")]
pub mod web;

#[global_allocator]
static ALLOCATOR: alloc::Allocator = alloc::Allocator;
