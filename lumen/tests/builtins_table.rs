//! 内建名单单一来源表（`lumen::builtins`）的一致性测试。
//!
//! 结构是「表驱动 + 反向检查」：
//! - 正向：表里登记的每个内建，checker 必须认得出（不报 E3002），解释器必须
//!   认得出（不报「未定义的名字 / 未知内建函数」）；
//! - 反向：从 checker.rs / interp.rs 源码里枚举被引用过的候选标识符，凡是
//!   checker 或解释器认得出、却没进表的，测试失败（不手抄第二份名单）；
//! - 表内完整性：名字非空、唯一、字典序稳定，元数与参数个数自洽；
//! - C 符号一致性：每条登记的 `c_name` 非空、唯一、`lm_` 前缀，且能在
//!   `src/rt.rs` 里找到同名 C 函数定义（允许 `static` / `static inline` 前缀）。
//!
//! 判红场景：有人往 `builtins::BUILTINS` 加了一个名字却没在 `call_builtin` /
//! `check_builtin` 补实现 → 正向用例在解释器侧报「未知内建函数」而失败；
//! 反过来，实现了却没进表 → 反向枚举命中而失败；只在表里登记 `c_name` 却
//! 没在 `rt.rs` 落地对应 C 函数 → 一致性测试判红。

use lumen::builtins::{BuiltinSig, BuiltinTy, BUILTINS};

fn table_names() -> Vec<&'static str> {
    BUILTINS.iter().map(|s| s.name).collect()
}

/// 按参数类型给一个类型检查能通过的实参 fixture；个别接收者特判的内建按名字补。
fn arg_fixture(name: &str, ty: BuiltinTy, idx: usize) -> String {
    match name {
        "push" => return (if idx == 0 { "[1]" } else { "1" }).to_string(),
        "len" => return "\"abc\"".to_string(),
        // 写文件探针落到 /dev/null，避免在测试 cwd 留下临时文件
        "write_file" => return (if idx == 0 { "\"/dev/null\"" } else { "\"x\"" }).to_string(),
        "write_file_ok" => return (if idx == 0 { "\"/dev/null\"" } else { "\"x\"" }).to_string(),
        "read_file" => return "\"/dev/null\"".to_string(),
        "read_file_ok" => return "\"/dev/null\"".to_string(),
        "file_exists" => return "\"/dev/null\"".to_string(),
        "run" | "exec" => return "\"true\"".to_string(),
        _ => {}
    }
    match ty {
        BuiltinTy::Str => "\"x\"".to_string(),
        BuiltinTy::Int => "0".to_string(),
        BuiltinTy::Float => "1.5".to_string(),
        BuiltinTy::Bool => "true".to_string(),
        BuiltinTy::Any => "0".to_string(),
        BuiltinTy::ArrayStr => "[]".to_string(),
        BuiltinTy::Void => "0".to_string(),
    }
}

fn call_source(sig: &BuiltinSig) -> String {
    let args: Vec<String> = sig
        .params
        .iter()
        .enumerate()
        .map(|(i, ty)| arg_fixture(sig.name, *ty, i))
        .collect();
    format!("{}({})", sig.name, args.join(", "))
}

fn probe_source(call: &str) -> String {
    // 入口必须叫 `main`：解释器找不到 main 会先报「找不到入口函数 main」，
    // 那样会绕过内建解析，正向/反向判定都失真。
    format!("function main(): int\n  {call};\n  return 0\nend")
}

/// 表内条目：非空、唯一、字典序；元数与参数个数自洽；说明非空。
#[test]
fn table_entries_well_formed() {
    let mut names: Vec<&str> = Vec::new();
    for s in BUILTINS {
        assert!(!s.name.is_empty(), "内建名字不能为空");
        assert!(
            s.name.chars().all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()),
            "内建名字 {} 不是合法标识符",
            s.name
        );
        assert!(!s.doc.is_empty(), "内建 {} 缺说明", s.name);
        assert!(s.min_args <= s.max_args, "{} 元数区间非法", s.name);
        if s.max_args != usize::MAX {
            assert_eq!(
                s.params.len(),
                s.min_args,
                "{} 参数类型个数与元数不一致",
                s.name
            );
        }
        names.push(s.name);
    }
    // 唯一性
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "表内有重复内建名字");
    // 字典序稳定（表内顺序即字典序）
    let mut by_name: Vec<&str> = BUILTINS.iter().map(|s| s.name).collect();
    by_name.sort();
    assert_eq!(by_name, names, "表内名字未按字典序排列");
}

/// C 符号名：非空、唯一、`lm_` 前缀，且每个 `c_name` 都能在 `src/rt.rs`
/// 源码里找到同名 C 函数定义（原型声明 `static lm_val f(v);` 不算定义；
/// `static inline` / `static` 前缀都允许）。
#[test]
fn c_names_well_formed_and_implemented_in_rt() {
    let rt = include_str!("../src/rt.rs");
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for sig in BUILTINS {
        let cn = sig.c_name;
        assert!(!cn.is_empty(), "内建 {} 缺 C 符号名", sig.name);
        assert!(
            cn.starts_with("lm_"),
            "内建 {} 的 C 符号名 {} 不以 lm_ 开头",
            sig.name,
            cn
        );
        assert!(seen.insert(cn), "C 符号名 {} 重复登记", cn);
        assert!(
            has_c_function_definition(rt, cn),
            "内建 {} 的 C 符号名 {} 在 rt.rs 里找不到函数定义",
            sig.name,
            cn
        );
    }
}

/// 在 `rt.rs` 源码文本里判断是否存在 `name(...) { ... }` 形态的 C 函数定义。
///
/// 判定口径：名字后参数表闭合的 `)` 之后，先出现 `{`（函数体）而不是 `;`
///（原型声明 / 调用语句）。一行内联定义 `{ ... }` 同样算定义；跨多行的函数
/// 体其左花括号与签名同行。
fn has_c_function_definition(rt: &str, name: &str) -> bool {
    let needle = format!("{name}(");
    for line in rt.lines() {
        let Some(pos) = line.find(&needle) else {
            continue;
        };
        let after_open = &line[pos + needle.len()..];
        let Some(close) = after_open.find(')') else {
            continue;
        };
        let after = &after_open[close + 1..];
        let semi = after.find(';');
        let brace = after.find('{');
        let is_def = match (semi, brace) {
            (Some(s), Some(b)) => b < s,
            (Some(_), None) => false,
            (None, Some(_)) => true,
            (None, None) => false,
        };
        if is_def {
            return true;
        }
    }
    false
}

/// 正向：表里每个内建，checker 都必须认得出（不出现 E3002 未定义函数）。
#[test]
fn every_table_builtin_checker_accepts() {
    for sig in BUILTINS {
        let src = probe_source(&call_source(sig));
        let prog = lumen::parse_program(&src)
            .unwrap_or_else(|e| panic!("语法本应通过：{}（{}\n{}）", e.msg, sig.name, src));
        let errs = lumen::checker::check(&prog);
        let undefined: Vec<String> = errs
            .iter()
            .filter(|e| e.code == "E3002")
            .map(|e| e.to_string())
            .collect();
        assert!(
            undefined.is_empty(),
            "checker 不认内建 {}：{}\n程序：\n{}",
            sig.name,
            undefined.join("; "),
            src
        );
    }
}

/// 正向：表里每个内建，解释器都必须认得出。
///
/// `exit` 会终止进程，不能真跑；只用 `interp::is_builtin` 验证其登记身份。
/// 其余内建即使用合法参数触发领域内报错（如 `error` 主动抛错），只要不是
/// 「未定义的名字 / 未知内建函数」就算认得。
#[test]
fn every_table_builtin_interp_recognizes() {
    for sig in BUILTINS {
        if sig.name == "exit" {
            assert!(
                lumen::interp::is_builtin("exit"),
                "exit 未被解释器登记为内建"
            );
            continue;
        }
        let src = probe_source(&call_source(sig));
        let prog = lumen::parse_program(&src)
            .unwrap_or_else(|e| panic!("语法本应通过：{}（{}\n{}）", e.msg, sig.name, src));
        match lumen::interp::run_capture(&prog, Vec::new()) {
            Ok(_) => {}
            Err(e) => {
                let unknown = e.msg.contains("未知内建") || e.msg.contains("未定义");
                assert!(
                    !unknown,
                    "解释器不认内建 {}：{}\n程序：\n{}",
                    sig.name,
                    e.msg,
                    src
                );
            }
        }
    }
}

/// 从源码里枚举候选标识符（不手抄名单），反向检查：被 checker / 解释器认出、
/// 却没进表的名字必须为零。
#[test]
fn reverse_no_orphan_recognition() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let mut candidates: Vec<String> = Vec::new();
    for rel in ["src/checker.rs", "src/interp.rs"] {
        let path = std::path::Path::new(manifest).join(rel);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读 {} 失败：{}", path.display(), e));
        collect_quoted_idents(&text, &mut candidates);
    }
    candidates.sort();
    candidates.dedup();

    let table: std::collections::HashSet<&str> = table_names().into_iter().collect();

    for c in candidates {
        // `main` 是探针程序自身的入口函数，属于用户定义，不是内建，跳过。
        if c == "main" {
            continue;
        }
        let src = probe_source(&format!("{c}()"));
        let prog = match lumen::parse_program(&src) {
            Ok(p) => p,
            // 关键字 / 类型名等解析不过的候选，不可能是可调用内建，跳过
            Err(_) => continue,
        };

        // checker 侧：没有 E3002 即被认作内建（或用户定义），必须在表内
        let errs = lumen::checker::check(&prog);
        let checker_knows = !errs.iter().any(|e| e.code == "E3002");
        if checker_knows && !table.contains(c.as_str()) {
            panic!(
                "checker 认出 `{c}` 但内建表里没有它（反向检查）\n程序：\n{src}"
            );
        }

        // 解释器侧：不是「未定义 / 未知内建」报错即认得，必须在表内
        let interp_knows = match lumen::interp::run_capture(&prog, Vec::new()) {
            Ok(_) => true,
            Err(e) => !e.msg.contains("未知内建") && !e.msg.contains("未定义"),
        };
        if interp_knows && !table.contains(c.as_str()) {
            panic!(
                "解释器认出 `{c}` 但内建表里没有它（反向检查）\n程序：\n{src}"
            );
        }
    }
}

/// 提取源码里双引号括起来的、小写标识符形态的字符串字面量。
fn collect_quoted_idents(text: &str, out: &mut Vec<String>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let mut j = i + 1;
            let mut end = j;
            while j < bytes.len() && bytes[j] != b'"' {
                if bytes[j] == b'\\' {
                    j += 1;
                }
                end = j + 1;
                j += 1;
            }
            let lit = &text[i + 1..end.min(j)];
            let looks_ident = !lit.is_empty()
                && lit
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch == '_' || ch.is_ascii_digit())
                && lit.chars().next().map(|ch| ch.is_ascii_lowercase() || ch == '_') == Some(true);
            if looks_ident {
                out.push(lit.to_string());
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
}
