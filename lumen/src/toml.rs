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

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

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

    /// 传递性解析 `[deps]`：本工程直接依赖按声明顺序先入列，再按层序（BFS）
    /// 展开每个依赖自己 `lumen.toml` 里声明的间接依赖。
    ///
    /// 固定规则：
    /// - **顺序**：直接依赖在前（按声明顺序），间接依赖按 BFS 层序追加；
    /// - **去重键**：规范化（canonicalize）后的绝对路径，先到先得；
    ///   依赖名可在不同工程间重名，不按名字去重；
    /// - **成环**：报错，错误信息包含完整环路径（目录 `A → B → A`），
    ///   用显式队列 + 链路上溯判断，不靠递归栈，不会栈溢出；
    /// - **叶子**：依赖目录里没有 `lumen.toml` 不算错误，直接当叶子；
    ///   `LUMEN_DEBUG=1` 时在 stderr 留一条可查的痕迹；
    /// - **缺目录**：依赖目录不存在或不是目录仍然报错，文案与 `resolved_deps` 一致。
    pub fn resolved_deps_transitive(&self) -> Result<Vec<(String, PathBuf)>, String> {
        let root = Path::new(&self.path)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();
        let root_abs = canon(&root)?;

        let mut out: Vec<(String, PathBuf)> = Vec::new();
        let mut visited: HashSet<PathBuf> = HashSet::new();

        struct Entry {
            name: String,
            dir: PathBuf,
            /// 从根工程到当前节点的链路（含根工程目录、含当前目录），用于环检测。
            chain: Vec<PathBuf>,
        }
        let mut queue: VecDeque<Entry> = VecDeque::new();

        // 第一层：本工程直接依赖（按声明顺序）。
        for (name, raw) in &self.deps {
            let p = join_dep(&root, raw);
            if !p.is_dir() {
                return Err(format!(
                    "依赖 `{}`（`{}`）不存在或不是目录：{}",
                    name,
                    raw,
                    p.display()
                ));
            }
            let abs = canon(&p)?;
            if visited.contains(&abs) {
                continue;
            }
            visited.insert(abs.clone());
            let chain = vec![root_abs.clone(), abs.clone()];
            out.push((name.clone(), abs.clone()));
            queue.push_back(Entry { name: name.clone(), dir: abs.clone(), chain });
        }

        while let Some(e) = queue.pop_front() {
            let toml = e.dir.join("lumen.toml");
            if !toml.is_file() {
                if std::env::var("LUMEN_DEBUG").is_ok() {
                    eprintln!("[deps] {} 无 lumen.toml，按叶子依赖处理", e.dir.display());
                }
                continue;
            }
            let sub = match load(toml.to_str().unwrap()) {
                Ok(m) => m,
                Err(err) => {
                    return Err(format!(
                        "依赖 `{}`（{}）的 lumen.toml 读取失败：{}",
                        e.name,
                        e.dir.display(),
                        err
                    ));
                }
            };
            for (name, raw) in &sub.deps {
                let p = join_dep(&e.dir, raw);
                if !p.is_dir() {
                    return Err(format!(
                        "依赖 `{}`（`{}`）不存在或不是目录：{}",
                        name,
                        raw,
                        p.display()
                    ));
                }
                let abs = canon(&p)?;
                // 环：候选目录就在当前从根到本节点的链路上。
                if e.chain.contains(&abs) {
                    let mut ring = e.chain.clone();
                    ring.push(abs.clone());
                    let ring_msg = ring
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(" → ");
                    return Err(format!("依赖成环：{}（依赖图不允许成环）", ring_msg));
                }
                if visited.contains(&abs) {
                    continue;
                }
                visited.insert(abs.clone());
                let mut chain = e.chain.clone();
                chain.push(abs.clone());
                out.push((name.clone(), abs.clone()));
                queue.push_back(Entry {
                    name: name.clone(),
                    dir: abs.clone(),
                    chain,
                });
            }
        }
        Ok(out)
    }
}

/// 按依赖方目录解析一条原始依赖路径（绝对路径原样保留）。
fn join_dep(base: &Path, raw: &str) -> PathBuf {
    if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        base.join(raw)
    }
}

/// 规范化为绝对路径；失败时沿用现有错误风格。
fn canon(p: &Path) -> Result<PathBuf, String> {
    std::fs::canonicalize(p).map_err(|e| format!("规范化路径 `{}` 失败: {}", p.display(), e))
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