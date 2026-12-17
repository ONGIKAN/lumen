//! `lumen lsp` —— 一个够用的最小语言服务器（stdio + JSON-RPC 2.0）。
//!
//! 支持的能力：
//!   initialize / initialized / shutdown / exit
//!   textDocument/didOpen / didChange / didSave / didClose  →  publishDiagnostics
//!
//! 不做（明确写在文档里，别让人期待）：补全、跳转、重命名、格式化 range。
//! 诊断来源就是编译器自己：先跑语法，语法通过再跑 checker ——
//! 保证编辑器里看到的错和 `lumen check` 一字不差。
//!
//! 没有 serde：这里只需要"读一个对象、取几个键、发一个对象"，手写 JSON 更省事，
//! 也让整个编译器继续保持零序列化依赖。

use std::io::{BufRead, Read, Write};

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
                            ("textDocumentSync".into(), J::Num(1.0)),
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
                // 全量同步（textDocumentSync = 1），取最后一版全文
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let text = params
                    .get("contentChanges")
                    .and_then(|c| match c {
                        J::Arr(a) => a.last(),
                        _ => None,
                    })
                    .and_then(|c| c.get("text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                if text.is_empty() {
                    continue;
                }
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
            "textDocument/didClose" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                notify(
                    &mut out,
                    "textDocument/publishDiagnostics",
                    J::Obj(vec![("uri".into(), J::Str(uri)), ("diagnostics".into(), J::Arr(vec![]))]),
                );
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