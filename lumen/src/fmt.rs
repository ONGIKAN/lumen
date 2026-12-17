//! `lumen fmt` —— 只做"不改变语义"的规范化排版。
//!
//! 明确的能力边界（写进文档，不假装是 gofmt）：
//!   - 按块深度重排行首缩进（2 空格一格）
//!   - 去掉行尾空白
//!   - 连续空行最多留 1 行
//!   - 文件末尾恰好一个换行
//!
//! 不做的事：不重排行内的空格、不拆合行、不调整 `;`。原因是
//! 行内改写必须区分"字符串里的逗号"和语法逗号，收益不足以承担风险。
//!
//! 缩进基于**词法层**统计，不用 AST：AST 拿不到"这一行是不是 end 开头"的原始位置，
//! 而格式化恰恰最需要行位置。

use crate::token::{Kw, Tok};

/// 统计每一行的"打开块"与"关闭块"次数
fn scan(src: &str) -> Option<Vec<(usize, usize)>> {
    let toks = crate::lexer::lex(src).ok()?;
    let last_line = src.lines().count().max(1);
    let mut per: Vec<(usize, usize)> = vec![(0, 0); last_line + 1];
    for t in &toks {
        let ln = t.pos.line as usize;
        if ln == 0 || ln > last_line {
            continue;
        }
        let slot = &mut per[ln];
        match &t.tok {
            Tok::Kw(Kw::Function) | Tok::Kw(Kw::If) | Tok::Kw(Kw::While) => slot.0 += 1,
            Tok::Kw(Kw::For) | Tok::Kw(Kw::Parfor) => slot.0 += 1,
            Tok::Kw(Kw::Module) | Tok::Kw(Kw::Type) => slot.0 += 1,
            Tok::Kw(Kw::End) => slot.1 += 1,
            _ => {}
        }
    }
    Some(per)
}

/// 行首是否以 `end` 开头（用于把 end 对齐到上一层）
fn line_starts_with_end(src: &str, line_no: usize) -> bool {
    if let Some(l) = src.lines().nth(line_no.saturating_sub(1)) {
        let t = l.trim_start();
        t == "end" || t.starts_with("end;") || t.starts_with("end ") || t.starts_with("end,")
    } else {
        false
    }
}

pub fn format_src(src: &str) -> String {
    let per = match scan(src) {
        Some(p) => p,
        // 词法都过不了就没有"格式"可言，原样返回，交给 check 报错
        None => return src.to_string(),
    };
    let mut out = String::new();
    let mut depth: i64 = 0;
    let mut blank_run = 0usize;
    for (i, raw) in src.lines().enumerate() {
        let ln = i + 1;
        let trimmed_end = raw.trim_end();
        if trimmed_end.trim().is_empty() {
            blank_run += 1;
            if blank_run > 1 {
                continue;
            }
            out.push('\n');
            continue;
        }
        blank_run = 0;
        let (opens, closes) = per.get(ln).copied().unwrap_or((0, 0));
        let starts_end = line_starts_with_end(src, ln);
        let lead_close = if starts_end { 1 } else { 0 };
        let indent = (depth - lead_close).max(0) as usize;
        out.push_str(&"  ".repeat(indent));
        out.push_str(trimmed_end.trim_start());
        out.push('\n');
        depth += opens as i64 - closes as i64;
        if depth < 0 {
            depth = 0;
        }
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// 只检查不写：返回需要改动的行数（0 表示已经是规范格式）
pub fn diff_lines(src: &str) -> usize {
    let f = format_src(src);
    if f == src {
        return 0;
    }
    let a: Vec<&str> = src.lines().collect();
    let b: Vec<&str> = f.lines().collect();
    let mut n = 0;
    for i in 0..a.len().max(b.len()) {
        if a.get(i) != b.get(i) {
            n += 1;
        }
    }
    n
}