// Every user-facing failure: its kind, message, and where it is (a character
// index into the source) with an optional hint, as `src/errors.ts`.
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Lex,
    Parse,
    Runtime,
    Type,
}

#[derive(Clone, Debug)]
pub struct Error {
    pub kind: Kind,
    pub message: String,
    pub pos: Option<usize>,
    pub hint: Option<String>,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(kind: Kind, message: impl Into<String>, pos: Option<usize>) -> Error {
        Error { kind, message: message.into(), pos, hint: None }
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Error {
        self.hint = Some(hint.into());
        self
    }
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Lex => "lex",
            Kind::Parse => "parse",
            Kind::Runtime => "runtime",
            Kind::Type => "type",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.kind_name(), self.message)
    }
}

pub fn lex(message: impl Into<String>, pos: usize) -> Error {
    Error::new(Kind::Lex, message, Some(pos))
}
pub fn parse(message: impl Into<String>, pos: usize) -> Error {
    Error::new(Kind::Parse, message, Some(pos))
}
pub fn runtime(message: impl Into<String>) -> Error {
    Error::new(Kind::Runtime, message, None)
}
