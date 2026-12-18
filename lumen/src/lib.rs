#![allow(dead_code)]

pub mod ast;
pub mod builtins;
pub mod checker;
pub mod codegen;
pub mod error;
pub mod fmt;
pub mod interp;
pub mod jit;
pub mod jit_rt;
pub mod lexer;
pub mod loader;
pub mod lsp;
pub mod lsp_index;
pub mod manifest;
pub mod names;
pub mod parser;
pub mod rt;
pub mod toml;
pub mod token;
pub mod value;

pub use ast::Program;
pub use error::{PResult, SynError};
pub use interp::{run_program, RtError};
pub use loader::{load, load_with_deps};
pub use parser::parse_program;

pub const VERSION: &str = "0.6.0";
