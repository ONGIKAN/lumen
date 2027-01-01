#![allow(dead_code)]

pub mod ast;
pub mod builtins;
pub mod checker;
pub mod codegen;
pub mod error;
pub mod fmt;
pub mod interp;
#[cfg(not(target_arch = "wasm32"))]
pub mod jit;
#[cfg(not(target_arch = "wasm32"))]
pub mod jit_rt;
#[cfg(target_arch = "wasm32")]
#[path = "wasm_stub.rs"]
pub mod jit;
// wasm 桩只编译一份：jit_rt 直接重导出 jit 桩，避免桩文件双绑定产生重复符号。
#[cfg(target_arch = "wasm32")]
pub use jit as jit_rt;
pub mod lexer;
pub mod loader;
pub mod lsp;
pub mod lsp_index;
pub mod manifest;
pub mod mono;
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

/// 版本号唯一来源：直接取 `Cargo.toml` 的 `package.version`。
/// 以前 `lib.rs` 与 `main.rs` 各写一份硬编码，v0.8.0 / v0.9.0 两次升级都漏掉了
/// `main.rs`，导致 `lumen version` 一直报 0.7.0（Wave-7 审查发现）。现在只认 Cargo 元数据，
/// `lumen/tests/version.rs` 会核对 `lumen version` 的输出与之一致。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 浏览器（wasm32-unknown-unknown）侧裸 C ABI 入口，仅在 wasm 目标编译。
#[cfg(target_arch = "wasm32")]
pub mod web;
