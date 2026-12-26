//! LSP 集成测试共用的子进程封装：起 `lumen lsp`，按 Content-Length 帧收发 JSON-RPC。
//!
//! 二进制路径优先用 cargo 注入的 `CARGO_BIN_EXE_lumen`，兜底 target/debug 与 target/release，
//! 不假设测试时的 cwd。

use std::io::{BufReader, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

/// 解析后的迷你 JSON 值（只够测试断言用，不参与编译器本体）。
#[derive(Debug, Clone)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, k: &str) -> Option<&Json> {
        match self {
            Json::Obj(m) => m.iter().find(|(n, _)| n == k).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Num(n) => Some(*n as i64),
            _ => None,
        }
    }
}

struct Jp<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Jp<'a> {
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
    fn value(&mut self) -> Option<Json> {
        self.ws();
        match self.peek() {
            b'n' => {
                self.i += 4;
                Some(Json::Null)
            }
            b't' => {
                self.i += 4;
                Some(Json::Bool(true))
            }
            b'f' => {
                self.i += 5;
                Some(Json::Bool(false))
            }
            b'"' => self.string().map(Json::Str),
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
                Some(Json::Arr(v))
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
                Some(Json::Obj(m))
            }
            _ => {
                let st = self.i;
                while self.i < self.b.len()
                    && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                {
                    self.i += 1;
                }
                let s = std::str::from_utf8(&self.b[st..self.i]).ok()?;
                s.parse::<f64>().ok().map(Json::Num)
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
                    let start = self.i - 1;
                    let mut end = self.i;
                    while end < self.b.len() && (self.b[end] & 0xC0) == 0x80 {
                        end += 1;
                    }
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

pub fn parse_json(s: &str) -> Option<Json> {
    let mut p = Jp { b: s.as_bytes(), i: 0 };
    p.value()
}

/// JSON 字符串转义（拼 didOpen 文本时用）。
pub fn jesc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

fn bin_path() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let root = PathBuf::from(&manifest).parent().expect("crate root").to_path_buf();
    for cand in [root.join("target/debug/lumen"), root.join("target/release/lumen")] {
        if cand.exists() {
            return cand;
        }
    }
    root.join("target/debug/lumen")
}

pub struct Lsp {
    #[allow(dead_code)]
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<std::process::ChildStdout>,
    next_id: i64,
    init_caps: Option<Json>,
}

impl Lsp {
    pub fn spawn() -> Lsp {
        let mut child = Command::new(bin_path())
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("启动 lumen lsp 子进程");
        let stdin = child.stdin.take().expect("stdin");
        let reader = BufReader::new(child.stdout.take().expect("stdout"));
        let mut lsp = Lsp { child, stdin, reader, next_id: 0, init_caps: None };
        lsp.handshake();
        lsp
    }

    fn handshake(&mut self) {
        self.raw_send(
            r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"capabilities":{}}}"#,
        );
        let raw = self.recv_body();
        let msg = parse_json(&raw).expect("initialize 响应是合法 JSON");
        self.init_caps = msg.get("result").and_then(|r| r.get("capabilities")).cloned();
        self.raw_send(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#);
    }

    /// initialize 响应里声明的 capabilities（只读快照）。
    pub fn capabilities(&self) -> Option<&Json> {
        self.init_caps.as_ref()
    }

    fn raw_send(&mut self, body: &str) {
        let header = format!("Content-Length: {}\r\n\r\n", body.as_bytes().len());
        self.stdin
            .write_all(header.as_bytes())
            .expect("写帧头");
        self.stdin.write_all(body.as_bytes()).expect("写帧体");
        self.stdin.flush().expect("flush stdin");
    }

    fn recv_body(&mut self) -> String {
        let mut len: usize = 0;
        loop {
            let mut line = String::new();
            self.reader.read_line(&mut line).expect("读帧头");
            let t = line.trim_end();
            if t.is_empty() {
                break;
            }
            if let Some(v) = t.strip_prefix("Content-Length:") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
        let mut buf = vec![0u8; len];
        self.reader.read_exact(&mut buf).expect("读帧体");
        String::from_utf8(buf).expect("帧体是合法 UTF-8")
    }

    /// 发一个请求，返回原始响应帧体；跳过服务器主动推的诊断通知。
    pub fn request_raw(&mut self, method: &str, params: &Json) -> String {
        let id = self.next_id;
        self.next_id += 1;
        let body = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"{}\",\"params\":{}}}",
            id,
            method,
            json_fmt(params)
        );
        self.raw_send(&body);
        loop {
            let raw = self.recv_body();
            let msg = parse_json(&raw).expect("响应是合法 JSON");
            if msg.get("method").is_some() {
                // 通知（如 publishDiagnostics），继续等响应
                continue;
            }
            return raw;
        }
    }

    /// 发一个请求并等对应响应；跳过服务器主动推的诊断通知。
    pub fn request(&mut self, method: &str, params: &Json) -> Json {
        let raw = self.request_raw(method, params);
        parse_json(&raw).expect("响应是合法 JSON")
    }

    /// 发 `textDocument/didChange`（通知）：changes 为 contentChanges 数组元素。
    /// 元素带 `range` 即增量编辑，不带即全量替换，由服务端按 LSP 规范解释。
    pub fn did_change(&mut self, uri: &str, changes: &[Json]) {
        let params = Json::Obj(vec![
            (
                "textDocument".into(),
                Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
            ),
            ("contentChanges".into(), Json::Arr(changes.to_vec())),
        ]);
        let body = format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didChange\",\"params\":{}}}",
            json_fmt(&params)
        );
        self.raw_send(&body);
    }

    /// 发 didOpen（通知，不等响应；服务器推回的诊断通知留给下一个 request 循环跳过）。
    pub fn did_open(&mut self, uri: &str, text: &str) {
        let params = Json::Obj(vec![(
            "textDocument".into(),
            Json::Obj(vec![
                ("uri".into(), Json::Str(uri.into())),
                ("text".into(), Json::Str(text.into())),
            ]),
        )]);
        let body = format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didOpen\",\"params\":{}}}",
            json_fmt(&params)
        );
        self.raw_send(&body);
    }

    /// 原子落盘：先写 `.tmp~` 再 rename，避免并行用例读到截断的半个文件。
    pub fn write_atomic(path: &std::path::Path, content: &str) {
        let tmp = path.with_extension("tmp~");
        std::fs::write(&tmp, content).unwrap();
        std::fs::rename(&tmp, path).unwrap();
    }

    /// 每次调用都给一个**独立**的临时目录：`lumen-lsp-test-<pid>-<seq>`。
    ///
    /// 只按 pid 命名会让同一测试二进制里的所有用例共用同一个目录——并行的用例互相当成
    /// 「写夹具 → 读夹具」的对手，读到被 `fs::write` 截断的半个文件，症状是 import 来的
    /// 类型表凭空消失（hover 退回「未知类型」）。CI 上就因此红过一次，本地快盘难以复现。
    pub fn tmp_dir() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("lumen-lsp-test-{}-{}", std::process::id(), seq));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }
}

fn json_fmt(j: &Json) -> String {
    match j {
        Json::Null => "null".into(),
        Json::Bool(b) => b.to_string(),
        Json::Num(n) => format!("{}", *n as i64),
        Json::Str(s) => format!("\"{}\"", jesc(s)),
        Json::Arr(a) => {
            let parts: Vec<String> = a.iter().map(json_fmt).collect();
            format!("[{}]", parts.join(","))
        }
        Json::Obj(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, v)| format!("\"{}\":{}", jesc(k), json_fmt(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}
