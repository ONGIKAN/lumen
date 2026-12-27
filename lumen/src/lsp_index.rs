//! LSP 索引：从源码文本（走词法 token 流）提取函数、类型、局部变量与形参，
//! 并做 LSP 位置（0-based 行、0-based UTF-16 码元列）与源码字节位置之间的换算。
//!
//! 设计约束：
//!   - 不改 parser/checker 的语义；AST 本身不带 token 位置，这里在词法层做低成本扫描，
//!     拿不到精确作用域时宁可少给，也不假装。
//!   - 编译器内部 `Pos` 是 1-based 行列、列按 UTF-8 字节计；LSP 是 0-based、列按 UTF-16。
//!     两套坐标的往返全部集中在本模块的 [`LineMap`] 上。

use crate::token::{Kw, Pos, Sym, Tok, Token};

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

// ---------------- 文档大纲 textDocument/documentSymbol ----------------

/// 大纲符号种类（LSP DocumentSymbol kind 映射见 `lsp.rs`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineKind {
    /// `function name(...) ... end`
    Func,
    /// `type Name = struct ... end`
    Struct,
    /// `extern ["lib"] fn name(...) : T`（无函数体）
    Extern,
    /// 结构体字段
    Field,
}

/// 一条大纲符号。位置口径与 [`Def`] 一致：`Pos` 是 1-based 行列、列按 UTF-8 字节计。
#[derive(Debug, Clone)]
pub struct OutlineSymbol {
    pub name: String,
    pub kind: OutlineKind,
    /// 名字所在 token 的位置（selectionRange 用）
    pub name_pos: Pos,
    /// 整个符号起始 token 的位置（function/type/extern 关键字）
    pub start_pos: Pos,
    /// 整个符号结束 token 的位置（function/struct 的 `end`；extern 为签名末 token）
    pub end_pos: Pos,
    /// 结束 token 的 UTF-8 长度（`end` 为 3）
    pub end_len: u32,
    pub children: Vec<OutlineSymbol>,
}

fn tok_len(t: &Tok) -> u32 {
    match t {
        Tok::Name(n) => n.len() as u32,
        Tok::Kw(k) => k.text().len() as u32,
        Tok::Sym(s) => s.text().len() as u32,
        Tok::Int(v) => v.to_string().len() as u32,
        Tok::Float(v) => format!("{}", v).len() as u32,
        Tok::Str(b) => b.len() as u32,
        Tok::Eof => 0,
    }
}

/// 语句级开头关键字：extern 签名扫描遇到它即停，不把后续函数体算进来。
fn is_stmt_opener(k: Kw) -> bool {
    matches!(
        k,
        Kw::Function
            | Kw::Type
            | Kw::Extern
            | Kw::End
            | Kw::If
            | Kw::While
            | Kw::For
            | Kw::Parfor
            | Kw::Module
            | Kw::Local
            | Kw::Return
            | Kw::Break
            | Kw::Continue
            | Kw::Import
            | Kw::Export
    )
}

struct OutlineFrame {
    /// 符号帧：out 下标；`None` 表示闭包 / if / 循环等普通块帧（不出大纲）。
    idx: Option<usize>,
    is_struct: bool,
}

/// 词法层扫描：顶层 function / struct / extern，结构体字段作为 children。
///
/// 语法过不了的文件返回空向量；被 import 进来的文件符号不在这里出现（大纲是单文件视图）。
pub fn build_outline(src: &str) -> Vec<OutlineSymbol> {
    let toks = match crate::lexer::lex(src) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };

    let mut out: Vec<OutlineSymbol> = Vec::new();
    let mut stack: Vec<OutlineFrame> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        match &t.tok {
            Tok::Kw(Kw::Function) => {
                let def = matches!(toks.get(i + 1), Some(a) if matches!(a.tok, Tok::Name(_)))
                    && matches!(toks.get(i + 2), Some(b) if matches!(b.tok, Tok::Sym(Sym::LParen)));
                if def {
                    let name = match &toks[i + 1].tok {
                        Tok::Name(n) => n.clone(),
                        _ => String::new(),
                    };
                    out.push(OutlineSymbol {
                        name,
                        kind: OutlineKind::Func,
                        name_pos: toks[i + 1].pos,
                        start_pos: t.pos,
                        end_pos: t.pos,
                        end_len: 3,
                        children: Vec::new(),
                    });
                    stack.push(OutlineFrame {
                        idx: Some(out.len() - 1),
                        is_struct: false,
                    });
                } else {
                    // 匿名闭包：普通块帧，自己的 `end` 自己收束。
                    stack.push(OutlineFrame { idx: None, is_struct: false });
                }
            }
            Tok::Kw(Kw::Type) => {
                if let Some(a) = toks.get(i + 1) {
                    if let Tok::Name(n) = &a.tok {
                        out.push(OutlineSymbol {
                            name: n.clone(),
                            kind: OutlineKind::Struct,
                            name_pos: a.pos,
                            start_pos: t.pos,
                            end_pos: t.pos,
                            end_len: 3,
                            children: Vec::new(),
                        });
                        stack.push(OutlineFrame {
                            idx: Some(out.len() - 1),
                            is_struct: true,
                        });
                    }
                }
            }
            // if / while / for / parfor 块：普通块帧，不进大纲。
            Tok::Kw(Kw::If) | Tok::Kw(Kw::While) | Tok::Kw(Kw::For) | Tok::Kw(Kw::Parfor) => {
                stack.push(OutlineFrame { idx: None, is_struct: false });
            }
            Tok::Kw(Kw::Extern) => {
                // `extern ["lib"] fn name(...) : T`：无 body，帧不入栈。
                let mut name: Option<String> = None;
                let mut name_pos: Option<Pos> = None;
                let mut end_tok: Option<&Token> = None;
                let mut j = i + 1;
                while j < toks.len() {
                    if let Tok::Kw(Kw::Fn) = &toks[j].tok {
                        if let Some(a) = toks.get(j + 1) {
                            if let Tok::Name(n) = &a.tok {
                                name = Some(n.clone());
                                name_pos = Some(a.pos);
                                end_tok = Some(a);
                            }
                        }
                        // 吃到签名末 token：跳过参数表括号与返回类型；遇到下一个语句开头关键字或 Eof 即停。
                        let mut k = j + 2;
                        let mut depth = 0i32;
                        while k < toks.len() {
                            match &toks[k].tok {
                                Tok::Eof => break,
                                Tok::Kw(k2) if is_stmt_opener(*k2) => break,
                                Tok::Sym(Sym::LParen) => depth += 1,
                                Tok::Sym(Sym::RParen) => {
                                    depth -= 1;
                                    end_tok = Some(&toks[k]);
                                    if depth < 0 {
                                        break;
                                    }
                                }
                                _ if depth == 0 => end_tok = Some(&toks[k]),
                                _ => {}
                            }
                            k += 1;
                        }
                        break;
                    }
                    j += 1;
                }
                if let Some(nm) = name {
                    let ep = end_tok.unwrap_or(&toks[i]);
                    out.push(OutlineSymbol {
                        name: nm,
                        kind: OutlineKind::Extern,
                        name_pos: name_pos.unwrap_or(ep.pos),
                        start_pos: t.pos,
                        end_pos: ep.pos,
                        end_len: tok_len(&ep.tok),
                        children: Vec::new(),
                    });
                }
            }
            Tok::Kw(Kw::End) => {
                match stack.pop() {
                    Some(OutlineFrame { idx: Some(idx), .. }) => {
                        out[idx].end_pos = t.pos;
                        out[idx].end_len = 3;
                    }
                    // 普通块帧（闭包 / if / 循环）：直接丢弃；栈空的 unmatched end 跳过。
                    _ => {}
                }
            }
            _ => {
                // 结构体字段：Name 紧跟 `:` 即字段名；类型名在 `:` 之后，不会被误判。
                if let Some(fr) = stack.last() {
                    if fr.is_struct {
                        if let Tok::Name(nm) = &t.tok {
                            if matches!(toks.get(i + 1), Some(a) if matches!(a.tok, Tok::Sym(Sym::Colon))) {
                                // 字段类型扫描：只覆盖该字段声明本身。
                                // 边界（括号深度 0）：逗号 / `end` / 下一个兄弟字段
                                // （Name 紧跟 `:`）/ 语句开头关键字 / EOF。
                                // 括号内的逗号（`fn(a, b) -> T`、`map[K, V]`）不算边界。
                                let mut k = i + 2;
                                let mut depth: i32 = 0;
                                let mut last: Option<&Token> = None;
                                while k < toks.len() {
                                    match &toks[k].tok {
                                        Tok::Eof => break,
                                        Tok::Kw(Kw::End) if depth == 0 => break,
                                        Tok::Sym(Sym::Comma) if depth == 0 => break,
                                        Tok::Sym(Sym::LParen)
                                        | Tok::Sym(Sym::LBracket)
                                        | Tok::Sym(Sym::LBrace) => {
                                            depth += 1;
                                            last = Some(&toks[k]);
                                            k += 1;
                                        }
                                        Tok::Sym(Sym::RParen)
                                        | Tok::Sym(Sym::RBracket)
                                        | Tok::Sym(Sym::RBrace) => {
                                            depth -= 1;
                                            last = Some(&toks[k]);
                                            k += 1;
                                        }
                                        Tok::Name(_) if depth == 0 => {
                                            if matches!(toks.get(k + 1), Some(a) if matches!(a.tok, Tok::Sym(Sym::Colon))) {
                                                break;
                                            }
                                            last = Some(&toks[k]);
                                            k += 1;
                                        }
                                        Tok::Kw(k2) if depth == 0 && is_stmt_opener(*k2) => break,
                                        _ => {
                                            last = Some(&toks[k]);
                                            k += 1;
                                        }
                                    }
                                }
                                let ep = last.unwrap_or(&toks[i + 1]);
                                out[fr.idx.expect("符号帧才有 children")].children.push(OutlineSymbol {
                                    name: nm.clone(),
                                    kind: OutlineKind::Field,
                                    name_pos: t.pos,
                                    start_pos: t.pos,
                                    end_pos: ep.pos,
                                    end_len: tok_len(&ep.tok),
                                    children: Vec::new(),
                                });
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

// ---------------- 折叠区间 textDocument/foldingRange ----------------

/// 一条折叠区间。行列口径：0-based 行、UTF-16 码元列；列由 `lsp.rs` 经 `LineMap` 换算。
#[derive(Debug, Clone)]
pub struct Fold {
    pub start_line: u32,
    pub end_line: u32,
    pub start_pos: Pos,
    pub end_pos: Pos,
    pub end_len: u32,
    /// LSP FoldingRangeKind：`comment` / `imports` / `region`；其余为 None。
    pub kind: Option<String>,
}

/// 词法层扫描折叠区间：函数体、if/elseif/else 分支体、while/for/for-in/parfor 体、
/// 多行块注释、≥2 行的连续 import 段。空文件返回空向量。
pub fn build_folds(src: &str) -> Vec<Fold> {
    let mut folds: Vec<Fold> = Vec::new();
    let toks = match crate::lexer::lex(src) {
        Ok(t) => t,
        Err(_) => return folds,
    };

    // ---- 1. 语句级折叠：函数 / 条件分支 / 循环体 ----
    struct BlockFrame {
        kind: BlockKind,
        /// opener（function/if/while/for/parfor）位置
        start_pos: Pos,
        /// 帧内闭包字面量深度：闭包自己的 `end` 先消费这里，不提前收束外层。
        closure: usize,
        /// 分支标记：then/elseif/else 及其位置，用于切分分支体
        markers: Vec<(ArmMark, Pos)>,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BlockKind {
        Func,
        If,
        Loop,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ArmMark {
        Then,
        Elseif,
        Else,
    }

    let mut stack: Vec<BlockFrame> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let line0 = t.pos.line.saturating_sub(1);
        match &t.tok {
            Tok::Kw(Kw::Function) => {
                let def = matches!(toks.get(i + 1), Some(a) if matches!(a.tok, Tok::Name(_)))
                    && matches!(toks.get(i + 2), Some(b) if matches!(b.tok, Tok::Sym(Sym::LParen)));
                if def {
                    stack.push(BlockFrame {
                        kind: BlockKind::Func,
                        start_pos: t.pos,
                        closure: 0,
                        markers: Vec::new(),
                    });
                } else if let Some(fr) = stack.last_mut() {
                    // 匿名闭包：随外层帧一起收尾，不单独成帧
                    fr.closure += 1;
                }
            }
            Tok::Kw(Kw::If) => stack.push(BlockFrame {
                kind: BlockKind::If,
                start_pos: t.pos,
                closure: 0,
                markers: Vec::new(),
            }),
            Tok::Kw(Kw::While) | Tok::Kw(Kw::For) | Tok::Kw(Kw::Parfor) => stack.push(BlockFrame {
                kind: BlockKind::Loop,
                start_pos: t.pos,
                closure: 0,
                markers: Vec::new(),
            }),
            Tok::Kw(Kw::Then) => {
                if let Some(fr) = stack.last_mut() {
                    fr.markers.push((ArmMark::Then, t.pos));
                }
            }
            Tok::Kw(Kw::Elseif) => {
                if let Some(fr) = stack.last_mut() {
                    fr.markers.push((ArmMark::Elseif, t.pos));
                }
            }
            Tok::Kw(Kw::Else) => {
                if let Some(fr) = stack.last_mut() {
                    fr.markers.push((ArmMark::Else, t.pos));
                }
            }
            Tok::Kw(Kw::End) => {
                if stack.last().map(|f| f.closure > 0).unwrap_or(false) {
                    stack.last_mut().expect("帧存在").closure -= 1;
                    i += 1;
                    continue;
                }
                let Some(fr) = stack.pop() else {
                    //  unmatched `end`（如结构体闭合 end）：跳过，不中断后续扫描
                    i += 1;
                    continue;
                };
                let end_line0 = line0;
                match fr.kind {
                    BlockKind::Func | BlockKind::Loop => {
                        if fr.start_pos.line.saturating_sub(1) <= end_line0 {
                            folds.push(Fold {
                                start_line: fr.start_pos.line.saturating_sub(1),
                                end_line: end_line0,
                                start_pos: fr.start_pos,
                                end_pos: t.pos,
                                end_len: 3,
                                kind: None,
                            });
                        }
                    }
                    BlockKind::If => {
                        // 切分分支体：每个 Then 臂 / Else 臂折叠到下一个标记前一行。
                        let mut prev: Option<(ArmMark, Pos)> = None;
                        let mut arms: Vec<(Pos, Pos, u32)> = Vec::new();
                        for m in &fr.markers {
                            match m.0 {
                                ArmMark::Then => {
                                    prev = Some(*m);
                                }
                                ArmMark::Elseif | ArmMark::Else => {
                                    if let Some((_, pp)) = prev {
                                        arms.push((pp, m.1, 0));
                                    }
                                    prev = Some(*m);
                                }
                            }
                        }
                        if let Some((_, pp)) = prev {
                            arms.push((pp, t.pos, 3));
                        }
                        for (sp, ep, elen) in arms {
                            let sl = sp.line.saturating_sub(1);
                            let el = if elen == 0 {
                                ep.line.saturating_sub(1)
                            } else {
                                ep.line.saturating_sub(1)
                            };
                            if sl <= el {
                                folds.push(Fold {
                                    start_line: sl,
                                    end_line: el,
                                    start_pos: sp,
                                    end_pos: ep,
                                    end_len: elen,
                                    kind: None,
                                });
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }

    // ---- 2. 多行块注释：按行扫描 `--[[ ... ]]`（字符串内的 `--[[` 不识别，见报告坑位） ----
    let mut open_line: Option<u32> = None;
    for (li, line) in src.split_inclusive('\n').enumerate() {
        let trimmed = line.trim_start();
        let open_idx = trimmed.find("--[[");
        if open_line.is_none() {
            if let Some(oi) = open_idx {
                let after = &trimmed[oi + 4..];
                if !after.contains("]]") {
                    open_line = Some(li as u32);
                }
            }
        } else if line.contains("]]") {
            let s = open_line.unwrap();
            let e = li as u32;
            if e > s {
                folds.push(Fold {
                    start_line: s,
                    end_line: e,
                    start_pos: Pos::new(s + 1, 1),
                    end_pos: Pos::new(e + 1, 1),
                    end_len: 0,
                    kind: Some("comment".into()),
                });
            }
            open_line = None;
        }
    }

    // ---- 3. 连续 import 段（≥2 行才折叠） ----
    let mut run_start: Option<u32> = None;
    let mut run_end: Option<u32> = None;
    let flush = |folds: &mut Vec<Fold>, s: Option<u32>, e: Option<u32>| {
        if let (Some(s), Some(e)) = (s, e) {
            if e > s {
                folds.push(Fold {
                    start_line: s,
                    end_line: e,
                    start_pos: Pos::new(s + 1, 1),
                    end_pos: Pos::new(e + 1, 1),
                    end_len: 0,
                    kind: Some("imports".into()),
                });
            }
        }
    };
    for (li, line) in src.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("import ") || trimmed == "import" {
            match run_start {
                None => {
                    run_start = Some(li as u32);
                    run_end = Some(li as u32);
                }
                Some(_) => run_end = Some(li as u32),
            }
        } else if !trimmed.is_empty() {
            flush(&mut folds, run_start, run_end);
            run_start = None;
            run_end = None;
        }
    }
    flush(&mut folds, run_start, run_end);

    folds
}
