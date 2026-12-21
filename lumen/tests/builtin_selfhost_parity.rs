//! 自举编译器内建映射与 `lumen/src/builtins.rs` 的一致性闸门（parity）。
//!
//! 背景：v0.11.0 往 `builtins.rs` 加了 GUI / 网络 / 系统共 36 条内建，但
//! `selfhost/codegen_part.lm` 的 `builtin_c()` 没同步，自举出来的编译器把这些
//! 调用静默填成 `Vvoid()`：退出码 0、无报错、程序跑起来什么都不做。
//!
//! 本测试把 `builtins.rs` 登记的每一条内建（名字 + C 符号名 `c_name`）与
//! `selfhost/codegen_part.lm` 内建表里的逐行比对：
//! - 名字与 C 符号名一一对应，缺一条 / 错一个符号都判红，并打印缺哪个；
//! - selfhost 侧不允许出现 `builtins.rs` 里没有的陈旧条目；
//! - 顺带核对生成产物 `selfhost/compiler.lm` 与真源 `codegen_part.lm` 一致，
//!   防止改了分片忘了按 `mk.py` 重新拼装。
//!
//! 运行：`cargo test --offline builtin_selfhost_parity`。

use lumen::builtins::BUILTINS;
use std::collections::{HashMap, HashSet};

fn read_selfhost(rel: &str) -> String {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let path = std::path::Path::new(manifest).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("读取 {} 失败：{}", path.display(), e);
    })
}

/// 从一份 selfhost 源码文本里解析内建表行，返回 (name, c_name) 列表。
/// 表行格式：`"name=lm_c_name",`；只认小写下划线标识符与 `lm_` 前缀符号，
/// 其余字符串字面量（如方法映射、错误文案）不会被误收。
fn parse_rows(src: &str) -> Vec<(&str, &str)> {
    let mut rows = Vec::new();
    for line in src.lines() {
        let t = line.trim();
        let Some(t) = t.strip_prefix('"') else {
            continue;
        };
        let t = t.strip_suffix(',').unwrap_or(t);
        let Some(inner) = t.strip_suffix('"') else {
            continue;
        };
        let Some(eq) = inner.find('=') else {
            continue;
        };
        let name = &inner[..eq];
        let cname = &inner[eq + 1..];
        let name_ok = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
            && name
                .chars()
                .next()
                .map(|c| c.is_ascii_lowercase() || c == '_')
                == Some(true);
        let cname_ok = cname.starts_with("lm_")
            && cname[3..]
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit());
        if name_ok && cname_ok {
            rows.push((name, cname));
        }
    }
    rows
}

/// 正向 + 反向：selfhost 内建表必须与 `builtins.rs` 逐条对齐。
#[test]
fn selfhost_table_matches_builtins_rs() {
    let codegen = read_selfhost("../selfhost/codegen_part.lm");
    let rows = parse_rows(&codegen);

    let table: HashMap<&str, &str> = rows.iter().copied().collect();
    let rs_names: HashSet<&str> = BUILTINS.iter().map(|s| s.name).collect();

    // 反向：selfhost 表里不允许出现 builtins.rs 没有的陈旧条目
    for name in table.keys() {
        assert!(
            rs_names.contains(*name),
            "selfhost 内建表里有 `{name}`，但 builtins.rs 没有这条（陈旧条目）"
        );
    }

    // 正向逐条核对：builtins.rs 每条都必须在 selfhost 表里，且 C 符号名逐字一致
    let mut missing: Vec<String> = Vec::new();
    let mut symbol_mismatch: Vec<String> = Vec::new();
    for sig in BUILTINS {
        match table.get(sig.name) {
            Some(&cn) if cn == sig.c_name => {}
            Some(&cn) => symbol_mismatch.push(format!(
                "`{}`：builtins.rs={}，selfhost={cn}",
                sig.name, sig.c_name
            )),
            None => missing.push(sig.name.to_string()),
        }
    }

    assert!(
        missing.is_empty(),
        "selfhost 内建表缺少 builtins.rs 登记的内建：{}",
        missing.join(", ")
    );
    assert!(
        symbol_mismatch.is_empty(),
        "selfhost 内建表 C 符号名与 builtins.rs 不一致：{}",
        symbol_mismatch.join("; ")
    );

    // 数量相等，且 C 符号名在 selfhost 表内唯一
    assert_eq!(
        rows.len(),
        BUILTINS.len(),
        "selfhost 表行数 {} 与 builtins.rs 条数 {} 不等",
        rows.len(),
        BUILTINS.len()
    );
    let mut seen: HashSet<&str> = HashSet::new();
    for (_, cn) in &rows {
        assert!(seen.insert(cn), "selfhost 表 C 符号名 {cn} 重复登记");
    }
}

/// `compiler.lm` 是 `mk.py` 从 `codegen_part.lm` 等分片拼出来的产物：
/// 两者的内建表必须一致，防止改了分片忘了重新生成。
#[test]
fn compiler_lm_in_sync_with_codegen_part() {
    let codegen = read_selfhost("../selfhost/codegen_part.lm");
    let compiler = read_selfhost("../selfhost/compiler.lm");
    let a: HashSet<(&str, &str)> = parse_rows(&codegen).into_iter().collect();
    let b: HashSet<(&str, &str)> = parse_rows(&compiler).into_iter().collect();
    assert_eq!(
        a, b,
        "compiler.lm 与真源 codegen_part.lm 的内建表不一致（忘了按 mk.py 重新生成？）"
    );
}
