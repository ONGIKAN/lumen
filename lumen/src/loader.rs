//! 源文件加载：展开 `import "x.lm";`，把多个文件拼成一个编译单元。
//!
//! 规矩（P1 阶段的最小约定）：
//! - 路径相对**发起 import 的那个文件**所在目录解析，不是相对 CWD
//! - 当前文件同目录找不到时，按 `[deps]` 声明顺序在依赖根目录下查找
//! - 同一文件只展开一次（canonicalize 后去重），天然形成 include guard
//! - 环形 import 直接报 E2001 并打印完整链路，不靠递归栈溢出
//! - 现阶段没有命名空间，所以合并后函数名/类型名必须全局唯一（由 `Program::merge` 挡住）

use crate::ast::Program;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 载入入口文件列表，递归展开全部 import，返回单一编译单元。
///
/// 兼容旧调用方：不带依赖根目录。老工程行为与旧版逐字节一致。
pub fn load(files: &[String]) -> Result<Program, String> {
    load_with_deps(files, &[])
}

/// 带依赖根目录的入口：`dep_roots` 为 `lumen.toml` 的 `[deps]` 解析结果（按声明顺序）。
pub fn load_with_deps(files: &[String], dep_roots: &[PathBuf]) -> Result<Program, String> {
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let mut parts: Vec<(String, Program)> = Vec::new();
    for f in files {
        let mut stack: Vec<PathBuf> = Vec::new();
        let p = load_one(Path::new(f), f, f, dep_roots, &mut visited, &mut stack)?;
        parts.push((f.clone(), p));
    }
    let mut prog = Program::merge(parts)?;
    // 入口 = 定义了 main 的那个文件（C 的 main 只能有一处）。
    let mut marked = false;
    for seg in &mut prog.segments {
        if seg.funcs.iter().any(|f| f == "main") {
            seg.is_entry = true;
            marked = true;
            break;
        }
    }
    if !marked {
        if let Some(s) = prog.segments.first_mut() {
            s.is_entry = true;
        }
    }
    Ok(prog)
}

/// `name` 是本文件的显示名（相对路径），`at` 是"从哪儿引来的"，只用于报错。
#[allow(clippy::too_many_arguments)]
fn load_one(
    file: &Path,
    name: &str,
    at: &str,
    dep_roots: &[PathBuf],
    visited: &mut HashSet<PathBuf>,
    stack: &mut Vec<PathBuf>,
) -> Result<Program, String> {
    let abs = std::fs::canonicalize(file)
        .map_err(|e| format!("{}: 无法读取 {}（{}）", at, name, e))?;
    if let Some(idx) = stack.iter().position(|p| p == &abs) {
        let mut chain: Vec<String> = stack[idx..]
            .iter()
            .map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string())
            .collect();
        chain.push(abs.file_name().unwrap_or_default().to_string_lossy().to_string());
        return Err(format!(
            "{}: error[E2001]: 循环 import：{}",
            at,
            chain.join(" → ")
        ));
    }
    if visited.contains(&abs) {
        // 已经展开过：返回空单元，避免重复定义
        return Ok(Program {
            items: Vec::new(),
            imports: Vec::new(),
            segments: Vec::new(),
            source: String::new(),
        });
    }
    visited.insert(abs.clone());
    stack.push(abs.clone());

    let src = std::fs::read_to_string(&abs).map_err(|e| format!("{}: 无法读取 {}（{}）", at, name, e))?;
    let mut prog = crate::parser::parse_program(&src).map_err(|e| {
        format!(
            "{}:{}:{}: error[{}]: {}",
            name, e.pos.line, e.pos.col, e.code, e.msg
        )
    })?;
    // 模块私有函数在这里就改好名，后面的合并/检查/生成全都只看到最终名字
    crate::names::resolve(&mut prog);

    let dir = abs.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let mut parts: Vec<(String, Program)> = Vec::new();
    for imp in &prog.imports {
        let here = format!("{}:{}:{}", name, imp.pos.line, imp.pos.col);
        let target = resolve_import(&dir, &imp.path, dep_roots, &here)?;
        let sub = load_one(&target, &imp.path, &here, dep_roots, visited, stack)?;
        if !sub.items.is_empty() {
            parts.push((imp.path.clone(), sub));
        }
    }

    stack.pop();

    // 被 import 的内容排在前面，入口自身的定义排最后：检查器是两遍扫描，
    // 顺序不影响解析，但这样生成的 C 里依赖在前，读起来更顺。
    parts.push((
        name.to_string(),
        Program {
            items: prog.items,
            imports: Vec::new(),
            segments: Vec::new(),
            source: src.clone(),
        },
    ));
    Program::merge(parts)
}

/// 解析一条 import：先在发起文件同目录找；找不到再按 `[deps]` 顺序搜依赖根目录。
/// 全都找不到时，报错里列出实际搜索过的位置。
fn resolve_import(
    dir: &Path,
    rel: &str,
    dep_roots: &[PathBuf],
    at: &str,
) -> Result<PathBuf, String> {
    let here = dir.join(rel);
    if here.exists() {
        return Ok(here);
    }
    let mut searched: Vec<String> = vec![here.display().to_string()];
    for root in dep_roots {
        let cand = root.join(rel);
        searched.push(cand.display().to_string());
        if cand.exists() {
            return Ok(cand);
        }
    }
    Err(format!(
        "{}: 找不到 `{}`（已搜索: {}）",
        at,
        rel,
        searched.join(", ")
    ))
}
