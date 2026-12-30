//! `lumen fmt` —— 只做"不改变语义"的规范化排版。
//!
//! 能力边界（同步写进 docs/Lumen-使用手册.md §14.3）：
//!   - 按块深度重排行首缩进（2 空格一格）
//!   - 去掉行尾空白
//!   - 连续空行最多留 1 行；文件末尾恰好一个换行
//!   - 行内空格规范化（保守集合）：
//!       * 二元/赋值运算符两侧各一个空格：`+ - * / % == != < <= > >= .. =`，以及 `and` / `or`
//!       * 泛型声明 / 类型实参表的 `<…>` 紧贴名字、内侧不留空格：`id<T, U>`、`Box<int>`；
//!         仅在明确的声明 / 类型位置认定 `<` 为开括号，表达式位置的 `<` / `>` 仍按比较运算符
//!       * 逗号后一个空格、逗号前无空格；分号后同行另一条语句时一个空格，行尾无空格
//!       * 函数调用 `f(` 之间不留空格；`if` / `while` / `for` / `parfor` 后一个空格
//!       * `[` `]` 内侧不留空格（数组字面量与下标）
//!       * 成员访问 `.` 两侧不留空格；类型标注 `:` 前无空格、后一个空格；函数类型 `->` 两侧各一个空格
//!       * 前缀一元 `-`、`#` 后不留空格；`not` 后保留一个空格（避免贴成标识符）
//!       * 行尾注释 `--` 前至少两个空格，注释内容原样保留
//!
//! 安全策略：行内改写基于 lexer 给出的 token 位置（行/列）还原每个 token 的原始
//! 文本区间；任何一行出现下列情况之一，整行原样跳过，不做任何行内改动：
//!   - 词法或语法解析失败；
//!   - 行位于块注释 `--[[ ... ]]` 内部，或本行含有块注释；
//!   - 字符串未闭合，或源码里存在 token 区间覆盖不到的非空白字符；
//!   - token 起始位置 / 文本与源码对不上。
//! 宁可不改，不许改错。被跳过的行保持原样，`--check` 也不计为差异。
//!
//! 注意：词法层不保留 `--` 注释 token，注释位置由与 lexer 同构的逐行扫描识别；
//! 缩进同样基于词法层统计，不用 AST（AST 拿不到"这一行是不是 end 开头"的原始位置）。

use crate::token::{Kw, Sym, Tok, Token};

/// 行首关键字种类：用于决定本行是否先回退一层缩进。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Lead {
    /// 普通行
    Normal = 0,
    /// `end` 开头：本行对齐到上一层，且本行结束后深度真正减一。
    End = 1,
    /// `elseif` / `else` 开头：与对应 `if` 同层对齐；本行结束后深度不变，
    /// 后续分支体仍回到 `if` 块内部这一层。
    Alt = 2,
}

/// 统计每一行的"打开块"与"关闭块"次数，以及行首关键字种类。
fn scan(src: &str, toks: &[Token]) -> (Vec<(usize, usize)>, Vec<Lead>) {
    let last_line = src.lines().count().max(1);
    let mut per: Vec<(usize, usize)> = vec![(0, 0); last_line + 1];
    let mut lead: Vec<Lead> = vec![Lead::Normal; last_line + 1];
    let mut seen: Vec<bool> = vec![false; last_line + 1];
    for t in toks {
        let ln = t.pos.line as usize;
        if ln == 0 || ln > last_line {
            continue;
        }
        if !seen[ln] {
            seen[ln] = true;
            lead[ln] = match kw(t) {
                Some(Kw::End) => Lead::End,
                Some(Kw::Elseif) | Some(Kw::Else) => Lead::Alt,
                _ => Lead::Normal,
            };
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
    (per, lead)
}

/// 逐行扫描得到的行级信息
struct LineScan {
    /// 行尾行注释 `--` 的起始字节下标（含）；没有则为整行长度
    line_comment: usize,
    /// 本行必须整行原样跳过（块注释、未闭合字符串、无法判定）
    skip: bool,
}

/// 与 lexer 同构的逐行扫描：定位行注释、识别块注释与未闭合字符串。
/// 只用于决定"这一行能不能安全做行内改写"，不产出语法结论。
fn scan_lines(src: &str) -> Vec<LineScan> {
    let mut out = Vec::new();
    let mut block_open = false;
    for raw in src.lines() {
        let b = raw.as_bytes();
        let mut i = 0usize;
        let mut line_comment = b.len();
        let mut skip = block_open;

        if block_open {
            match find_bytes(b, b"]]") {
                Some(j) => {
                    block_open = false;
                    i = j + 2;
                }
                None => {
                    out.push(LineScan {
                        line_comment: 0,
                        skip: true,
                    });
                    continue;
                }
            }
        }

        while i < b.len() {
            match b[i] {
                b'"' | b'\'' => {
                    let q = b[i];
                    let mut j = i + 1;
                    let mut closed = false;
                    while j < b.len() {
                        match b[j] {
                            b'\\' => j += 2,
                            x if x == q => {
                                j += 1;
                                closed = true;
                                break;
                            }
                            _ => j += 1,
                        }
                    }
                    if !closed {
                        skip = true;
                        break;
                    }
                    i = j;
                }
                b'-' if i + 1 < b.len() && b[i + 1] == b'-' => {
                    // 块注释：保守起见，整行跳过（含同一行内闭合的情况）
                    if i + 3 < b.len() && b[i + 2] == b'[' && b[i + 3] == b'[' {
                        block_open = true;
                        skip = true;
                        break;
                    }
                    line_comment = i;
                    break;
                }
                _ => i += 1,
            }
        }

        out.push(LineScan {
            line_comment,
            skip,
        });
    }
    out
}

fn find_bytes(b: &[u8], pat: &[u8]) -> Option<usize> {
    b.windows(pat.len()).position(|w| w == pat)
}

/// 按 lexer 的数字文法扫描数字字面量终点（与 lexer.rs::number 同构）
fn scan_number(b: &[u8], s: usize) -> Option<usize> {
    let mut e = s;
    if e + 1 < b.len() && b[e] == b'0' && (b[e + 1] == b'x' || b[e + 1] == b'X') {
        e += 2;
        let start = e;
        while e < b.len() && b[e].is_ascii_hexdigit() {
            e += 1;
        }
        return if e == start { None } else { Some(e) };
    }
    while e < b.len() && b[e].is_ascii_digit() {
        e += 1;
    }
    if e < b.len() && b[e] == b'.' && e + 1 < b.len() && b[e + 1].is_ascii_digit() {
        e += 1;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
    }
    if e < b.len() && (b[e] == b'e' || b[e] == b'E') {
        let save = e;
        e += 1;
        if e < b.len() && (b[e] == b'+' || b[e] == b'-') {
            e += 1;
        }
        let start = e;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e == start {
            e = save;
        }
    }
    if e == s {
        None
    } else {
        Some(e)
    }
}

/// 计算 token 在本行源码中的原始字节区间 [start, end)；对不上则返回 None。
/// 字符串/数字解码后无法从 token 完全还原，因此直接在源码里按引号 / 数字边界扫描。
fn token_span(line: &str, t: &Token) -> Option<(usize, usize)> {
    let b = line.as_bytes();
    let s = t.pos.col as usize - 1;
    if s >= b.len() {
        return None;
    }
    let end = match &t.tok {
        Tok::Sym(sym) => {
            let e = s + sym.text().len();
            if &b[s..e] != sym.text().as_bytes() {
                return None;
            }
            e
        }
        Tok::Kw(kw) => {
            let e = s + kw.text().len();
            if &b[s..e] != kw.text().as_bytes() {
                return None;
            }
            e
        }
        Tok::Name(n) => {
            let e = s + n.len();
            if &b[s..e] != n.as_bytes() {
                return None;
            }
            e
        }
        Tok::Int(_) | Tok::Float(_) => return scan_number(b, s).map(|e| (s, e)),
        Tok::Str(_) => {
            let q = b[s];
            if q != b'"' && q != b'\'' {
                return None;
            }
            let mut e = s + 1;
            let mut closed = false;
            while e < b.len() {
                match b[e] {
                    b'\\' => e += 2,
                    x if x == q => {
                        e += 1;
                        closed = true;
                        break;
                    }
                    _ => e += 1,
                }
            }
            if !closed {
                return None;
            }
            e
        }
        Tok::Eof => return None,
    };
    Some((s, end))
}

fn sym(t: &Token) -> Option<Sym> {
    match &t.tok {
        Tok::Sym(s) => Some(*s),
        _ => None,
    }
}

fn kw(t: &Token) -> Option<Kw> {
    match &t.tok {
        Tok::Kw(k) => Some(*k),
        _ => None,
    }
}

/// 二元 / 赋值运算符（不含一元 `-`，单独判定）
fn is_binop(t: &Token) -> bool {
    match sym(t) {
        Some(Sym::Plus | Sym::Star | Sym::Slash | Sym::Percent | Sym::Eq | Sym::Ne) => true,
        Some(Sym::Lt | Sym::Le | Sym::Gt | Sym::Ge | Sym::DotDot | Sym::Assign) => true,
        _ => matches!(kw(t), Some(Kw::And | Kw::Or)),
    }
}

/// 判断 `spans[k]` 这个 `<` 是否为泛型 / 类型实参表的开括号。
/// 只在不会出现在表达式位置的上下文认定：
///   - 声明位置：`function 名<...>` / `type 名<...>`（前面允许有 `export`）；
///   - 类型位置：`:` / `->` 之后类型名的 `<...>`。
/// 表达式位置（`=`、`(`、`,` 之后的比较式）一律不认；宁可不贴，也不许把比较式贴坏。
fn generic_open(spans: &[(usize, usize, &Token)], k: usize) -> bool {
    if sym(spans[k].2) != Some(Sym::Lt) {
        return false;
    }
    let Some(prev) = k.checked_sub(1).map(|i| spans[i].2) else {
        return false;
    };
    if !matches!(prev.tok, Tok::Name(_)) {
        return false;
    }
    let Some(prev2) = k.checked_sub(2).map(|i| spans[i].2) else {
        return false;
    };
    if matches!(kw(prev2), Some(Kw::Function | Kw::Type)) {
        return true;
    }
    if matches!(sym(prev2), Some(Sym::Colon | Sym::Arrow)) {
        return true;
    }
    // 表达式位置的泛型结构体字面量：`Name <类型列> {`，配对 `>` 紧跟 `{` 才认定，
    // 避免把 `a < b > c` 这类比较式误贴。
    if matches!(
        sym(prev2),
        Some(Sym::Assign | Sym::LParen | Sym::Comma | Sym::LBracket | Sym::LBrace)
    ) || matches!(kw(prev2), Some(Kw::Return))
    {
        if let Some(gt) = match_angle_close(spans, k) {
            if matches!(
                spans.get(gt + 1).map(|t| sym(t.2)),
                Some(Some(Sym::LBrace))
            ) {
                return true;
            }
        }
    }
    false
}

/// 从 `<` 开括号位置做深度配对，返回对应 `>` 的下标；配不平返回 None。
fn match_angle_close(spans: &[(usize, usize, &Token)], open: usize) -> Option<usize> {
    let mut depth: i32 = 1;
    let mut i = open + 1;
    while i < spans.len() {
        match sym(spans[i].2) {
            Some(Sym::Lt) => depth += 1,
            Some(Sym::Gt) => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// 能否作为一个表达式的结尾（用于区分一元 `-` 与二元 `-`）
fn ends_expr(t: &Token) -> bool {
    match &t.tok {
        Tok::Name(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) => true,
        Tok::Sym(s) => matches!(s, Sym::RParen | Sym::RBracket | Sym::RBrace),
        Tok::Kw(k) => matches!(k, Kw::True | Kw::False),
        _ => false,
    }
}

/// 右括号类闭合之后，与下一个 token 之间的分隔符
fn after_close_sep(next: &Token) -> &'static str {
    match sym(next) {
        Some(Sym::Comma | Sym::Semi | Sym::RParen | Sym::RBracket | Sym::RBrace) => "",
        Some(Sym::Dot | Sym::Arrow) => "",
        _ => " ",
    }
}

/// 相邻两个 token 之间的分隔符；`None` 表示规则未覆盖，保留原始空白。
/// `prev_unary` 仅在前一个 token 是 `-` 时有效：该 `-` 是否为一元负号。
/// `prev_gen` / `next_gen`：两端 token 是否属于泛型 / 类型实参表的开括号 `<` 或配对闭括号 `>`。
fn gap_between(
    prev: Option<&Token>,
    next: &Token,
    prev_unary: bool,
    prev_gen: bool,
    next_gen: bool,
) -> Option<&'static str> {
    let ns = sym(next);
    let ps = prev.and_then(sym);

    // 前缀 `#` 后不留空格。必须放在 `(` 分支之前，否则 `#([1, 2])` 会被插成 `# ([1, 2])`，
    // 与"前缀一元 `#` 后不留空格"的规则冲突（Wave-1 审查发现）。
    if ps == Some(Sym::Hash) {
        return Some("");
    }

    // 泛型 / 类型实参表：`<` 紧贴函数名 / 类型名，`<>` 内侧不留空格；
    // 表内逗号仍走"逗号后一个空格"的既有规则。
    if next_gen && ns == Some(Sym::Lt) {
        return Some("");
    }
    if prev_gen && ps == Some(Sym::Lt) {
        return Some("");
    }
    if next_gen && ns == Some(Sym::Gt) {
        return Some("");
    }
    if prev_gen && ps == Some(Sym::Gt) {
        return match ns {
            // `>` 后紧跟调用括号 / 下标 / 列表分隔符：不留空格
            Some(Sym::LParen | Sym::LBracket | Sym::Comma | Sym::RParen | Sym::RBracket | Sym::RBrace | Sym::Semi) => {
                Some("")
            }
            // `>` 后接 `=` / 比较运算符：交回下方二元运算符规则，两侧各一个空格
            _ => None,
        };
    }

    // 下一个 token 前的间隙
    match ns {
        Some(Sym::Comma) | Some(Sym::Semi) => return Some(""),
        Some(Sym::RParen | Sym::RBracket | Sym::RBrace) => return Some(""),
        Some(Sym::Dot) => return Some(""),
        // 函数类型的 `->`：两侧各一个空格（与文档口径 `fn(int) -> int` 一致）
        Some(Sym::Arrow) => return Some(" "),
        Some(Sym::Colon) => return Some(""),
        Some(Sym::LParen) => {
            // 调用 `f(`、函数类型 `fn(` 不留空格；其余（如 `if (`）保守留一个空格
            return match prev {
                Some(p) if matches!(p.tok, Tok::Name(_)) => Some(""),
                Some(p) if matches!(p.tok, Tok::Kw(Kw::Fn)) => Some(""),
                _ => Some(" "),
            };
        }
        Some(Sym::LBracket | Sym::LBrace) => {
            // 下标 / 访问链前不留空格；其余情形（赋值、逗号后）交回前侧规则
            return match prev {
                Some(p) if matches!(
                    p.tok,
                    Tok::Name(_) | Tok::Sym(Sym::RParen | Sym::RBracket | Sym::RBrace)
                ) =>
                {
                    Some("")
                }
                _ => None,
            };
        }
        _ => {}
    }
    // 前一个 token 后的间隙
    match ps {
        Some(Sym::Comma) => return Some(" "),
        Some(Sym::Semi) => return Some(" "),
        Some(Sym::LParen | Sym::LBracket | Sym::LBrace) => return Some(""),
        Some(Sym::Dot) => return Some(""),
        // 函数类型的 `->`：两侧各一个空格
        Some(Sym::Arrow) => return Some(" "),
        Some(Sym::Colon) => return Some(" "),
        Some(Sym::RParen | Sym::RBracket | Sym::RBrace) => return Some(after_close_sep(next)),
        _ => {}
    }
    // 前缀关键字后留一个空格（先于一元 `-` 判定，保证 `return -7` 不贴住）
    if matches!(kw(next), Some(Kw::If | Kw::While | Kw::For | Kw::Parfor)) {
        return Some(" ");
    }
    if matches!(
        prev.and_then(kw),
        Some(Kw::If | Kw::While | Kw::For | Kw::Parfor | Kw::Return | Kw::Local)
    ) {
        return Some(" ");
    }
    // 二元 / 赋值运算符（含 and/or、=）
    if is_binop(next) || prev.map(is_binop).unwrap_or(false) {
        return Some(" ");
    }
    // 一元前缀：`not` 后留一个空格（否则 `not false` 会贴成标识符）；`#` 后不留
    if prev.and_then(kw) == Some(Kw::Not) {
        return Some(" ");
    }
    // `-`：区分一元 / 二元；前一个 token 不能作表达式结尾时按一元处理
    let prev_is_expr_end = prev.map(ends_expr).unwrap_or(false);
    if ns == Some(Sym::Minus) {
        return Some(if prev_is_expr_end { " " } else { "" });
    }
    if ps == Some(Sym::Minus) {
        return Some(if prev_unary { "" } else { " " });
    }
    None
}

/// 对单行做行内规范化；无法安全改写时返回 None（调用方整行原样保留）。
fn normalize_line(raw: &str, toks: &[&Token], scan: &LineScan) -> Option<String> {
    if scan.skip {
        return None;
    }
    let b = raw.as_bytes();
    let code_end = scan.line_comment.min(b.len());

    // 1) 还原每个 token 的原始区间，并核对位置 / 文本一致
    let mut spans: Vec<(usize, usize, &Token)> = Vec::new();
    for t in toks {
        let (st, en) = match token_span(raw, t) {
            Some(v) => v,
            None => return None,
        };
        if en > code_end {
            // token 落进行注释区域，位置与扫描结果对不上
            return None;
        }
        spans.push((st, en, t));
    }

    // 2) 覆盖核对：代码区域里每个非空白字节都必须落在某个 token 区间内
    for idx in 0..code_end {
        if b[idx].is_ascii_whitespace() {
            continue;
        }
        if !spans.iter().any(|(s, e, _)| *s <= idx && idx < *e) {
            return None;
        }
    }

    // 3) 预判每个 `-` 是一元负号还是二元减号（依据左侧 token 能否作表达式结尾）
    let mut unary: Vec<bool> = vec![false; spans.len()];
    for (k, (_, _, t)) in spans.iter().enumerate() {
        if sym(t) == Some(Sym::Minus) {
            let left_end = k
                .checked_sub(1)
                .map(|p| ends_expr(spans[p].2))
                .unwrap_or(false);
            unary[k] = !left_end;
        }
    }

    // 3.5) 预判泛型 / 类型实参表的 `<` 与配对 `>`（行内按深度配对）；
    // 只有明确的声明 / 类型位置才算开括号，其余 `<` / `>` 仍按比较运算符处理。
    let mut gen_open: Vec<bool> = vec![false; spans.len()];
    let mut gen_close: Vec<bool> = vec![false; spans.len()];
    let mut depth: i32 = 0;
    for (k, (_, _, t)) in spans.iter().enumerate() {
        if sym(t) == Some(Sym::Lt) {
            if generic_open(&spans, k) {
                gen_open[k] = true;
                depth += 1;
            }
        } else if sym(t) == Some(Sym::Gt) && depth > 0 {
            gen_close[k] = true;
            depth -= 1;
        }
    }

    // 4) 按 token 序列重建代码，相邻 token 之间插入规则分隔符
    let mut out = String::new();
    for (k, (st, en, t)) in spans.iter().enumerate() {
        if k > 0 {
            let prev = spans[k - 1].2;
            let prev_gen = gen_open[k - 1] || gen_close[k - 1];
            let next_gen = gen_open[k] || gen_close[k];
            match gap_between(Some(prev), t, unary[k - 1], prev_gen, next_gen) {
                Some(sep) => out.push_str(sep),
                // 规则未覆盖：保留原始间隙（原间隙本就只有空白）
                None => {
                    let gap = &raw[spans[k - 1].1..*st];
                    out.push_str(gap);
                }
            }
        }
        out.push_str(&raw[*st..*en]);
    }

    // 5) 行尾注释原样保留；代码非空时注释前至少两个空格
    if code_end < b.len() {
        if !out.trim().is_empty() {
            out.push_str("  ");
        }
        out.push_str(&raw[code_end..]);
    }
    Some(out)
}

/// 把 lexer/parser 给出的 `SynError` 补成 CLI 报错行：`<file>:<line>:<col>: error[<code>]: <msg>`。
/// 行号 / 列号 / 错误码 / 文案全部沿用 `SynError` 原文，这里只补文件名前缀。
fn format_syn_error(file: &str, e: &crate::error::SynError) -> String {
    format!(
        "{}:{}:{}: error[{}]: {}",
        file, e.pos.line, e.pos.col, e.code, e.msg
    )
}

/// 严格入口：词法或语法任一阶段失败即返回带位置的错误；成功则返回规范化结果。
///
/// 与 `format_src` 的区别：宽松路径在失败时原样返回源码，与"本来就是规范格式"
/// 不可区分；本入口把失败显式上交，供 `lumen fmt` / `lumen fmt --check` 区分
/// "坏文件"（报错、exit 1）与"已规范"（exit 0）。
/// 错误格式与 `lumen build` / `lumen run` 的词法 / 语法报错一致：
/// `<file>:<line>:<col>: error[<code>]: <msg>`。
pub fn format_src_strict(src: &str, file: &str) -> Result<String, String> {
    // 0 字节空文件：没有可排版的内容，保持原样（CLI 不许把空文件判成"需要格式化"）。
    if src.is_empty() {
        return Ok(String::new());
    }
    let toks = crate::lexer::lex(src).map_err(|e| format_syn_error(file, &e))?;
    let _ = crate::parser::parse_program(src).map_err(|e| format_syn_error(file, &e))?;
    Ok(format_body(src, &toks))
}

pub fn format_src(src: &str) -> String {
    // 词法过不了：没有"格式"可言，原样返回，交给 check 报错
    let toks = match crate::lexer::lex(src) {
        Ok(t) => t,
        Err(_) => return src.to_string(),
    };
    // 语法过不了也原样返回：保守策略，不做部分改写
    if crate::parser::parse_program(src).is_err() {
        return src.to_string();
    }
    format_body(src, &toks)
}

/// 规范化正文：调用方已保证词法 / 语法通过，这里只做排版。
fn format_body(src: &str, toks: &[Token]) -> String {
    let (per, lead) = scan(src, toks);
    let scans = scan_lines(src);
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
        let lead_close = match lead.get(ln) {
            Some(Lead::End) | Some(Lead::Alt) => 1,
            _ => 0,
        };
        let indent = (depth - lead_close).max(0) as usize;

        let line_toks: Vec<&Token> = toks
            .iter()
            .filter(|t| t.pos.line == ln as u32 && !matches!(t.tok, Tok::Eof))
            .collect();
        let body = match normalize_line(raw, &line_toks, &scans[i]) {
            Some(n) => n,
            // 跳过不改：保持原始行内（去掉行首 / 行尾空白即可）
            None => raw.trim_start().trim_end().to_string(),
        };

        out.push_str(&"  ".repeat(indent));
        out.push_str(&body);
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
