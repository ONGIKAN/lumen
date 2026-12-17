//! LSP 索引：从源码文本（走词法 token 流）提取函数、类型、局部变量与形参，
//! 并做 LSP 位置（0-based 行、0-based UTF-16 码元列）与源码字节位置之间的换算。
//!
//! 设计约束：
//!   - 不改 parser/checker 的语义；AST 本身不带 token 位置，这里在词法层做低成本扫描，
//!     拿不到精确作用域时宁可少给，也不假装。
//!   - 编译器内部 `Pos` 是 1-based 行列、列按 UTF-8 字节计；LSP 是 0-based、列按 UTF-16。
//!     两套坐标的往返全部集中在本模块的 [`LineMap`] 上。

use crate::token::{Kw, Pos, Sym, Tok};

/// 定义种类（对应 LSP CompletionItemKind / 跳转目标）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefKind {
    /// 顶层 / module 内的 `function name(...)`
    Func,
    /// `type name = struct ... end`
    Type,
    /// 函数体内的 `local ...` 绑定
    Local,
    /// 函数签名里的形参
    Param,
}

/// 一条索引到的定义。
#[derive(Debug, Clone)]
pub struct Def {
    pub name: String,
    pub kind: DefKind,
    /// 1-based 行列、字节列（与编译器内部 Pos 一致）
    pub pos: Pos,
    /// 仅 Func 有意义：`export function`（模块对外导出）；其余恒为 false
    pub exported: bool,
}

/// 一个函数的词法作用域：起止行、形参、体内局部绑定。
#[derive(Debug, Clone)]
pub struct FuncScope {
    pub name: String,
    pub start_line: u32,
    pub end_line: u32,
    pub params: Vec<String>,
    pub locals: Vec<String>,
}

/// 单个源文件的索引结果。
#[derive(Debug, Clone)]
pub struct Index {
    pub defs: Vec<Def>,
    pub funcs: Vec<FuncScope>,
}

// ---------------- 位置换算 ----------------

/// 一个码元（UTF-16 code unit）长度：BMP 内 1，补充平面（emoji 等）2。
pub fn utf16_len(c: char) -> u32 {
    if (c as u32) <= 0xFFFF {
        1
    } else {
        2
    }
}

/// 行表：每行记录起始字节偏移与去掉换行符的文本。
pub struct LineMap {
    lines: Vec<(usize, String)>,
}

impl LineMap {
    pub fn new(src: &str) -> Self {
        let mut lines = Vec::new();
        let mut start = 0usize;
        for line in src.split_inclusive('\n') {
            let text = line.trim_end_matches('\n').trim_end_matches('\r').to_string();
            lines.push((start, text));
            start += line.len();
        }
        if lines.is_empty() {
            lines.push((0, String::new()));
        }
        Self { lines }
    }

    /// 0-based 行的起始字节偏移；行号越界返回 None。
    pub fn line_start(&self, line: u32) -> Option<usize> {
        self.lines.get(line as usize).map(|(s, _)| *s)
    }

    /// LSP 0-based 行 + UTF-16 码元列 → 源码字节偏移。
    /// 行号越界返回 None；列超出本行长度时落到行尾。
    pub fn offset_at(&self, line: u32, character: u32) -> Option<usize> {
        let (start, text) = self.lines.get(line as usize)?;
        let mut off = *start;
        let mut cp = 0u32;
        for c in text.chars() {
            if cp >= character {
                break;
            }
            cp += utf16_len(c);
            off += c.len_utf8();
        }
        Some(off)
    }

    /// 源码字节偏移 → LSP (0-based 行, UTF-16 码元列)。偏移越界时夹到末行末尾。
    pub fn lsp_pos(&self, offset: usize) -> (u32, u32) {
        let offset = offset.min(self.lines.last().map(|(s, t)| s + t.len()).unwrap_or(0));
        let li = self
            .lines
            .iter()
            .position(|(s, _)| *s > offset)
            .map(|p| p - 1)
            .unwrap_or(self.lines.len() - 1);
        let (start, text) = &self.lines[li];
        let mut col = 0u32;
        let mut o = *start;
        for c in text.chars() {
            if o >= offset {
                break;
            }
            col += utf16_len(c);
            o += c.len_utf8();
        }
        (li as u32, col)
    }
}

// ---------------- 光标处标识符 ----------------

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// 从字节偏移处提取光标下的标识符，返回 (名字, 起始偏移, 结束偏移)。
/// 偏移落在标识符间隙时回退到前一个字符；两侧都不是标识符则返回 None。
pub fn ident_at(src: &str, off: usize) -> Option<(String, usize, usize)> {
    let bytes = src.as_bytes();
    let mut at = off.min(bytes.len());
    if at > 0 && !is_ident_byte(bytes[at]) {
        at -= 1;
    }
    if at >= bytes.len() || !is_ident_byte(bytes[at]) {
        return None;
    }
    let mut start = at;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = at;
    while end < bytes.len() && is_ident_byte(bytes[end]) {
        end += 1;
    }
    let s = std::str::from_utf8(&bytes[start..end]).ok()?;
    Some((s.to_string(), start, end))
}

// ---------------- 索引构建 ----------------

/// 词法层扫描：函数定义、类型定义、local 绑定、形参。
/// 语法过不了的文件也尽量给一个残缺索引（局部变量拿不到就少给）。
pub fn build(src: &str) -> Index {
    let toks = match crate::lexer::lex(src) {
        Ok(t) => t,
        Err(_) => {
            return Index {
                defs: Vec::new(),
                funcs: Vec::new(),
            };
        }
    };

    let mut defs: Vec<Def> = Vec::new();
    let mut funcs: Vec<FuncScope> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    // 闭包字面量（`function (...) ... end`）不进函数栈；它自己的 `end` 先消费闭包深度，
    // 避免把外层函数作用域提前收束。
    let mut closure_depth: usize = 0;

    let mut i = 0;
    while i < toks.len() {
        match &toks[i].tok {
            Tok::Kw(Kw::Function) => {
                // `function name (` 是定义；`function (` 直接跟左括号是匿名闭包
                let def = match (toks.get(i + 1), toks.get(i + 2)) {
                    (Some(a), Some(b)) => {
                        matches!(a.tok, Tok::Name(_)) && matches!(b.tok, Tok::Sym(Sym::LParen))
                    }
                    _ => false,
                };
                if def {
                    let name = match &toks[i + 1].tok {
                        Tok::Name(n) => n.clone(),
                        _ => String::new(),
                    };
                    let pos = toks[i + 1].pos;
                    // `export` 紧邻 `function`（模块块内导出）；闭包与顶层普通 function 均为 false
                    let exported = i > 0 && matches!(toks[i - 1].tok, Tok::Kw(Kw::Export));
                    // 形参：左括号到右括号之间的 Name
                    let mut params = Vec::new();
                    let mut j = i + 3;
                    while j < toks.len() && !matches!(toks[j].tok, Tok::Sym(Sym::RParen)) {
                        if let Tok::Name(n) = &toks[j].tok {
                            defs.push(Def {
                                name: n.clone(),
                                kind: DefKind::Param,
                                pos: toks[j].pos,
                                exported: false,
                            });
                            params.push(n.clone());
                        }
                        j += 1;
                    }
                    defs.push(Def {
                        name: name.clone(),
                        kind: DefKind::Func,
                        pos,
                        exported,
                    });
                    funcs.push(FuncScope {
                        name,
                        start_line: pos.line,
                        end_line: u32::MAX,
                        params,
                        locals: Vec::new(),
                    });
                    stack.push(funcs.len() - 1);
                } else {
                    closure_depth += 1;
                }
            }
            Tok::Kw(Kw::Type) => {
                if let Some(a) = toks.get(i + 1) {
                    if let Tok::Name(n) = &a.tok {
                        defs.push(Def {
                            name: n.clone(),
                            kind: DefKind::Type,
                            pos: a.pos,
                            exported: false,
                        });
                    }
                }
            }
            Tok::Kw(Kw::Local) => {
                let mut j = i + 1;
                while j < toks.len() {
                    match &toks[j].tok {
                        Tok::Name(n) => {
                            defs.push(Def {
                                name: n.clone(),
                                kind: DefKind::Local,
                                pos: toks[j].pos,
                                exported: false,
                            });
                            if let Some(&fi) = stack.last() {
                                funcs[fi].locals.push(n.clone());
                            }
                            j += 1;
                        }
                        Tok::Sym(Sym::Comma) => j += 1,
                        _ => break,
                    }
                }
            }
            Tok::Kw(Kw::End) => {
                if closure_depth > 0 {
                    closure_depth -= 1;
                } else if let Some(fi) = stack.pop() {
                    funcs[fi].end_line = toks[i].pos.line;
                }
            }
            _ => {}
        }
        i += 1;
    }

    Index { defs, funcs }
}

/// 找光标所在行所属的函数作用域（起止行之间最后一个匹配的函数）。
pub fn scope_at<'a>(idx: &'a Index, line: u32) -> Option<&'a FuncScope> {
    idx.funcs
        .iter()
        .filter(|f| f.start_line <= line && line <= f.end_line)
        .last()
}
