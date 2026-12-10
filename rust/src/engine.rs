// The evaluator: being built (docs/lambda-plan.md, step 6). Until it runs a
// program, every run is an error, and the corpus counts none as passing.
use crate::error::{runtime, Result};

pub struct Engine {
    pub checked: bool,
    pub stdout: String,
}

pub struct Value;

impl Engine {
    pub fn new(checked: bool) -> Result<Engine> {
        Ok(Engine { checked, stdout: String::new() })
    }
    pub fn run(&mut self, source: &str) -> Result<Value> {
        crate::lexer::lex_source(source)?;
        Err(runtime("the evaluator is not built yet"))
    }
    pub fn render(&mut self, _value: &Value, _raw: bool) -> Result<String> {
        Err(runtime("the evaluator is not built yet"))
    }
}
