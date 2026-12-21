//! 增量缓存 manifest（手写最小 JSON，继续零第三方依赖）。
//!
//! 落盘位置：`.lumen-build/<产物名>/manifest.json`。
//! 每个模块记录：源文件内容哈希（FNV-1a 64，稳定、不含时间戳/随机数）、
//! 目标 `.o` 路径、编译时用的 cc 参数。
//!
//! 容错约定：manifest 缺失 / 损坏 / 版本不符 → 直接当作没有缓存，全量重建，
//! 解析过程不允许 panic。

use std::path::Path;

pub const MANIFEST_VERSION: u64 = 3;

/// 单 TU 路径（`--legacy` / `--emit-c`）的 codegen 模式。
///
/// `--emit-c` 只是"把 `.c` 留在用户目录可见"，不改变产物形态；它对应的 codegen
/// 仍是 `generate_fast`。两种 codegen（legacy=`generate` / fast=`generate_fast`）
/// 产物不同却共用同一个 `.lumen-build/<stem>/` 缓存槽，因此模式必须作为缓存键的
/// 一部分，绝不能互相命中。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SingleMode {
    #[default]
    Legacy,
    Fast,
}

impl SingleMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SingleMode::Legacy => "legacy",
            SingleMode::Fast => "fast",
        }
    }
    fn from_str(s: &str) -> Option<SingleMode> {
        match s {
            "legacy" => Some(SingleMode::Legacy),
            "fast" => Some(SingleMode::Fast),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ModuleEntry {
    pub file: String,
    pub hash: String,
    pub obj: String,
    pub cargs: String,
}

/// 单 TU 路径的缓存条目：与多段路径同口径（源码哈希 + rt_hash + cc + cargs），
/// 外加 codegen 模式与目标 `.o` 名。
#[derive(Debug, Clone, Default)]
pub struct SingleEntry {
    /// codegen 模式（legacy / fast）。
    pub mode: SingleMode,
    /// 编译入口源文件（显示路径）。
    pub file: String,
    /// 入口源码内容哈希（FNV-1a 64）。
    pub hash: String,
    /// 运行时头哈希。
    pub rt_hash: String,
    /// C 编译器名。
    pub cc: String,
    /// cc 参数串。
    pub cargs: String,
    /// 目标 `.o` 名（相对构建目录）。
    pub obj: String,
}

#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub cc: String,
    /// 运行时头（lm_rt.h）的内容哈希。`gui_*` 这类 `static inline` 内建是直接编进
    /// 每个模块 .o 的，运行时一改、头一变，所有模块 .o 都必须失效——否则「改了运行时
    /// 却没生效」这种最阴的 bug 就会藏在增量缓存里（v0.11.0 真的踩到了）。
    pub rt_hash: String,
    pub modules: Vec<ModuleEntry>,
    /// 单 TU 路径缓存；多段路径不写此字段，反之为 `None`。
    pub single: Option<SingleEntry>,
}

/// FNV-1a 64 内容哈希，输出 16 位小写十六进制。
/// 只依赖源码字节，可跨机器复现，不含系统时间或随机数。
pub fn content_hash(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce4_84222325;
    for &b in text.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x10000000_1b3);
    }
    format!("{:016x}", h)
}

// ---------- 写 ----------

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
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
    out
}

pub fn save(path: &Path, m: &Manifest) -> Result<(), String> {
    let mut s = String::new();
    s.push_str(&format!(
        "{{\"version\":{},\"cc\":{},\"rt\":{},\"modules\":[",
        MANIFEST_VERSION,
        json_str(&m.cc),
        json_str(&m.rt_hash)
    ));
    for (i, e) in m.modules.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"file\":{},\"hash\":{},\"obj\":{},\"cargs\":{}}}",
            json_str(&e.file),
            json_str(&e.hash),
            json_str(&e.obj),
            json_str(&e.cargs)
        ));
    }
    s.push_str("]");
    if let Some(e) = &m.single {
        s.push_str(&format!(
            ",\"single\":{{\"mode\":{},\"file\":{},\"hash\":{},\"rt\":{},\"cc\":{},\"cargs\":{},\"obj\":{}}}",
            json_str(e.mode.as_str()),
            json_str(&e.file),
            json_str(&e.hash),
            json_str(&e.rt_hash),
            json_str(&e.cc),
            json_str(&e.cargs),
            json_str(&e.obj)
        ));
    }
    s.push_str("}\n");
    std::fs::write(path, s).map_err(|e| format!("写 {} 失败: {}", path.display(), e))
}

// ---------- 读（最小 JSON 子集，解析失败一律返回 None） ----------

#[derive(Debug, Clone)]
enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

struct Jp<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Jp<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&self) -> u8 {
        self.b.get(self.i).copied().unwrap_or(0)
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
            b'[' => self.array(),
            b'{' => self.object(),
            _ => self.number(),
        }
    }
    fn string(&mut self) -> Option<String> {
        self.i += 1; // 开引号
        let mut out = String::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return Some(out),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        _ => return None,
                    }
                }
                _ => out.push(c as char),
            }
        }
    }
    fn array(&mut self) -> Option<J> {
        self.i += 1;
        let mut arr = Vec::new();
        self.ws();
        if self.peek() == b']' {
            self.i += 1;
            return Some(J::Arr(arr));
        }
        loop {
            let v = self.value()?;
            arr.push(v);
            self.ws();
            match self.peek() {
                b',' => {
                    self.i += 1;
                }
                b']' => {
                    self.i += 1;
                    return Some(J::Arr(arr));
                }
                _ => return None,
            }
        }
    }
    fn object(&mut self) -> Option<J> {
        self.i += 1;
        let mut obj = Vec::new();
        self.ws();
        if self.peek() == b'}' {
            self.i += 1;
            return Some(J::Obj(obj));
        }
        loop {
            let k = self.string()?;
            self.ws();
            if self.peek() != b':' {
                return None;
            }
            self.i += 1;
            let v = self.value()?;
            obj.push((k, v));
            self.ws();
            match self.peek() {
                b',' => {
                    self.i += 1;
                }
                b'}' => {
                    self.i += 1;
                    return Some(J::Obj(obj));
                }
                _ => return None,
            }
        }
    }
    fn number(&mut self) -> Option<J> {
        let start = self.i;
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c.is_ascii_digit() || c == b'.' || c == b'-' || c == b'+' || c == b'e' || c == b'E' {
                self.i += 1;
            } else {
                break;
            }
        }
        let txt = std::str::from_utf8(&self.b[start..self.i]).ok()?;
        txt.parse::<f64>().ok().map(J::Num)
    }
}

fn get<'o>(o: &'o [(String, J)], k: &str) -> Option<&'o J> {
    o.iter().find(|(n, _)| n == k).map(|(_, v)| v)
}

/// 读 manifest：任何一步解析失败、版本不符或缺字段都返回 `None`（调用方全量重建）。
pub fn load(path: &Path) -> Option<Manifest> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut p = Jp { b: text.as_bytes(), i: 0 };
    let v = p.value()?;
    let J::Obj(o) = v else { return None };

    match get(&o, "version") {
        Some(J::Num(n)) if *n as u64 == MANIFEST_VERSION => {}
        _ => return None,
    }
    let cc = match get(&o, "cc") {
        Some(J::Str(s)) => s.clone(),
        _ => String::new(),
    };
    let rt_hash = match get(&o, "rt") {
        Some(J::Str(s)) => s.clone(),
        _ => String::new(),
    };

    let mut modules = Vec::new();
    if let Some(J::Arr(arr)) = get(&o, "modules") {
        for e in arr {
            let J::Obj(oo) = e else { return None };
            let file = match get(&oo, "file") {
                Some(J::Str(s)) => s.clone(),
                _ => return None,
            };
            let hash = match get(&oo, "hash") {
                Some(J::Str(s)) => s.clone(),
                _ => return None,
            };
            let obj = match get(&oo, "obj") {
                Some(J::Str(s)) => s.clone(),
                _ => return None,
            };
            let cargs = match get(&oo, "cargs") {
                Some(J::Str(s)) => s.clone(),
                _ => return None,
            };
            modules.push(ModuleEntry { file, hash, obj, cargs });
        }
    }

    // 单 TU 条目：字段缺失或模式非法时按 manifest 解析失败处理（返回 None，全量重建），
    // 与模块条目同口径；缺省（无 single 键）则 single = None。
    let mut single: Option<SingleEntry> = None;
    if let Some(J::Obj(so)) = get(&o, "single") {
        let mode = match get(so, "mode").and_then(|v| match v {
            J::Str(s) => SingleMode::from_str(s),
            _ => None,
        }) {
            Some(m) => m,
            None => return None,
        };
        let file = match get(so, "file") {
            Some(J::Str(s)) => s.clone(),
            _ => return None,
        };
        let hash = match get(so, "hash") {
            Some(J::Str(s)) => s.clone(),
            _ => return None,
        };
        let rt_hash_s = match get(so, "rt") {
            Some(J::Str(s)) => s.clone(),
            _ => return None,
        };
        let cc_s = match get(so, "cc") {
            Some(J::Str(s)) => s.clone(),
            _ => return None,
        };
        let cargs = match get(so, "cargs") {
            Some(J::Str(s)) => s.clone(),
            _ => return None,
        };
        let obj = match get(so, "obj") {
            Some(J::Str(s)) => s.clone(),
            _ => return None,
        };
        single = Some(SingleEntry {
            mode,
            file,
            hash,
            rt_hash: rt_hash_s,
            cc: cc_s,
            cargs,
            obj,
        });
    }

    Some(Manifest { cc, rt_hash, modules, single })
}
