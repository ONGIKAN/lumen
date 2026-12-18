//! `lumen lsp` —— 一个够用的最小语言服务器（stdio + JSON-RPC 2.0）。
//!
//! 支持的能力：
//!   initialize / initialized / shutdown / exit
//!   textDocument/didOpen / didChange / didSave / didClose  →  publishDiagnostics
//!   textDocument/completion  → 关键字 / 内建函数 / 函数 / 类型 / 当前作用域局部
//!   textDocument/definition   → 函数 / 类型 / 局部（含 import 进来的模块）
//!   textDocument/rename      → 函数 / 类型 / 局部（含形参），WorkspaceEdit
//!   textDocument/rangeFormatting → 按整行格式化请求 range 覆盖的行
//!
//! 不做（明确写在文档里，别让人期待）：hover、签名帮助、全文档格式化（无 range）。
//! 诊断来源就是编译器自己：先跑语法，语法通过再跑 checker ——
//! 保证编辑器里看到的错和 `lumen check` 一字不差。
//!
//! 没有 serde：这里只需要"读一个对象、取几个键、发一个对象"，手写 JSON 更省事，
//! 也让整个编译器继续保持零序列化依赖。

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;

use crate::lsp_index::{self, DefKind, Index, LineMap};
use crate::token::{Kw, Tok};

// ---------------- 迷你 JSON ----------------

#[derive(Debug, Clone)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::Obj(m) => m.iter().find(|(n, _)| n == k).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            J::Num(n) => Some(*n as i64),
            _ => None,
        }
    }
    fn dump(&self) -> String {
        let mut s = String::new();
        self.dump_into(&mut s);
        s
    }
    fn dump_into(&self, out: &mut String) {
        match self {
            J::Null => out.push_str("null"),
            J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            J::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    out.push_str(&format!("{}", *n as i64));
                } else {
                    out.push_str(&format!("{}", n));
                }
            }
            J::Str(s) => esc(s, out),
            J::Arr(a) => {
                out.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    v.dump_into(out);
                }
                out.push(']');
            }
            J::Obj(m) => {
                out.push('{');
                for (i, (k, v)) in m.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    esc(k, out);
                    out.push(':');
                    v.dump_into(out);
                }
                out.push('}');
            }
        }
    }
}

fn esc(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> P<'a> {
    fn new(s: &'a str) -> Self {
        P {
            b: s.as_bytes(),
            i: 0,
        }
    }
    fn ws(&mut self) {
        while self.i < self.b.len() && (self.b[self.i] as char).is_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&self) -> u8 {
        if self.i < self.b.len() {
            self.b[self.i]
        } else {
            0
        }
    }
    fn value(&mut self) -> Option<J> {
        self.ws();
        match self.peek() {
            b'n' => {
                self.i += 4;
                Some(J::Null)
            }
            b't' => {
                self.i += 4;
                Some(J::Bool(true))
            }
            b'f' => {
                self.i += 5;
                Some(J::Bool(false))
            }
            b'"' => self.string().map(J::Str),
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                loop {
                    self.ws();
                    if self.peek() == b']' {
                        self.i += 1;
                        break;
                    }
                    v.push(self.value()?);
                    self.ws();
                    if self.peek() == b',' {
                        self.i += 1;
                    }
                }
                Some(J::Arr(v))
            }
            b'{' => {
                self.i += 1;
                let mut m = Vec::new();
                loop {
                    self.ws();
                    if self.peek() == b'}' {
                        self.i += 1;
                        break;
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.peek() == b':' {
                        self.i += 1;
                    }
                    let v = self.value()?;
                    m.push((k, v));
                    self.ws();
                    if self.peek() == b',' {
                        self.i += 1;
                    }
                }
                Some(J::Obj(m))
            }
            _ => {
                let st = self.i;
                while self.i < self.b.len()
                    && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                {
                    self.i += 1;
                }
                let s = std::str::from_utf8(&self.b[st..self.i]).ok()?;
                s.parse::<f64>().ok().map(J::Num)
            }
        }
    }
    fn string(&mut self) -> Option<String> {
        if self.peek() != b'"' {
            return None;
        }
        self.i += 1;
        let mut s = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'"' => return Some(s),
                b'\\' => {
                    let e = self.b.get(self.i).copied()?;
                    self.i += 1;
                    match e {
                        b'"' => s.push('"'),
                        b'\\' => s.push('\\'),
                        b'/' => s.push('/'),
                        b'n' => s.push('\n'),
                        b't' => s.push('\t'),
                        b'r' => s.push('\r'),
                        b'b' => s.push('\u{8}'),
                        b'f' => s.push('\u{c}'),
                        b'u' => {
                            let hex = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
                            self.i += 4;
                            let n = u32::from_str_radix(hex, 16).ok()?;
                            s.push(char::from_u32(n).unwrap_or('\u{fffd}'));
                        }
                        _ => s.push(e as char),
                    }
                }
                _ => {
                    // UTF-8 多字节：把剩余字节按字符补齐
                    let start = self.i - 1;
                    let mut end = self.i;
                    while end < self.b.len() && (self.b[end] & 0xC0) == 0x80 {
                        end += 1;
                    }
                    // 首字节本身已计入 start，多字节后续已并入
                    if let Ok(t) = std::str::from_utf8(&self.b[start..end]) {
                        s.push_str(t);
                        self.i = end;
                    }
                }
            }
        }
        Some(s)
    }
}

fn parse_json(s: &str) -> Option<J> {
    let mut p = P::new(s);
    p.value()
}

// ---------------- 诊断 ----------------

struct Diag {
    line: usize,
    col: usize,
    end_line: usize,
    end_col: usize,
    msg: String,
    code: String,
}

/// 用编译器自己的前端产诊断：语法优先，语法全过才做类型检查
fn diagnose(uri: &str, text: &str) -> Vec<Diag> {
    let mut out = Vec::new();
    let prog = match crate::parse_program(text) {
        Ok(p) => p,
        Err(e) => {
            out.push(Diag {
                line: e.pos.line as usize,
                col: e.pos.col as usize,
                end_line: e.pos.line as usize,
                end_col: e.pos.col as usize + 1,
                msg: e.msg,
                code: e.code.to_string(),
            });
            return out;
        }
    };
    let _ = uri;
    for e in crate::checker::check(&prog) {
        let (l, c) = match e.pos {
            Some(p) => (p.line as usize, p.col as usize),
            None => (1, 1),
        };
        out.push(Diag {
            line: l,
            col: c,
            end_line: l,
            end_col: c + 1,
            msg: e.msg,
            code: e.code.to_string(),
        });
    }
    out
}

fn diagnostics_json(ds: &[Diag]) -> J {
    let zero = |n: usize| J::Num((n.saturating_sub(1)) as f64);
    J::Arr(
        ds.iter()
            .map(|d| {
                J::Obj(vec![
                    (
                        "range".into(),
                        J::Obj(vec![
                            (
                                "start".into(),
                                J::Obj(vec![
                                    ("line".into(), zero(d.line)),
                                    ("character".into(), zero(d.col)),
                                ]),
                            ),
                            (
                                "end".into(),
                                J::Obj(vec![
                                    ("line".into(), zero(d.end_line)),
                                    ("character".into(), zero(d.end_col)),
                                ]),
                            ),
                        ]),
                    ),
                    ("severity".into(), J::Num(1.0)),
                    ("source".into(), J::Str("lumen".into())),
                    ("code".into(), J::Str(d.code.clone())),
                    ("message".into(), J::Str(d.msg.clone())),
                ])
            })
            .collect(),
    )
}

// ---------------- 补全 / 跳转 ----------------

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    uri.strip_prefix("file://").map(PathBuf::from)
}

/// 从当前文档 AST 取尚未展开的 import 路径；语法过不了就返回空列表。
fn imports_of(text: &str) -> Vec<String> {
    crate::parse_program(text)
        .map(|p| p.imports.into_iter().map(|i| i.path).collect())
        .unwrap_or_default()
}

/// 按当前文档所在目录解析 import 路径，读回文本并按 uri 缓存。
/// 读不到（文件不存在 / 非 file:// URI）返回 None，调用方按"没有跨文件结果"处理。
fn load_imported(
    cache: &mut HashMap<String, String>,
    current_uri: &str,
    rel: &str,
) -> Option<(String, String)> {
    let cur_path = uri_to_path(current_uri)?;
    let dir = cur_path.parent()?;
    let abs = std::fs::canonicalize(dir.join(rel)).ok()?;
    let uri = format!("file://{}", abs.display());
    if let Some(t) = cache.get(&uri) {
        return Some((uri, t.clone()));
    }
    let text = std::fs::read_to_string(&abs).ok()?;
    cache.insert(uri.clone(), text.clone());
    Some((uri, text))
}

/// 把一条定义转成 LSP Location（uri + range）。
fn loc_json(map: &LineMap, uri: &str, d: &crate::lsp_index::Def) -> J {
    let start = map.line_start(d.pos.line.saturating_sub(1)).unwrap_or(0)
        + d.pos.col.saturating_sub(1) as usize;
    let end = start + d.name.len();
    let (sl, sc) = map.lsp_pos(start);
    let (el, ec) = map.lsp_pos(end);
    J::Obj(vec![
        ("uri".into(), J::Str(uri.to_string())),
        (
            "range".into(),
            J::Obj(vec![
                (
                    "start".into(),
                    J::Obj(vec![
                        ("line".into(), J::Num(sl as f64)),
                        ("character".into(), J::Num(sc as f64)),
                    ]),
                ),
                (
                    "end".into(),
                    J::Obj(vec![
                        ("line".into(), J::Num(el as f64)),
                        ("character".into(), J::Num(ec as f64)),
                    ]),
                ),
            ]),
        ),
    ])
}

/// 收集补全候选：关键字 → 内建函数 → 函数/类型（含 import 模块）→ 当前作用域局部/形参。
/// 重名只保留先出现的一类；拿不到作用域就不给局部候选，不假装。
fn completion_items(current: &Index, imported: &[Index], cursor_line: u32) -> J {
    let mut items: Vec<J> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push = |name: &str, kind: f64| {
        if seen.insert(name.to_string()) {
            items.push(J::Obj(vec![
                ("label".into(), J::Str(name.to_string())),
                ("kind".into(), J::Num(kind)),
            ]));
        }
    };

    // 关键字：名单来自 Kw::all()，不在此处手抄第二份
    for k in crate::token::Kw::all() {
        push(k.text(), 14.0);
    }
    // 内建函数：名单来自 checker::builtin_names()，判定逻辑仍在 checker
    for n in crate::checker::builtin_names() {
        push(n, 3.0);
    }
    // 函数 / 类型：当前文档 + import 进来的模块
    for idx in std::iter::once(current).chain(imported) {
        for d in &idx.defs {
            match d.kind {
                DefKind::Func => push(&d.name, 3.0),
                DefKind::Type => push(&d.name, 5.0),
                _ => {}
            }
        }
    }
    // 当前函数作用域内的形参与 local
    if let Some(scope) = lsp_index::scope_at(current, cursor_line) {
        for p in &scope.params {
            push(p, 6.0);
        }
        for l in &scope.locals {
            push(l, 6.0);
        }
    }
    J::Arr(items)
}

/// 跳转定义：先查当前作用域局部/形参，再查当前文档函数/类型，最后查 import 模块。
/// 任何一层都找不到返回 J::Null，不瞎指位置。
fn definition(
    imported: &mut HashMap<String, String>,
    docs: &HashMap<String, String>,
    uri: &str,
    line: u32,
    character: u32,
) -> J {
    let text = match docs.get(uri) {
        Some(t) => t,
        None => return J::Null,
    };
    let map = LineMap::new(text);
    let off = match map.offset_at(line, character) {
        Some(o) => o,
        None => return J::Null,
    };
    let (ident, _, _) = match lsp_index::ident_at(text, off) {
        Some(x) => x,
        None => return J::Null,
    };
    let idx = lsp_index::build(text);

    // 1) 当前函数作用域内的形参 / local
    if let Some(scope) = lsp_index::scope_at(&idx, line) {
        let hit = scope.params.iter().any(|p| p == &ident) || scope.locals.iter().any(|l| l == &ident);
        if hit {
            if let Some(d) = idx
                .defs
                .iter()
                .find(|d| d.name == ident && (d.kind == DefKind::Param || d.kind == DefKind::Local))
            {
                return loc_json(&map, uri, d);
            }
        }
    }
    // 2) 当前文档的函数 / 类型
    if let Some(d) = idx
        .defs
        .iter()
        .find(|d| d.name == ident && (d.kind == DefKind::Func || d.kind == DefKind::Type))
    {
        return loc_json(&map, uri, d);
    }
    // 3) import 进来的模块
    for imp in imports_of(text) {
        if let Some((imp_uri, imp_text)) = load_imported(imported, uri, &imp) {
            let idx2 = lsp_index::build(&imp_text);
            if let Some(d) = idx2
                .defs
                .iter()
                .find(|d| d.name == ident && (d.kind == DefKind::Func || d.kind == DefKind::Type))
            {
                return loc_json(&LineMap::new(&imp_text), &imp_uri, d);
            }
        }
    }
    J::Null
}

// ---------------- 重命名 / 范围格式化 ----------------

// ---------------- 增量编辑（UTF-16 码元换算） ----------------

/// 把 LSP 0-based 位置（line, character）换算成文档字节偏移。
/// 列换算走 [`LineMap`] 的 UTF-16 码元口径；行号越界 / 负数按文档末尾截断，
/// 列超出行尾由 `LineMap` 夹到行尾。绝不返回 None、绝不 panic。
fn clamp_position(map: &LineMap, text: &str, line: i64, character: i64) -> usize {
    let line = line.max(0) as u32;
    let character = character.max(0) as u32;
    match map.offset_at(line, character) {
        Some(off) => off.min(text.len()),
        None => text.len(),
    }
}

/// 对当前文档应用一条带 range 的增量编辑。
///
/// - range 内起止位置按 UTF-16 码元换算成字节偏移；start 与 end 可跨多行，
///   字节区间天然覆盖中间的换行符，删除 / 插入 / 替换都走同一个 splice。
/// - 越界行号截断到文档末尾；列越界夹到行尾；`start > end` 的非法 range 忽略本次编辑。
/// - 返回 `true` 表示文档被实际改动；`false` 表示本次编辑被忽略，调用方应保留原文。
fn apply_ranged_edit(text: &mut String, range: &J, new_text: &str) -> bool {
    let map = LineMap::new(text);
    let start = range.get("start");
    let end = range.get("end");
    let num = |p: Option<&J>, k: &str| -> i64 {
        p.and_then(|x| x.get(k)).and_then(|x| x.as_i64()).unwrap_or(0)
    };
    let s_off = clamp_position(&map, text, num(start, "line"), num(start, "character"));
    let e_off = clamp_position(&map, text, num(end, "line"), num(end, "character"));
    if s_off > e_off {
        return false;
    }
    text.replace_range(s_off..e_off, new_text);
    true
}

/// 校验名字是合法标识符：ASCII 字母 / 下划线开头，其余字母数字 / 下划线；且不是关键字。
fn valid_ident(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_') && Kw::from_str(name).is_none()
}

/// 一个标识符在源码中的出现位置（字节偏移）。
struct Occ {
    start: usize,
    end: usize,
    line: u32,
}

/// 扫描全文 Name token，收集文本等于 `name` 的出现位置。词法层拿不到精确遮蔽关系，
/// 作用域内的出现过滤由调用方按行区间做。
fn occurrences(src: &str, name: &str) -> Vec<Occ> {
    let toks = match crate::lexer::lex(src) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    let map = LineMap::new(src);
    let mut out = Vec::new();
    for t in toks {
        if let Tok::Name(n) = &t.tok {
            if n == name {
                let start = map.line_start(t.pos.line.saturating_sub(1)).unwrap_or(0)
                    + t.pos.col.saturating_sub(1) as usize;
                out.push(Occ {
                    start,
                    end: start + n.len(),
                    line: t.pos.line,
                });
            }
        }
    }
    out
}

/// 把一条出现位置转成 TextEdit JSON（range + newText）。
fn edit_json(map: &LineMap, occ: &Occ, new_name: &str) -> J {
    let (sl, sc) = map.lsp_pos(occ.start);
    let (el, ec) = map.lsp_pos(occ.end);
    J::Obj(vec![
        (
            "range".into(),
            J::Obj(vec![
                (
                    "start".into(),
                    J::Obj(vec![
                        ("line".into(), J::Num(sl as f64)),
                        ("character".into(), J::Num(sc as f64)),
                    ]),
                ),
                (
                    "end".into(),
                    J::Obj(vec![
                        ("line".into(), J::Num(el as f64)),
                        ("character".into(), J::Num(ec as f64)),
                    ]),
                ),
            ]),
        ),
        ("newText".into(), J::Str(new_name.to_string())),
    ])
}

type RErr = (i64, String);

/// `textDocument/rename`：返回 WorkspaceEdit `{ "changes": { uri: [TextEdit, ...] } }`。
///
/// 覆盖：当前文档内的函数名、类型（struct）名、局部变量（含形参）；
/// 跨文件仅当光标处符号是 `import` 进来模块里的导出函数 / 类型。
fn rename(
    imported: &mut HashMap<String, String>,
    docs: &HashMap<String, String>,
    uri: &str,
    line: u32,
    character: u32,
    new_name: &str,
) -> Result<J, RErr> {
    let text = match docs.get(uri) {
        Some(t) => t,
        None => return Ok(J::Null),
    };
    let map = LineMap::new(text);
    let off = map
        .offset_at(line, character)
        .ok_or_else(|| (-32602, "位置越界".to_string()))?;
    let (ident, _, _) = lsp_index::ident_at(text, off)
        .ok_or_else(|| (-32602, "光标不在标识符上".to_string()))?;

    // —— 拒绝清单：关键字 / 内建函数 / main ——
    if Kw::from_str(&ident).is_some() {
        return Err((-32602, format!("关键字 `{ident}` 不可重命名")));
    }
    if crate::checker::builtin_names().contains(&ident.as_str()) {
        return Err((-32602, format!("内建函数 `{ident}` 不可重命名")));
    }
    if ident == "main" {
        return Err((-32602, "入口函数 `main` 不可重命名".to_string()));
    }
    if !valid_ident(new_name) {
        return Err((-32602, format!("`{new_name}` 不是合法标识符")));
    }

    let idx = lsp_index::build(text);
    let scope = lsp_index::scope_at(&idx, line);
    let is_local = scope
        .map(|s| {
            s.params.iter().any(|p| p == &ident) || s.locals.iter().any(|l| l == &ident)
        })
        .unwrap_or(false);
    let def_kind = idx.defs.iter().find(|d| d.name == ident).map(|d| d.kind);

    let mut changes: Vec<(String, Vec<J>)> = Vec::new();

    if is_local {
        let scope = scope.expect("is_local 已保证 scope 存在");
        // 冲突检测：同作用域已有 new_name
        if scope.params.iter().any(|p| p == new_name) || scope.locals.iter().any(|l| l == new_name) {
            return Err((-32602, format!("`{new_name}` 已存在于当前作用域")));
        }
        let occ: Vec<Occ> = occurrences(text, &ident)
            .into_iter()
            .filter(|o| o.line >= scope.start_line && o.line <= scope.end_line)
            .collect();
        let edits: Vec<J> = occ.iter().map(|o| edit_json(&map, o, new_name)).collect();
        changes.push((uri.to_string(), edits));
    } else {
        match def_kind {
            Some(DefKind::Func) | Some(DefKind::Type) => {
                // 冲突检测：同文档顶层已有同名 Func / Type
                if idx.defs.iter().any(|d| {
                    d.name == new_name && matches!(d.kind, DefKind::Func | DefKind::Type)
                }) {
                    return Err((-32602, format!("`{new_name}` 已存在")));
                }
                let occ = occurrences(text, &ident);
                let edits: Vec<J> = occ.iter().map(|o| edit_json(&map, o, new_name)).collect();
                changes.push((uri.to_string(), edits));
            }
            _ => {
                // 可能是 import 进来的模块函数 / 类型：只认导出（export function / 顶层 export）
                let mut cross = false;
                for imp in imports_of(text) {
                    if let Some((imp_uri, imp_text)) = load_imported(imported, uri, &imp) {
                        let idx2 = lsp_index::build(&imp_text);
                        let hit = idx2.defs.iter().any(|d| {
                            d.name == ident
                                && matches!(d.kind, DefKind::Func | DefKind::Type)
                                && d.exported
                        });
                        if hit {
                            cross = true;
                            let occ2 = occurrences(&imp_text, &ident);
                            let map2 = LineMap::new(&imp_text);
                            let edits2: Vec<J> = occ2
                                .iter()
                                .map(|o| edit_json(&map2, o, new_name))
                                .collect();
                            changes.push((imp_uri, edits2));
                        }
                    }
                }
                if !cross {
                    return Err((-32602, format!("`{ident}` 不是可重命名的符号")));
                }
                let occ = occurrences(text, &ident);
                let edits: Vec<J> = occ.iter().map(|o| edit_json(&map, o, new_name)).collect();
                changes.push((uri.to_string(), edits));
            }
        }
    }

    let changes_obj: Vec<(String, J)> = changes
        .into_iter()
        .map(|(u, edits)| (u, J::Arr(edits)))
        .collect();
    Ok(J::Obj(vec![("changes".into(), J::Obj(changes_obj))]))
}

/// `textDocument/rangeFormatting`：只替换 range 覆盖的整行；范围外字节逐字节保留。
///
/// 做法：对整文件跑 `fmt::format_src`，再把 range 内的行换成新结果；
/// range 边界落在行中间时按"包含该行的整行"处理。解析失败返回 `null`，不 panic。
fn range_formatting(
    docs: &HashMap<String, String>,
    uri: &str,
    start_line: u32,
    end_line: u32,
) -> Result<J, RErr> {
    let text = match docs.get(uri) {
        Some(t) => t,
        None => return Ok(J::Null),
    };
    if crate::lexer::lex(text).is_err() || crate::parser::parse_program(text).is_err() {
        return Ok(J::Null);
    }
    let formatted = crate::fmt::format_src(text);

    let orig: Vec<&str> = text.split_inclusive('\n').collect();
    let fmt: Vec<&str> = formatted.split_inclusive('\n').collect();
    let last = orig.len().saturating_sub(1);
    let sl = (start_line as usize).min(last);
    let el = (end_line as usize).min(last);

    // 组装：范围外整行从原文逐字节拷贝
    let mut out = String::new();
    for i in 0..sl {
        out.push_str(orig[i]);
    }
    for i in sl..=el {
        if i < fmt.len() {
            out.push_str(fmt[i]);
        }
    }
    for i in (el + 1)..orig.len() {
        out.push_str(orig[i]);
    }

    // 响应 TextEdit：整行范围（start 行首 → 下一行行首，含末行换行符）
    let map = LineMap::new(text);
    let start_off = map.line_start(sl as u32).unwrap_or(0);
    let end_off = map
        .line_start(el as u32)
        .map(|s| s + orig[el].len())
        .unwrap_or(text.len());
    let (sl2, sc2) = map.lsp_pos(start_off);
    let (el2, ec2) = map.lsp_pos(end_off);

    let block: String = fmt[sl..=el.min(fmt.len() - 1)].iter().copied().collect();

    Ok(J::Arr(vec![J::Obj(vec![
        (
            "range".into(),
            J::Obj(vec![
                (
                    "start".into(),
                    J::Obj(vec![
                        ("line".into(), J::Num(sl2 as f64)),
                        ("character".into(), J::Num(sc2 as f64)),
                    ]),
                ),
                (
                    "end".into(),
                    J::Obj(vec![
                        ("line".into(), J::Num(el2 as f64)),
                        ("character".into(), J::Num(ec2 as f64)),
                    ]),
                ),
            ]),
        ),
        ("newText".into(), J::Str(block)),
    ])]))
}

// ---------------- 主循环 ----------------

fn write_msg(out: &mut impl Write, body: &J) {
    let s = body.dump();
    let _ = write!(out, "Content-Length: {}\r\n\r\n{}", s.as_bytes().len(), s);
    let _ = out.flush();
}

fn respond(out: &mut impl Write, id: &J, result: J) {
    write_msg(
        out,
        &J::Obj(vec![
            ("jsonrpc".into(), J::Str("2.0".into())),
            ("id".into(), id.clone()),
            ("result".into(), result),
        ]),
    );
}

fn respond_err(out: &mut impl Write, id: &J, code: i64, message: &str) {
    write_msg(
        out,
        &J::Obj(vec![
            ("jsonrpc".into(), J::Str("2.0".into())),
            ("id".into(), id.clone()),
            (
                "error".into(),
                J::Obj(vec![
                    ("code".into(), J::Num(code as f64)),
                    ("message".into(), J::Str(message.to_string())),
                ]),
            ),
        ]),
    );
}

fn notify(out: &mut impl Write, method: &str, params: J) {
    write_msg(
        out,
        &J::Obj(vec![
            ("jsonrpc".into(), J::Str("2.0".into())),
            ("method".into(), J::Str(method.into())),
            ("params".into(), params),
        ]),
    );
}

pub fn serve() -> i32 {
    let stdin = std::io::stdin();
    let mut r = stdin.lock();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut buf: Vec<u8> = Vec::new();
    // 会话内已打开文档：uri → 全文（增量同步，内部始终保存最新全文）
    let mut docs: HashMap<String, String> = HashMap::new();
    // import 进来的模块文本缓存：uri → 全文
    let mut imported_cache: HashMap<String, String> = HashMap::new();
    loop {
        // 读头部直到空行
        let mut len: usize = 0;
        loop {
            let mut line = String::new();
            match r.read_line(&mut line) {
                Ok(0) => return 0, // EOF：客户端关了
                Ok(_) => {}
                Err(_) => return 1,
            }
            let t = line.trim_end();
            if t.is_empty() {
                break;
            }
            if let Some(v) = t.strip_prefix("Content-Length:") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
        if len == 0 {
            continue;
        }
        buf.resize(len, 0);
        if r.read_exact(&mut buf).is_err() {
            return 0;
        }
        let text = String::from_utf8_lossy(&buf).to_string();
        let msg = match parse_json(&text) {
            Some(m) => m,
            None => continue,
        };
        let id = msg.get("id").cloned().unwrap_or(J::Null);
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("").to_string();
        let params = msg.get("params").cloned().unwrap_or(J::Null);
        match method.as_str() {
            "initialize" => respond(
                &mut out,
                &id,
                J::Obj(vec![
                    (
                        "capabilities".into(),
                        J::Obj(vec![
                            ("textDocumentSync".into(), J::Num(2.0)),
                            ("completionProvider".into(), J::Obj(vec![])),
                            ("definitionProvider".into(), J::Bool(true)),
                            ("renameProvider".into(), J::Bool(true)),
                            ("documentRangeFormattingProvider".into(), J::Bool(true)),
                            (
                                "serverInfo".into(),
                                J::Obj(vec![
                                    ("name".into(), J::Str("lumen-lsp".into())),
                                    ("version".into(), J::Str(crate::VERSION.into())),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
            "initialized" => {}
            "shutdown" => respond(&mut out, &id, J::Null),
            "exit" => return 0,
            "textDocument/didOpen" => {
                let doc = params.get("textDocument");
                let uri = doc
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let text = doc
                    .and_then(|d| d.get("text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                docs.insert(uri.clone(), text.clone());
                let ds = diagnose(&uri, &text);
                notify(
                    &mut out,
                    "textDocument/publishDiagnostics",
                    J::Obj(vec![
                        ("uri".into(), J::Str(uri)),
                        ("diagnostics".into(), diagnostics_json(&ds)),
                    ]),
                );
            }
            "textDocument/didChange" => {
                // 增量同步（textDocumentSync = 2）：contentChanges 逐条按顺序应用。
                // 无 range 的条目是全量替换（兼容旧客户端 / 全量同步路径）；
                // 带 range 的条目按 UTF-16 码元定位做增量编辑。
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let changes = params.get("contentChanges").and_then(|c| match c {
                    J::Arr(a) => Some(a.as_slice()),
                    _ => None,
                });
                let mut doc = docs.get(&uri).cloned().unwrap_or_default();
                let mut applied = false;
                if let Some(changes) = changes {
                    for ch in changes {
                        let new_text = ch
                            .get("text")
                            .and_then(|t| t.as_str())
                            .unwrap_or("");
                        match ch.get("range") {
                            // 无 range（含显式 null）：全量替换；保持既有语义——空文本不覆盖原文
                            None | Some(J::Null) => {
                                if new_text.is_empty() {
                                    continue;
                                }
                                doc = new_text.to_string();
                                applied = true;
                            }
                            Some(range) => {
                                if apply_ranged_edit(&mut doc, range, new_text) {
                                    applied = true;
                                }
                            }
                        }
                    }
                }
                if !applied {
                    continue;
                }
                docs.insert(uri.clone(), doc.clone());
                let ds = diagnose(&uri, &doc);
                notify(
                    &mut out,
                    "textDocument/publishDiagnostics",
                    J::Obj(vec![
                        ("uri".into(), J::Str(uri)),
                        ("diagnostics".into(), diagnostics_json(&ds)),
                    ]),
                );
            }
            "textDocument/didClose" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                docs.remove(&uri);
                notify(
                    &mut out,
                    "textDocument/publishDiagnostics",
                    J::Obj(vec![("uri".into(), J::Str(uri)), ("diagnostics".into(), J::Arr(vec![]))]),
                );
            }
            "textDocument/completion" => {
                let doc = params.get("textDocument");
                let uri = doc
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let pos = params.get("position");
                let line = pos
                    .and_then(|p| p.get("line"))
                    .and_then(|p| p.as_i64())
                    .unwrap_or(0) as u32;
                let text = match docs.get(&uri) {
                    Some(t) => t.clone(),
                    // 文档没打开：返回空数组，不报错
                    None => {
                        respond(&mut out, &id, J::Arr(vec![]));
                        continue;
                    }
                };
                let idx = lsp_index::build(&text);
                let mut imported: Vec<Index> = Vec::new();
                for imp in imports_of(&text) {
                    if let Some((_, t)) = load_imported(&mut imported_cache, &uri, &imp) {
                        imported.push(lsp_index::build(&t));
                    }
                }
                respond(&mut out, &id, completion_items(&idx, &imported, line));
            }
            "textDocument/definition" => {
                let doc = params.get("textDocument");
                let uri = doc
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let pos = params.get("position");
                let line = pos
                    .and_then(|p| p.get("line"))
                    .and_then(|p| p.as_i64())
                    .unwrap_or(0) as u32;
                let character = pos
                    .and_then(|p| p.get("character"))
                    .and_then(|p| p.as_i64())
                    .unwrap_or(0) as u32;
                respond(&mut out, &id, definition(&mut imported_cache, &docs, &uri, line, character));
            }
            "textDocument/rename" => {
                let doc = params.get("textDocument");
                let uri = doc
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let pos = params.get("position");
                let line = pos
                    .and_then(|p| p.get("line"))
                    .and_then(|p| p.as_i64())
                    .unwrap_or(0) as u32;
                let character = pos
                    .and_then(|p| p.get("character"))
                    .and_then(|p| p.as_i64())
                    .unwrap_or(0) as u32;
                let new_name = params
                    .get("newName")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string();
                match rename(&mut imported_cache, &docs, &uri, line, character, &new_name) {
                    Ok(edits) => respond(&mut out, &id, edits),
                    Err((code, msg)) => respond_err(&mut out, &id, code, &msg),
                }
            }
            "textDocument/rangeFormatting" => {
                let doc = params.get("textDocument");
                let uri = doc
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let range = params.get("range");
                let start = range.and_then(|r| r.get("start"));
                let end = range.and_then(|r| r.get("end"));
                let start_line = start
                    .and_then(|p| p.get("line"))
                    .and_then(|p| p.as_i64())
                    .unwrap_or(0) as u32;
                let end_line = end
                    .and_then(|p| p.get("line"))
                    .and_then(|p| p.as_i64())
                    .unwrap_or(0) as u32;
                match range_formatting(&docs, &uri, start_line, end_line) {
                    Ok(v) => respond(&mut out, &id, v),
                    Err((code, msg)) => respond_err(&mut out, &id, code, &msg),
                }
            }
            _ => {
                // 未支持的方法：有 id 就回 null，别吊死客户端
                if !matches!(id, J::Null) {
                    respond(&mut out, &id, J::Null);
                }
            }
        }
    }
}