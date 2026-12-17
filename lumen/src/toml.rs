//! 极简 TOML 读取器 —— 只够读 `lumen.toml` 用。
//!
//! 支持的语法（其余一律忽略，遇到不认识的键也不报错，保持向前兼容）：
//!   [section]
//!   key = "字符串"
//!   key = ["a", "b"]
//!   key = true / false
//!   # 注释
//!
//! 之所以不引第三方 crate：这个文件只需要百来行，加一个依赖反而让
//! "离线也能编译"这件事变脆。

use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub entry: Option<String>,
    pub sources: Vec<String>,
    pub out: Option<String>,
    pub safe: bool,
    /// `[deps]` 段：依赖名 → 原始路径字符串（保留声明顺序）。
    pub deps: Vec<(String, String)>,
    /// 原始文本，`lumen fmt` 之类不关心，但诊断里用得上
    pub path: String,
}

pub fn find(cwd: &str) -> Option<String> {
    let p = std::path::Path::new(cwd).join("lumen.toml");
    if p.is_file() {
        Some(p.to_string_lossy().to_string())
    } else {
        None
    }
}

/// 读到第一个 `[package]` / `[build]` 里的键。缺省值给好，缺文件返回 None。
pub fn load(path: &str) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("读不到 {}: {}", path, e))?;
    let mut m = Manifest {
        name: "app".into(),
        version: "0.1.0".into(),
        path: path.into(),
        ..Default::default()
    };
    let mut section = String::new();
    let mut kv: HashMap<String, String> = HashMap::new();
    let mut deps: Vec<(String, String)> = Vec::new();
    for raw in text.lines() {
        let line = strip_comment(raw).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if section == "deps" {
                deps.push((k.to_string(), unquote(v.trim())));
            } else {
                kv.insert(format!("{}.{}", section, k), v.trim().to_string());
            }
        }
    }
    let get = |k: &str| kv.get(k).cloned();
    if let Some(v) = get("package.name") {
        m.name = unquote(&v);
    }
    if let Some(v) = get("package.version") {
        m.version = unquote(&v);
    }
    if let Some(v) = get("build.entry") {
        m.entry = Some(unquote(&v));
    }
    if let Some(v) = get("build.out") {
        m.out = Some(unquote(&v));
    }
    if let Some(v) = get("build.safe") {
        m.safe = v.trim() == "true";
    }
    if let Some(v) = get("build.sources") {
        m.sources = parse_array(&v);
    }
    m.deps = deps;
    Ok(m)
}

impl Manifest {
    /// 解析 `[deps]`：相对路径按 **lumen.toml 所在目录**解析（不按 cwd）。
    /// 目录不存在或不是目录 → 报错并指明是哪个 dep。
    pub fn resolved_deps(&self) -> Result<Vec<(String, std::path::PathBuf)>, String> {
        let base = std::path::Path::new(&self.path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        let mut out = Vec::new();
        for (name, raw) in &self.deps {
            let p = if std::path::Path::new(raw).is_absolute() {
                std::path::PathBuf::from(raw)
            } else {
                base.join(raw)
            };
            if !p.is_dir() {
                return Err(format!(
                    "依赖 `{}`（`{}`）不存在或不是目录：{}",
                    name,
                    raw,
                    p.display()
                ));
            }
            out.push((name.clone(), p));
        }
        Ok(out)
    }
}

fn strip_comment(s: &str) -> String {
    let mut out = String::new();
    let mut in_str = false;
    let mut prev = '\0';
    for c in s.chars() {
        if c == '"' && prev != '\\' {
            in_str = !in_str;
        }
        if c == '#' && !in_str {
            break;
        }
        out.push(c);
        prev = c;
    }
    out
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn parse_array(s: &str) -> Vec<String> {
    let t = s.trim();
    let inner = if t.starts_with('[') && t.ends_with(']') {
        &t[1..t.len() - 1]
    } else {
        t
    };
    inner
        .split(',')
        .map(|x| unquote(x.trim()))
        .filter(|x| !x.is_empty())
        .collect()
}