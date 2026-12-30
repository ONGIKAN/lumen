//! `lumen lsp` —— 一个够用的最小语言服务器（stdio + JSON-RPC 2.0）。
//!
//! 支持的能力：
//!   initialize / initialized / shutdown / exit
//!   textDocument/didOpen / didChange / didSave / didClose  →  publishDiagnostics
//!   textDocument/completion  → 关键字 / 内建函数 / 函数 / 类型 / 当前作用域局部
//!   textDocument/definition   → 函数 / 类型 / 局部（含 import 进来的模块）
//!   textDocument/rename      → 函数 / 类型 / 局部（含形参），WorkspaceEdit
//!   textDocument/rangeFormatting → 按整行格式化请求 range 覆盖的行
//!   textDocument/hover       → 局部 / 形参 / 函数 / 内建 / 结构体 / 结构体字段
//!   textDocument/documentSymbol → 函数 / 结构体 / extern 大纲（字段作为 children）
//!   textDocument/foldingRange  → 函数体 / 分支 / 循环体 / 块注释 / 连续 import 段
//!
//! 不做（明确写在文档里，别让人期待）：签名帮助、全文档格式化（无 range）。
//! 诊断来源就是编译器自己：先跑语法，语法通过再跑 checker ——
//! 保证编辑器里看到的错和 `lumen check` 一字不差。
//!
//! 没有 serde：这里只需要"读一个对象、取几个键、发一个对象"，手写 JSON 更省事，
//! 也让整个编译器继续保持零序列化依赖。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;

use crate::ast::{Block, Exp, FuncDef, Item, MapKey, Program, Stat, StructDef, Type};
use crate::builtins::{BuiltinSig, BuiltinTy};
use crate::lsp_index::{self, DefKind, Index, LineMap, OutlineKind, OutlineSymbol};
use crate::token::{Kw, Sym, Tok, Token};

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

/// 依赖根解析缓存：按「最近的 `lumen.toml` 所在目录（canonical）」缓存传递展开后的根列表。
///
/// 口径与编译侧 `toml::Manifest::resolved_deps_transitive` 对齐：本工程直接依赖在前
/// （按声明顺序），间接依赖按 BFS 层序追加；按 canonical 绝对路径去重，先到先得。
/// 编译侧遇到成环 / 缺目录会报错；LSP 侧不把缺目录 / 成环抛给客户端——解析失败降级为
/// 单级直接依赖，再失败则空列表，全程不 panic、不猜路径。
///
/// 缓存键是 toml 所在目录，避免每个 LSP 请求都重读整棵 toml 依赖图；同一份 toml 在会话
/// 内只展开一次。内部用 `RefCell` 做可共享的可变异，`roots_for` 拿 `&self` 即可。
struct DepRootCache {
    roots: RefCell<HashMap<PathBuf, Vec<PathBuf>>>,
}

impl DepRootCache {
    fn new() -> Self {
        Self {
            roots: RefCell::new(HashMap::new()),
        }
    }

    /// 从 `dir`（发起 import 的文件所在目录）向上逐级找最近的 `lumen.toml`，
    /// 返回其传递展开后的依赖根（canonical 绝对路径，已去重）。找不到 toml / toml 损坏
    /// / 无 `[deps]` → 空列表；不 panic。
    fn roots_for(&self, dir: &std::path::Path) -> Vec<PathBuf> {
        let start = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let mut cur: Option<&std::path::Path> = Some(&start);
        let toml_path = loop {
            let Some(d) = cur else { return Vec::new() };
            let toml = d.join("lumen.toml");
            if toml.is_file() {
                break toml;
            }
            cur = d.parent();
        };
        let key = match toml_path.parent() {
            Some(p) => std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()),
            None => start.clone(),
        };
        if let Some(v) = self.roots.borrow().get(&key) {
            return v.clone();
        }
        let roots = Self::resolve_transitive(&toml_path);
        self.roots.borrow_mut().insert(key, roots.clone());
        roots
    }

    /// 传递展开一份 toml 的 `[deps]`：优先复用编译侧同口径的 `resolved_deps_transitive`；
    /// 解析失败（成环、缺目录、toml 损坏）降级为本工程直接依赖（缺目录跳过，不抛给客户端）。
    fn resolve_transitive(toml_path: &std::path::Path) -> Vec<PathBuf> {
        let manifest = match crate::toml::load(toml_path.to_str().unwrap_or_default()) {
            Ok(m) => m,
            Err(_) => return Vec::new(),
        };
        let resolved = match manifest.resolved_deps_transitive() {
            Ok(deps) => deps,
            Err(_) => return Self::direct_roots(&manifest),
        };
        let mut out: Vec<PathBuf> = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for (_, p) in resolved {
            let abs = match std::fs::canonicalize(&p) {
                Ok(a) => a,
                Err(_) => continue,
            };
            if seen.insert(abs.clone()) {
                out.push(abs);
            }
        }
        out
    }

    /// 单级直接依赖（旧 LSP 口径）：依赖目录不存在 / 不是目录则跳过；规范化为绝对路径去重。
    fn direct_roots(manifest: &crate::toml::Manifest) -> Vec<PathBuf> {
        let base = std::path::Path::new(&manifest.path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        let mut out: Vec<PathBuf> = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for (_, raw) in &manifest.deps {
            let p = if std::path::Path::new(raw).is_absolute() {
                PathBuf::from(raw)
            } else {
                base.join(raw)
            };
            if !p.is_dir() {
                continue;
            }
            let Ok(abs) = std::fs::canonicalize(&p) else { continue };
            if seen.insert(abs.clone()) {
                out.push(abs);
            }
        }
        out
    }
}

/// 解析一条 import 的候选绝对路径。
///
/// 优先级（与 `loader::resolve_import` 对齐，顺序稳定可复现）：
/// ① 当前文件所在目录；② 最近 `lumen.toml` 传递展开后的各依赖根目录（先到先得）。
/// 全都不存在 → None，调用方按"没有跨文件结果"处理，不猜路径、不 panic。
fn resolve_import_candidate(
    dep_cache: &DepRootCache,
    dir: &std::path::Path,
    rel: &str,
) -> Option<PathBuf> {
    let here = dir.join(rel);
    if here.exists() {
        return Some(here);
    }
    for root in dep_cache.roots_for(dir) {
        let cand = root.join(rel);
        if cand.exists() {
            return Some(cand);
        }
    }
    None
}

/// 按当前文档所在目录解析 import 路径，读回文本并按 uri 缓存。
/// 读不到（文件不存在 / 非 file:// URI）返回 None，调用方按"没有跨文件结果"处理。
fn load_imported(
    cache: &mut HashMap<String, String>,
    dep_cache: &DepRootCache,
    current_uri: &str,
    rel: &str,
) -> Option<(String, String)> {
    let cur_path = uri_to_path(current_uri)?;
    let dir = cur_path.parent()?;
    let candidate = resolve_import_candidate(dep_cache, dir, rel)?;
    let abs = std::fs::canonicalize(candidate).ok()?;
    let uri = format!("file://{}", abs.display());
    if let Some(t) = cache.get(&uri) {
        return Some((uri, t.clone()));
    }
    let text = std::fs::read_to_string(&abs).ok()?;
    cache.insert(uri.clone(), text.clone());
    Some((uri, text))
}

// ---------------- 跨文件工作区（import 图 + 环保护） ----------------

/// 一个已加载源文件的上下文：解析后的 AST、作用域层、import 相对路径列表。
struct FileCtx {
    prog: Program,
    layers: Vec<ScopeLayer>,
    imports: Vec<String>,
}

impl FileCtx {
    fn parse(text: &str) -> Self {
        match crate::parse_program(text) {
            Ok(prog) => {
                let imports = prog.imports.iter().map(|i| i.path.clone()).collect();
                let layers = collect_program(&prog);
                Self {
                    prog,
                    layers,
                    imports,
                }
            }
            Err(_) => Self {
                prog: Program {
                    items: Vec::new(),
                    imports: Vec::new(),
                    segments: Vec::new(),
                    source: String::new(),
                },
                layers: Vec::new(),
                imports: Vec::new(),
            },
        }
    }
}

/// 跨文件解析工作区：当前文档 + 已加载的 import 文件。
///
/// 按 import 图做带环保护的递归查找：已访问集合按 canonical uri 去重，
/// A import B import A 时不重复展开、不死循环、不 panic。传递 import 至少两层。
struct Workspace<'a> {
    current_uri: String,
    current: FileCtx,
    files: HashMap<String, FileCtx>,
    cache: &'a mut HashMap<String, String>,
    dep_cache: &'a DepRootCache,
}

impl<'a> Workspace<'a> {
    fn new(
        current_uri: &str,
        text: &str,
        cache: &'a mut HashMap<String, String>,
        dep_cache: &'a DepRootCache,
    ) -> Self {
        Self {
            current_uri: current_uri.to_string(),
            current: FileCtx::parse(text),
            files: HashMap::new(),
            cache,
            dep_cache,
        }
    }

    /// 把相对 `from_uri` 的 import 路径解析成 canonical uri（读盘并解析进 files）。
    /// 文件不存在 / 非 file:// URI 返回 None。解析顺序同 [`resolve_import_candidate`]。
    fn load_rel(&mut self, from_uri: &str, rel: &str) -> Option<String> {
        let cur = uri_to_path(from_uri)?;
        let dir = cur.parent()?;
        let candidate = resolve_import_candidate(self.dep_cache, dir, rel)?;
        let abs = std::fs::canonicalize(candidate).ok()?;
        let uri = format!("file://{}", abs.display());
        if !self.files.contains_key(&uri) {
            let text = match self.cache.get(&uri) {
                Some(t) => t.clone(),
                None => {
                    let t = std::fs::read_to_string(&abs).ok()?;
                    self.cache.insert(uri.clone(), t.clone());
                    t
                }
            };
            self.files.insert(uri.clone(), FileCtx::parse(&text));
        }
        Some(uri)
    }

    /// 仅做路径规范化，返回 canonical uri；不读盘（文件须已在 cache/files 里）。
    fn resolve_uri(&self, from_uri: &str, rel: &str) -> Option<String> {
        let cur = uri_to_path(from_uri)?;
        let dir = cur.parent()?;
        let candidate = resolve_import_candidate(self.dep_cache, dir, rel)?;
        let abs = std::fs::canonicalize(candidate).ok()?;
        Some(format!("file://{}", abs.display()))
    }

    /// 预加载当前文档的全部传递 import（环保护：canonical uri 去重）。
    fn ensure_transitive(&mut self) {
        let mut seen: HashSet<String> = HashSet::new();
        let mut stack = vec![self.current_uri.clone()];
        while let Some(uri) = stack.pop() {
            if !seen.insert(uri.clone()) {
                continue;
            }
            let rels: Vec<String> = match self.files.get(&uri) {
                Some(ctx) => ctx.imports.clone(),
                None if uri == self.current_uri => self.current.imports.clone(),
                None => Vec::new(),
            };
            for rel in rels {
                if let Some(target) = self.load_rel(&uri, &rel) {
                    stack.push(target);
                }
            }
        }
    }

    fn ctx(&self, uri: &str) -> Option<&FileCtx> {
        if uri == self.current_uri {
            Some(&self.current)
        } else {
            self.files.get(uri)
        }
    }

    /// 按名字在当前文档及（传递）import 里找函数定义；找不到返回 None。
    fn find_func(&self, name: &str) -> Option<&FuncDef> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut stack = vec![self.current_uri.clone()];
        while let Some(uri) = stack.pop() {
            if !seen.insert(uri.clone()) {
                continue;
            }
            let Some(ctx) = self.ctx(&uri) else { continue };
            if let Some(fd) = ctx.prog.items.iter().find_map(|it| match it {
                Item::Func(f) if f.name == name => Some(f),
                _ => None,
            }) {
                return Some(fd);
            }
            for rel in &ctx.imports {
                if let Some(target) = self.resolve_uri(&uri, rel) {
                    stack.push(target);
                }
            }
        }
        None
    }

    /// 按名字在当前文档及（传递）import 里找结构体定义；找不到返回 None。
    fn find_struct(&self, name: &str) -> Option<&StructDef> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut stack = vec![self.current_uri.clone()];
        while let Some(uri) = stack.pop() {
            if !seen.insert(uri.clone()) {
                continue;
            }
            let Some(ctx) = self.ctx(&uri) else { continue };
            if let Some(s) = ctx.prog.items.iter().find_map(|it| match it {
                Item::Struct(s) if s.name == name => Some(s),
                _ => None,
            }) {
                return Some(s);
            }
            for rel in &ctx.imports {
                if let Some(target) = self.resolve_uri(&uri, rel) {
                    stack.push(target);
                }
            }
        }
        None
    }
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

/// `Pos`（1-based 字节列）→ 源码字节偏移；行列换算统一走 `LineMap`，不另算一套。
fn byte_off(map: &LineMap, p: crate::token::Pos) -> usize {
    map.line_start(p.line.saturating_sub(1)).unwrap_or(0) + p.col.saturating_sub(1) as usize
}

fn lsp_range_json(map: &LineMap, start: crate::token::Pos, end: crate::token::Pos, end_len: u32) -> J {
    let so = byte_off(map, start);
    let eo = byte_off(map, end) + end_len as usize;
    let (sl, sc) = map.lsp_pos(so);
    let (el, ec) = map.lsp_pos(eo);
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
    ])
}

fn selection_range_json(map: &LineMap, name_pos: crate::token::Pos, name: &str) -> J {
    let so = byte_off(map, name_pos);
    let eo = so + name.len();
    let (sl, sc) = map.lsp_pos(so);
    let (el, ec) = map.lsp_pos(eo);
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
    ])
}

/// `textDocument/documentSymbol`：单文件大纲；import 进来的符号不出现。
fn outline_json(map: &LineMap, syms: &[OutlineSymbol]) -> J {
    J::Arr(syms.iter().map(|s| outline_symbol_json(map, s)).collect())
}

fn outline_symbol_json(map: &LineMap, s: &OutlineSymbol) -> J {
    // LSP SymbolKind：Function=12，Struct=23，Field=8；extern 是函数声明，归 Function。
    let kind = match s.kind {
        OutlineKind::Func | OutlineKind::Extern => 12.0,
        OutlineKind::Struct => 23.0,
        OutlineKind::Field => 8.0,
    };
    let children: Vec<J> = s.children.iter().map(|c| outline_symbol_json(map, c)).collect();
    J::Obj(vec![
        ("name".into(), J::Str(s.name.clone())),
        ("kind".into(), J::Num(kind)),
        ("range".into(), lsp_range_json(map, s.start_pos, s.end_pos, s.end_len)),
        ("selectionRange".into(), selection_range_json(map, s.name_pos, &s.name)),
        ("children".into(), J::Arr(children)),
    ])
}

/// `textDocument/foldingRange`：折叠区间；列由 `LineMap` 从 token 位置换算。
fn folds_json(map: &LineMap, folds: &[crate::lsp_index::Fold]) -> J {
    J::Arr(
        folds
            .iter()
            .map(|f| {
                let so = byte_off(map, f.start_pos);
                let eo = byte_off(map, f.end_pos) + f.end_len as usize;
                let (_, sc) = map.lsp_pos(so);
                let (_, ec) = map.lsp_pos(eo);
                let mut obj = vec![
                    ("startLine".into(), J::Num(f.start_line as f64)),
                    ("endLine".into(), J::Num(f.end_line as f64)),
                    ("startCharacter".into(), J::Num(sc as f64)),
                    ("endCharacter".into(), J::Num(ec as f64)),
                ];
                if let Some(k) = &f.kind {
                    obj.push(("kind".into(), J::Str(k.clone())));
                }
                J::Obj(obj)
            })
            .collect(),
    )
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
    dep_cache: &DepRootCache,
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
        if let Some((imp_uri, imp_text)) = load_imported(imported, dep_cache, uri, &imp) {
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

// ---------------- 引用 textDocument/references ----------------

/// `textDocument/references`：返回工程内命中的所有引用位置（Location 数组）。
///
/// 覆盖：当前文档内的调用 / 定义；经 import（含传递 import、跨依赖根）可达的文件内同名
/// 函数 / 类型。局部变量 / 形参只收当前作用域行区间内的出现（与 rename 同口径）；
/// 其他文件不可能引用到局部符号。
///
/// 容错约定：光标处拿不到标识符、或符号在当前文档与全部可达文件里都查不到定义 →
/// 返回空数组 `[]`，不 panic、不中断会话。
fn references(
    imported: &mut HashMap<String, String>,
    docs: &HashMap<String, String>,
    dep_cache: &DepRootCache,
    uri: &str,
    line: u32,
    character: u32,
) -> J {
    let empty = J::Arr(vec![]);
    let text = match docs.get(uri) {
        Some(t) => t,
        None => return empty,
    };
    let map = LineMap::new(text);
    let off = match map.offset_at(line, character) {
        Some(o) => o,
        None => return empty,
    };
    let (ident, _, _) = match lsp_index::ident_at(text, off) {
        Some(x) => x,
        None => return empty,
    };

    let idx = lsp_index::build(text);
    let scope = lsp_index::scope_at(&idx, line);
    let is_local = scope
        .map(|s| {
            s.params.iter().any(|p| p == &ident) || s.locals.iter().any(|l| l == &ident)
        })
        .unwrap_or(false);

    // 跨文件可达集合：当前文档 + 传递 import（环保护在 Workspace 内按 canonical uri 去重）。
    let mut ws = Workspace::new(uri, text, imported, dep_cache);
    ws.ensure_transitive();

    let mut files: Vec<(String, String)> = vec![(uri.to_string(), text.to_string())];
    for furi in ws.files.keys() {
        if let Some(t) = imported.get(furi) {
            files.push((furi.clone(), t.clone()));
        }
    }

    // 符号必须在某处有定义：当前文档局部 / 形参、当前文档函数 / 类型，或某个可达文件里的
    // 函数 / 类型。三处都查不到 → 空数组（不把同名的无关标识符当引用返回）。
    let mut known = is_local
        || idx.defs.iter().any(|d| {
            d.name == ident && (d.kind == DefKind::Func || d.kind == DefKind::Type)
        });
    if !known {
        for (_furi, ftext) in &files {
            let fidx = lsp_index::build(ftext);
            if fidx.defs.iter().any(|d| {
                d.name == ident && (d.kind == DefKind::Func || d.kind == DefKind::Type)
            }) {
                known = true;
                break;
            }
        }
    }
    if !known {
        return empty;
    }

    let mut locs: Vec<J> = Vec::new();
    let mut seen: HashSet<(String, usize)> = HashSet::new();
    for (furi, ftext) in &files {
        let fmap = LineMap::new(ftext);
        for o in occurrences(ftext, &ident) {
            if is_local {
                // 局部符号只收当前文件作用域内；其他文件不可能引用到。
                if furi != uri {
                    continue;
                }
                let Some(sc) = scope else { continue };
                if o.line < sc.start_line || o.line > sc.end_line {
                    continue;
                }
            }
            if !seen.insert((furi.clone(), o.start)) {
                continue;
            }
            let (sl, sc_col) = fmap.lsp_pos(o.start);
            let (el, ec) = fmap.lsp_pos(o.end);
            locs.push(J::Obj(vec![
                ("uri".into(), J::Str(furi.clone())),
                (
                    "range".into(),
                    J::Obj(vec![
                        (
                            "start".into(),
                            J::Obj(vec![
                                ("line".into(), J::Num(sl as f64)),
                                ("character".into(), J::Num(sc_col as f64)),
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
            ]));
        }
    }
    J::Arr(locs)
}

// ---------------- 悬浮 textDocument/hover ----------------

/// 把 AST 静态类型渲染成展示字符串；拿不到具体类型时由调用方写「未知类型」。
fn ty_name(t: &Type) -> String {
    match t {
        Type::Int => "int".into(),
        Type::Int32 => "int32".into(),
        Type::Int64 => "int64".into(),
        Type::Float => "float".into(),
        Type::Bool => "bool".into(),
        Type::Str => "string".into(),
        Type::Void => "void".into(),
        Type::Ptr(x) => format!("ptr<{}>", ty_name(x)),
        Type::Array(x) => format!("{}[]", ty_name(x)),
        Type::Map(k, v) => format!("map[{}, {}]", ty_name(k), ty_name(v)),
        Type::Chan(x) => format!("chan<{}>", ty_name(x)),
        Type::Future(x) => format!("future<{}>", ty_name(x)),
        Type::Shared(x) => format!("shared<{}>", ty_name(x)),
        Type::Fn(ps, r) => format!(
            "fn({}) -> {}",
            ps.iter().map(ty_name).collect::<Vec<_>>().join(", "),
            ty_name(r)
        ),
        Type::Named(s) => s.clone(),
        Type::Inst(s, args) => format!(
            "{}<{}>",
            s,
            args.iter().map(ty_name).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// 内建表登记的静态类型约束 → 展示名。
fn builtin_ty_name(t: BuiltinTy) -> &'static str {
    match t {
        BuiltinTy::Any => "any",
        BuiltinTy::Int => "int",
        BuiltinTy::Float => "float",
        BuiltinTy::Bool => "bool",
        BuiltinTy::Str => "string",
        BuiltinTy::ArrayStr => "string[]",
        BuiltinTy::Void => "void",
    }
}

/// 一个词法作用域层：起止行区间 + 层内绑定（名字 → 显式注解类型 / 初始化表达式）。
/// 函数形参层、块层、if/while/for 体层、闭包体及其形参层各自成层；
/// 层按外层→内层顺序入栈，解析时内层同名绑定覆盖外层。
#[derive(Debug, Clone)]
struct ScopeLayer {
    start_line: u32,
    end_line: u32,
    binds: HashMap<String, (Option<Type>, Option<Exp>)>,
}

fn block_range(b: &Block) -> (u32, u32) {
    // poss 是 1-based 行号；LSP 光标行是 0-based，这里统一换算到 0-based。
    let start = b.poss.first().map(|p| p.line.saturating_sub(1)).unwrap_or(0);
    let end = b.poss.last().map(|p| p.line.saturating_sub(1)).unwrap_or(start);
    (start, end)
}

/// 收集全文档作用域层：函数形参层在外，嵌套块 / 闭包体依次追加在内层。
fn collect_program(prog: &Program) -> Vec<ScopeLayer> {
    let mut layers: Vec<ScopeLayer> = Vec::new();
    for it in &prog.items {
        match it {
            Item::Func(f) => {
                let (start, end) = block_range(&f.body);
                let idx = layers.len();
                layers.push(ScopeLayer {
                    start_line: start,
                    end_line: end,
                    binds: HashMap::new(),
                });
                for p in &f.params {
                    layers[idx].binds.insert(p.name.clone(), (Some(p.ty.clone()), None));
                }
                collect_block_into(&f.body, idx, &mut layers);
            }
            Item::Extern(e) => {
                let binds = e
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), (Some(p.ty.clone()), None)))
                    .collect();
                layers.push(ScopeLayer { start_line: 0, end_line: u32::MAX, binds });
            }
            Item::Struct(_) => {}
        }
    }
    layers
}

/// 把块内直接局部绑定记入父层；嵌套块 / 闭包各自追加子层。
fn collect_block_into(b: &Block, parent: usize, layers: &mut Vec<ScopeLayer>) {
    for s in &b.stats {
        match s {
            Stat::Local { binds, init } => {
                for (i, bd) in binds.iter().enumerate() {
                    layers[parent]
                        .binds
                        .insert(bd.name.clone(), (bd.ty.clone(), init.get(i).cloned()));
                }
                for e in init {
                    scan_closures(e, layers);
                }
            }
            Stat::Assign { target, value } => {
                let _ = target;
                scan_closures(value, layers);
            }
            Stat::Call(e) => scan_closures(e, layers),
            Stat::If { arms, els } => {
                for (c, blk) in arms {
                    scan_closures(c, layers);
                    push_child_block(blk, layers);
                }
                if let Some(blk) = els {
                    push_child_block(blk, layers);
                }
            }
            Stat::While { cond, body } => {
                scan_closures(cond, layers);
                push_child_block(body, layers);
            }
            Stat::ForNum { var, lo, hi, step, body, .. } => {
                scan_closures(lo, layers);
                scan_closures(hi, layers);
                if let Some(st) = step {
                    scan_closures(st, layers);
                }
                let idx = push_child_block(body, layers);
                layers[idx].binds.insert(var.clone(), (Some(Type::Int), None));
            }
            Stat::ForIn { vars, iter, body } => {
                scan_closures(iter, layers);
                let idx = push_child_block(body, layers);
                for v in vars {
                    layers[idx].binds.insert(v.clone(), (None, None));
                }
            }
            Stat::Return(Some(e)) => scan_closures(e, layers),
            Stat::Return(None) | Stat::Break | Stat::Continue => {}
        }
    }
}

/// 为一个块开子层并压栈，返回新层下标。
fn push_child_block(blk: &Block, layers: &mut Vec<ScopeLayer>) -> usize {
    let (start, end) = block_range(blk);
    let idx = layers.len();
    layers.push(ScopeLayer { start_line: start, end_line: end, binds: HashMap::new() });
    collect_block_into(blk, idx, layers);
    idx
}

/// 递归扫描表达式里的闭包字面量：每个闭包开一层（形参 + 体内局部）。
fn scan_closures(e: &Exp, layers: &mut Vec<ScopeLayer>) {
    match e {
        Exp::Closure { params, body, .. } => {
            let idx = push_child_block(body, layers);
            for p in params {
                layers[idx].binds.insert(p.name.clone(), (Some(p.ty.clone()), None));
            }
        }
        Exp::Unary(_, a) | Exp::SharedCtor(_, a) | Exp::Index(a, _) | Exp::Question(a, _) => {
            scan_closures(a, layers)
        }
        Exp::Binary(_, a, b) => {
            scan_closures(a, layers);
            scan_closures(b, layers);
        }
        Exp::Call(c, args) => {
            scan_closures(c, layers);
            for a in args {
                scan_closures(a, layers);
            }
        }
        Exp::Field(a, _) => scan_closures(a, layers),
        Exp::ArrayLit(items) => {
            for a in items {
                scan_closures(a, layers);
            }
        }
        Exp::MapLit(entries) => {
            for en in entries {
                scan_closures(&en.val, layers);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                scan_closures(v, layers);
            }
        }
        Exp::Spawn(_, args) => {
            for a in args {
                scan_closures(a, layers);
            }
        }
        _ => {}
    }
}

/// 按光标行解析名字：落在区间内的层依次覆盖，内层同名绑定胜出。
fn resolve_binding<'a>(
    layers: &'a [ScopeLayer],
    line: u32,
    name: &str,
) -> Option<&'a (Option<Type>, Option<Exp>)> {
    let mut hit: Option<&'a (Option<Type>, Option<Exp>)> = None;
    for l in layers {
        if l.start_line <= line && line <= l.end_line {
            if let Some(b) = l.binds.get(name) {
                hit = Some(b);
            }
        }
    }
    hit
}

/// 从表达式保守推断静态类型；推不出返回 None（展示层写「未知类型」，不臆测）。
/// 函数 / 结构体定义跨当前文档与（传递）import 查找，见 [`Workspace`]。
fn infer_exp(ws: &Workspace, layers: &[ScopeLayer], line: u32, e: &Exp) -> Option<Type> {
    match e {
        Exp::Int(_) => Some(Type::Int),
        Exp::Float(_) => Some(Type::Float),
        Exp::Str(_) => Some(Type::Str),
        Exp::Bool(_) => Some(Type::Bool),
        Exp::StructLit(n, _, _) => Some(Type::Named(n.clone())),
        Exp::ArrayLit(items) => items
            .first()
            .and_then(|x| infer_exp(ws, layers, line, x))
            .map(|elem| Type::Array(Box::new(elem))),
        Exp::MapLit(entries) => entries.first().and_then(|en| {
            let k = match &en.key {
                // 名字键按 checker 口径记为 string；表达式键推不出时保守回退 string，不猜其他类型
                MapKey::Name(_) => Type::Str,
                MapKey::Expr(e) => infer_exp(ws, layers, line, e).unwrap_or(Type::Str),
            };
            let v = infer_exp(ws, layers, line, &en.val)?;
            Some(Type::Map(Box::new(k), Box::new(v)))
        }),
        Exp::Call(callee, _) => match callee.as_ref() {
            Exp::Name(n) => ws.find_func(n).map(|f| f.ret.clone()),
            _ => None,
        },
        Exp::Index(container, _) => {
            let t = infer_exp(ws, layers, line, container)?;
            match t {
                Type::Array(inner) => Some(*inner),
                Type::Map(_, v) => Some(*v),
                Type::Str => Some(Type::Int),
                _ => None,
            }
        }
        Exp::Field(base, f) => {
            let t = infer_exp(ws, layers, line, base)?;
            // fn 类型在语法里没有成员：不猜字段，交给展示层写「不支持」
            if matches!(t, Type::Fn(..)) {
                return None;
            }
            resolve_field(ws, &t, f)
        }
        Exp::Name(n) => resolve_base(ws, layers, line, n),
        _ => None,
    }
}

/// 基点名字解析：优先显式注解，无注解再从初始化表达式推断。
fn resolve_base(ws: &Workspace, layers: &[ScopeLayer], line: u32, name: &str) -> Option<Type> {
    let b = resolve_binding(layers, line, name)?;
    match &b.0 {
        Some(ty) => Some(ty.clone()),
        None => b.1.as_ref().and_then(|e| infer_exp(ws, layers, line, e)),
    }
}

fn local_content(
    ws: &Workspace,
    layers: &[ScopeLayer],
    line: u32,
    name: &str,
    info: &(Option<Type>, Option<Exp>),
) -> String {
    match &info.0 {
        Some(ty) => format!("{name}: {}", ty_name(ty)),
        None => match &info.1 {
            Some(e) => match infer_exp(ws, layers, line, e) {
                Some(t) => format!("{name}: {}（由初始化表达式推断）", ty_name(&t)),
                None => format!("{name}: 未知类型"),
            },
            None => format!("{name}: 未知类型"),
        },
    }
}

fn func_content(f: &FuncDef) -> String {
    let ps: Vec<String> = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, ty_name(&p.ty)))
        .collect();
    format!("function {}({}) -> {}", f.name, ps.join(", "), ty_name(&f.ret))
}

fn builtin_content(sig: &BuiltinSig) -> String {
    let ps: Vec<String> = sig.params.iter().map(|t| builtin_ty_name(*t).to_string()).collect();
    let sig_line = format!("{}({}) -> {}", sig.name, ps.join(", "), builtin_ty_name(sig.ret));
    format!("{sig_line}\n\n{}", sig.doc)
}

fn struct_content(s: &StructDef) -> String {
    let mut lines = vec![format!("type {}", s.name)];
    for f in &s.fields {
        lines.push(format!("{}: {}", f.name, ty_name(&f.ty)));
    }
    lines.join("\n")
}

/// chan<T> 方法签名表（证据：checker.rs `check_method`、interp.rs `call_method`、
/// 规格成员表 452；三处名单一致）。拿不到匹配方法返回 None。
fn chan_method(elem: &Type, m: &str) -> Option<Type> {
    match m {
        "send" => Some(Type::Fn(vec![elem.clone()], Box::new(Type::Void))),
        "recv" => Some(Type::Fn(vec![], Box::new(elem.clone()))),
        "close" => Some(Type::Fn(vec![], Box::new(Type::Void))),
        "is_closed" => Some(Type::Fn(vec![], Box::new(Type::Bool))),
        "len" => Some(Type::Fn(vec![], Box::new(Type::Int))),
        _ => None,
    }
}

/// future<T> 方法：`get() -> T`（证据：checker.rs `check_method`、interp.rs `call_method`、
/// 规格成员表 453）。
fn future_method(elem: &Type, m: &str) -> Option<Type> {
    match m {
        "get" => Some(Type::Fn(vec![], Box::new(elem.clone()))),
        _ => None,
    }
}

/// shared<T> 方法：`load/store/fetch_add/compare_exchange`（证据：checker.rs
/// `check_method`、interp.rs `call_method`、规格成员表 454）。`fetch_add` 仅 shared[int]、
/// `compare_exchange` 仅 int/bool 的约束由 checker 裁决；这里只给展示签名，不臆测额外成员。
fn shared_method(elem: &Type, m: &str) -> Option<Type> {
    match m {
        "load" => Some(Type::Fn(vec![], Box::new(elem.clone()))),
        "store" => Some(Type::Fn(vec![elem.clone()], Box::new(Type::Void))),
        "fetch_add" => Some(Type::Fn(vec![], Box::new(Type::Int))),
        "compare_exchange" => Some(Type::Fn(vec![], Box::new(Type::Bool))),
        _ => None,
    }
}

/// 在跨文件工作区里解析一个字段 / 方法成员的类型。
///
/// - 命名结构体 / 结构体数组：跨当前文档与（传递）import 找结构体定义；
/// - chan / future / shared：按上表给真实方法签名；
/// - 其余接收者（int / map / string / fn 等）：拿不到就 None，展示层写「未知类型」
///   或「不支持」，不臆测。
fn resolve_field(ws: &Workspace, t: &Type, field: &str) -> Option<Type> {
    match t {
        Type::Named(n) => ws
            .find_struct(n)
            .and_then(|s| s.fields.iter().find(|f| f.name == field).map(|f| f.ty.clone())),
        Type::Array(inner) => match &**inner {
            Type::Named(n) => ws
                .find_struct(n)
                .and_then(|s| s.fields.iter().find(|f| f.name == field).map(|f| f.ty.clone())),
            _ => None,
        },
        Type::Chan(elem) => chan_method(elem, field),
        Type::Future(elem) => future_method(elem, field),
        Type::Shared(elem) => shared_method(elem, field),
        _ => None,
    }
}

/// 后缀链节点：`Name ( Call )? ( [ Index ] )? ( . Field )*` 的语法树。
enum Chain {
    Base(String),
    Call(Box<Chain>),
    Index(Box<Chain>),
    Field(Box<Chain>, String),
}

/// 从右括号 / 右方括号向左配到对应的开括号；不配平返回 None。
fn match_close(toks: &[Token], close: usize, open: Sym, close_sym: Sym) -> Option<usize> {
    let mut depth: i32 = 0;
    let mut i = close;
    loop {
        match toks[i].tok {
            Tok::Sym(o) if o == open => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            Tok::Sym(c) if c == close_sym => depth += 1,
            _ => {}
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
}

/// 解析以 `k` 为最右 token 的表达式后缀链；链头不是合法基点返回 None。
fn parse_chain(toks: &[Token], k: usize) -> Option<Chain> {
    match &toks[k].tok {
        Tok::Name(n) => match toks.get(k - 1).map(|t| &t.tok) {
            Some(Tok::Sym(Sym::Dot)) => {
                let base = parse_chain(toks, k - 2)?;
                Some(Chain::Field(Box::new(base), n.clone()))
            }
            Some(Tok::Sym(Sym::RParen)) => {
                let li = match_close(toks, k - 1, Sym::LParen, Sym::RParen)?;
                let callee = parse_chain(toks, li - 1)?;
                Some(Chain::Call(Box::new(callee)))
            }
            Some(Tok::Sym(Sym::RBracket)) => {
                let li = match_close(toks, k - 1, Sym::LBracket, Sym::RBracket)?;
                let base = parse_chain(toks, li - 1)?;
                Some(Chain::Index(Box::new(base)))
            }
            _ => Some(Chain::Base(n.clone())),
        },
        Tok::Sym(Sym::RParen) => {
            let li = match_close(toks, k, Sym::LParen, Sym::RParen)?;
            let callee = parse_chain(toks, li - 1)?;
            Some(Chain::Call(Box::new(callee)))
        }
        Tok::Sym(Sym::RBracket) => {
            let li = match_close(toks, k, Sym::LBracket, Sym::RBracket)?;
            let base = parse_chain(toks, li - 1)?;
            Some(Chain::Index(Box::new(base)))
        }
        _ => None,
    }
}

/// 后缀链求值结果：拿到类型；或接收者类型存在但该成员在语法上不支持（fn 类型）。
enum ChainOutcome {
    Ty(Type),
    Unsupported,
}

/// 逐段求链类型：任一段拿不到类型就整体返回 None（展示层写未知类型，不臆测）。
fn eval_chain(ws: &Workspace, layers: &[ScopeLayer], line: u32, chain: &Chain) -> Option<ChainOutcome> {
    match chain {
        Chain::Base(n) => resolve_base(ws, layers, line, n).map(ChainOutcome::Ty),
        Chain::Call(callee) => match callee.as_ref() {
            Chain::Base(n) => ws.find_func(n).map(|f| ChainOutcome::Ty(f.ret.clone())),
            _ => None,
        },
        Chain::Index(base) => {
            let out = eval_chain(ws, layers, line, base)?;
            let t = match out {
                ChainOutcome::Ty(t) => t,
                ChainOutcome::Unsupported => return Some(out),
            };
            match t {
                Type::Array(inner) => Some(ChainOutcome::Ty(*inner)),
                Type::Map(_, v) => Some(ChainOutcome::Ty(*v)),
                Type::Str => Some(ChainOutcome::Ty(Type::Int)),
                _ => None,
            }
        }
        Chain::Field(base, f) => {
            let out = eval_chain(ws, layers, line, base)?;
            let t = match out {
                ChainOutcome::Ty(t) => t,
                ChainOutcome::Unsupported => return Some(out),
            };
            // fn 类型在语法里没有成员：不猜字段
            if matches!(t, Type::Fn(..)) {
                return Some(ChainOutcome::Unsupported);
            }
            resolve_field(ws, &t, f).map(ChainOutcome::Ty)
        }
    }
}

/// 成员访问链 `p.x` / `f().x` / `arr[i].x.y` 与构造字面量 `Point { x = ... }` 里的字段 hover。
/// 只能定位到定义结构体时给字段类型；定位不到写「未知类型」，不臆测。
fn field_access_content(
    ws: &Workspace,
    layers: &[ScopeLayer],
    line: u32,
    text: &str,
    ident: &str,
    start: usize,
) -> Option<String> {
    let toks = crate::lexer::lex(text).ok()?;
    let map = LineMap::new(text);
    let ti = toks.iter().position(|t| {
        let s = map.line_start(t.pos.line.saturating_sub(1)).unwrap_or(0)
            + t.pos.col.saturating_sub(1) as usize;
        let len = match &t.tok {
            Tok::Name(n) => n.len(),
            Tok::Str(b) => b.len(),
            _ => 0,
        };
        s <= start && start < s + len.max(1)
    })?;
    let prev = toks.get(ti.saturating_sub(1));

    // 构造字面量：`Ctor { field = ... }`
    if let Some(prev_t) = prev {
        if matches!(prev_t.tok, Tok::Sym(Sym::LBrace)) {
            let ctor = toks.get(ti.checked_sub(2)?)?;
            let ctor_name = match &ctor.tok {
                Tok::Name(n) => n.as_str(),
                _ => return None,
            };
            return Some(match ws.find_struct(ctor_name) {
                Some(s) => match s.fields.iter().find(|f| f.name == ident) {
                    Some(f) => format!("{ident}: {}", ty_name(&f.ty)),
                    None => format!("{ident}: 未知类型"),
                },
                None => format!("{ident}: 未知类型"),
            });
        }
    }

    // 成员访问：`base.field`，base 可以是局部 / 形参、函数调用、下标链或其嵌套组合
    if let Some(prev_t) = prev {
        if matches!(prev_t.tok, Tok::Sym(Sym::Dot)) {
            let chain = parse_chain(&toks, ti)?;
            return Some(match eval_chain(ws, layers, line, &chain) {
                Some(ChainOutcome::Ty(ty)) => format!("{ident}: {}", ty_name(&ty)),
                Some(ChainOutcome::Unsupported) => {
                    format!("{ident}: 不支持，fn 类型在语法里没有成员")
                }
                None => format!("{ident}: 未知类型"),
            });
        }
    }
    None
}

/// `textDocument/hover`：返回 `{ contents: { kind, value }, range }`；
/// 光标不在可识别符号上时返回 `null`（不是错误、不 panic、不退出）。
fn hover(
    imported: &mut HashMap<String, String>,
    docs: &HashMap<String, String>,
    dep_cache: &DepRootCache,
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
    let (ident, start, end) = match lsp_index::ident_at(text, off) {
        Some(x) => x,
        None => return J::Null,
    };

    let mut ws = Workspace::new(uri, text, imported, dep_cache);
    // 预加载全部传递 import（环保护在 ensure_transitive / find_* 内按 canonical uri 去重）
    ws.ensure_transitive();

    let range = {
        let (sl, sc) = map.lsp_pos(start);
        let (el, ec) = map.lsp_pos(end);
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
        ])
    };

    let layers = &ws.current.layers;

    let content: Option<String> = (|| {
        // 5) 成员访问链 / 构造字面量字段：优先于局部同名绑定判定；
        //    非成员上下文（局部 / 形参 / 函数名 / 类型名）这里返回 None 继续往下走。
        if let Some(c) = field_access_content(&ws, layers, line, text, &ident, start) {
            return Some(c);
        }
        // 1) 当前作用域层内的形参 / local（内层遮蔽优先，出块回退外层）
        if let Some(info) = resolve_binding(layers, line, &ident) {
            return Some(local_content(&ws, layers, line, &ident, info));
        }
        // 2) 内建名：签名 + builtins.rs 的 doc 文案
        if let Some(sig) = crate::builtins::find(&ident) {
            return Some(builtin_content(sig));
        }
        // 3) 当前文档用户函数：签名（参数 + -> 返回类型）
        if let Some(f) = ws.current.prog.items.iter().find_map(|it| match it {
            Item::Func(f) if f.name == ident => Some(f),
            _ => None,
        }) {
            return Some(func_content(f));
        }
        // 4) 当前文档 struct 类型名：类型名 + 字段摘要
        if let Some(s) = ws.current.prog.items.iter().find_map(|it| match it {
            Item::Struct(s) if s.name == ident => Some(s),
            _ => None,
        }) {
            return Some(struct_content(s));
        }
        // 6) import（含传递 import）进来的模块里的函数 / 类型（跨文件兜底）
        if let Some(f) = ws.find_func(&ident) {
            return Some(func_content(f));
        }
        if let Some(s) = ws.find_struct(&ident) {
            return Some(struct_content(s));
        }
        None
    })();

    match content {
        Some(value) => J::Obj(vec![
            (
                "contents".into(),
                J::Obj(vec![
                    ("kind".into(), J::Str("markdown".into())),
                    ("value".into(), J::Str(value)),
                ]),
            ),
            ("range".into(), range),
        ]),
        None => J::Null,
    }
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
    dep_cache: &DepRootCache,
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
                    if let Some((imp_uri, imp_text)) = load_imported(imported, dep_cache, uri, &imp) {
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
    // 依赖根传递展开缓存：toml 目录 → 去重后的根列表（会话内复用）
    let dep_cache = DepRootCache::new();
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
                            ("hoverProvider".into(), J::Bool(true)),
                            ("referencesProvider".into(), J::Bool(true)),
                            ("renameProvider".into(), J::Bool(true)),
                            ("documentRangeFormattingProvider".into(), J::Bool(true)),
                            ("documentSymbolProvider".into(), J::Bool(true)),
                            ("foldingRangeProvider".into(), J::Bool(true)),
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
                    if let Some((_, t)) = load_imported(&mut imported_cache, &dep_cache, &uri, &imp) {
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
                respond(&mut out, &id, definition(&mut imported_cache, &docs, &dep_cache, &uri, line, character));
            }
            "textDocument/hover" => {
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
                respond(&mut out, &id, hover(&mut imported_cache, &docs, &dep_cache, &uri, line, character));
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
                match rename(&mut imported_cache, &docs, &dep_cache, &uri, line, character, &new_name) {
                    Ok(edits) => respond(&mut out, &id, edits),
                    Err((code, msg)) => respond_err(&mut out, &id, code, &msg),
                }
            }
            "textDocument/references" => {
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
                respond(
                    &mut out,
                    &id,
                    references(&mut imported_cache, &docs, &dep_cache, &uri, line, character),
                );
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
            "textDocument/documentSymbol" => {
                let doc = params.get("textDocument");
                let uri = doc
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let text = match docs.get(&uri) {
                    Some(t) => t.clone(),
                    // 文档没打开：返回空数组，不报错
                    None => {
                        respond(&mut out, &id, J::Arr(vec![]));
                        continue;
                    }
                };
                let map = LineMap::new(&text);
                let syms = lsp_index::build_outline(&text);
                respond(&mut out, &id, outline_json(&map, &syms));
            }
            "textDocument/foldingRange" => {
                let doc = params.get("textDocument");
                let uri = doc
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let text = match docs.get(&uri) {
                    Some(t) => t.clone(),
                    None => {
                        respond(&mut out, &id, J::Arr(vec![]));
                        continue;
                    }
                };
                let map = LineMap::new(&text);
                let folds = lsp_index::build_folds(&text);
                respond(&mut out, &id, folds_json(&map, &folds));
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

// ---------------- 依赖根解析单测（纯函数，不启 LSP 会话） ----------------

#[cfg(test)]
mod import_deps_tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// 每个用例独占一个临时目录，避免并行用例互相读到截断夹具。
    fn fresh_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lumen-lsp-deps-{}-{}-{}",
            std::process::id(),
            tag,
            n
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &PathBuf, content: &str) {
        std::fs::write(path, content).unwrap();
    }

    /// 单测适配：每次调用自带一份依赖根缓存（单测之间不共享状态）。
    fn resolve(dir: &std::path::Path, rel: &str) -> Option<PathBuf> {
        let cache = DepRootCache::new();
        resolve_import_candidate(&cache, dir, rel)
    }

    /// 单测适配：解析一份 toml 展开后的依赖根列表。
    fn roots(dir: &std::path::Path) -> Vec<PathBuf> {
        let cache = DepRootCache::new();
        cache.roots_for(dir)
    }

    /// ① 同目录优先：同目录与依赖根都有 `util.lm` 时，必须落到同目录那个。
    #[test]
    fn same_dir_shadows_dep_root() {
        let root = fresh_dir("shadow");
        let proj = root.join("proj");
        let shared = root.join("shared");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        write(&proj.join("lumen.toml"), "[deps]\nlib = \"../shared\"\n");
        write(&proj.join("main.lm"), "import \"util.lm\"\n");
        write(&proj.join("util.lm"), "function localOnly(): void\nend\n");
        write(&shared.join("util.lm"), "function sharedOnly(): void\nend\n");

        let got = resolve(&proj, "util.lm").expect("同目录应命中");
        assert_eq!(got, proj.join("util.lm"));
    }

    /// ② 回退依赖根：同目录没有时，按 toml 声明的依赖根解析。
    #[test]
    fn fallback_to_dep_root() {
        let root = fresh_dir("deproot");
        let proj = root.join("proj");
        let shared = root.join("shared");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        write(&proj.join("lumen.toml"), "[deps]\nlib = \"../shared\"\n");
        write(&proj.join("main.lm"), "import \"util.lm\"\n");
        write(&shared.join("util.lm"), "function depOnly(): void\nend\n");

        let got = resolve(&proj, "util.lm").expect("依赖根应命中");
        assert_eq!(got, shared.join("util.lm"));
    }

    /// ③ 路径拼接：依赖根带 `..`（`../shared`），import 相对路径带子目录，
    ///    按 toml 目录拼接后规范化命中。
    #[test]
    fn dep_root_dotdot_join_with_subdir() {
        let root = fresh_dir("dotdot");
        let proj = root.join("proj");
        let shared = root.join("shared");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(shared.join("src")).unwrap();
        write(&proj.join("lumen.toml"), "[deps]\nlib = \"../shared\"\n");
        write(&shared.join("src/util.lm"), "function f(): void\nend\n");

        let got = resolve(&proj, "src/util.lm").expect(".. 拼接后应命中");
        assert_eq!(got, shared.join("src/util.lm"));
    }

    /// ④ 绝对路径依赖根：raw 为绝对路径时原样采用，不按 toml 目录二次拼接。
    #[test]
    fn absolute_dep_root() {
        let root = fresh_dir("absroot");
        let proj = root.join("proj");
        let shared = root.join("shared");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        let abs_shared = std::fs::canonicalize(&shared).unwrap();
        write(
            &proj.join("lumen.toml"),
            &format!("[deps]\nlib = \"{}\"\n", abs_shared.display()),
        );
        write(&proj.join("main.lm"), "import \"util.lm\"\n");
        write(&shared.join("util.lm"), "function f(): void\nend\n");

        let got = resolve(&proj, "util.lm").expect("绝对依赖根应命中");
        assert_eq!(got, abs_shared.join("util.lm"));
    }

    /// ⑤ deps 缺失：声明的依赖目录不存在 / 不是目录 → 跳过，不 panic；
    ///    另一个存在的依赖根照常命中。
    #[test]
    fn missing_dep_root_is_skipped() {
        let root = fresh_dir("missing");
        let proj = root.join("proj");
        let shared = root.join("shared");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        write(
            &proj.join("lumen.toml"),
            "[deps]\nghost = \"../nope\"\nlib = \"../shared\"\n",
        );
        write(&proj.join("main.lm"), "import \"util.lm\"\n");
        write(&shared.join("util.lm"), "function f(): void\nend\n");

        let roots = roots(&proj);
        let shared_canon = std::fs::canonicalize(&shared).unwrap();
        assert_eq!(roots, vec![shared_canon.clone()]);

        let got = resolve(&proj, "util.lm").expect("存在的依赖根应命中");
        assert_eq!(got, shared_canon.join("util.lm"));
    }

    /// ⑥ lumen.toml 损坏（非 UTF-8 乱码）→ 依赖根列表为空，不 panic；
    ///    同目录仍可命中，依赖根回退为空。
    #[test]
    fn corrupt_toml_returns_empty_roots() {
        let root = fresh_dir("corrupt");
        let proj = root.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join("lumen.toml"), &[0xFFu8, 0xFE, 0x00, 0x01]).unwrap();
        write(&proj.join("main.lm"), "import \"util.lm\"\n");
        write(&proj.join("util.lm"), "function f(): void\nend\n");

        assert!(roots(&proj.join("main.lm")).is_empty());
        // 同目录文件不受损坏 toml 影响
        let got = resolve(&proj, "util.lm").expect("同目录应命中");
        assert_eq!(got, proj.join("util.lm"));
        // 同目录与依赖根都没有 → None
        assert!(resolve(&proj, "ghost.lm").is_none());
    }

    /// ⑦ 向上查找：文件在嵌套子目录，toml 在上一级，能被找到。
    #[test]
    fn upward_walk_finds_nearest_toml() {
        let root = fresh_dir("upward");
        let proj = root.join("proj");
        let shared = root.join("shared");
        let src = proj.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        write(&proj.join("lumen.toml"), "[deps]\nlib = \"../shared\"\n");
        write(&src.join("main.lm"), "import \"util.lm\"\n");
        write(&shared.join("util.lm"), "function f(): void\nend\n");

        let got = resolve(&src, "util.lm").expect("向上找 toml 后应命中");
        assert_eq!(got, shared.join("util.lm"));
    }

    /// ⑧ 全工程都找不到目标文件 → None，不猜路径。
    #[test]
    fn missing_target_returns_none() {
        let root = fresh_dir("none");
        let proj = root.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        write(&proj.join("lumen.toml"), "[deps]\nlib = \"../shared\"\n");
        write(&proj.join("main.lm"), "import \"ghost.lm\"\n");
        assert!(resolve(&proj, "ghost.lm").is_none());
    }
}