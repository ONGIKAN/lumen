use crate::token::Pos;
use std::fmt;

pub type PResult<T> = Result<T, SynError>;

/// 语法/词法错误。`code` 取语法规格 §8 的错误码（E1xxx / E2xxx）。
#[derive(Debug, Clone)]
pub struct SynError {
    pub code: &'static str,
    pub pos: Pos,
    pub msg: String,
}

impl SynError {
    pub fn new(code: &'static str, pos: Pos, msg: impl Into<String>) -> Self {
        SynError {
            code,
            pos,
            msg: msg.into(),
        }
    }
}

impl fmt::Display for SynError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: error[{}]: {}",
            self.pos.line, self.pos.col, self.code, self.msg
        )
    }
}

impl std::error::Error for SynError {}