//! `lumen fmt` 行内空格规范化测试：幂等、规则集合、字符串保护、无效文件原样返回、check 语义。

use std::fs;
use std::path::{Path, PathBuf};

fn suite_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("grammar-tests")
}

/// 包一层可解析的 main 函数，便于把语句片段喂给 formatter
fn wrap(body: &str) -> String {
    format!("function main(): int\n{}\nend\n", body)
}

#[test]
fn idempotent_two_passes() {
    let corpus = [
        wrap("  local a=1+2;"),
        wrap("  print(f(1,2), arr[0]);"),
        wrap("  local s = \"a,b+c -- d\";"),
        wrap("  local a = 1; local b = 2;"),
        wrap("  local c = -7 + x;"),
        wrap("  if x < y and z >= w then return 1 end;"),
    ];
    for src in &corpus {
        let once = lumen::fmt::format_src(src);
        let twice = lumen::fmt::format_src(&once);
        assert_eq!(once, twice, "二次格式化后字节不一致：\n{}", once);
        assert_eq!(lumen::fmt::diff_lines(&once), 0, "已格式化仍被判定为需要改动");
    }
}

#[test]
fn operator_spaces_normalized() {
    let src = wrap(
        "  local a=1+2;\n  local b = 3-4*5;\n  local c = a==b and c>=d;\n  local d = x..y;\n  local e = -7;",
    );
    let out = lumen::fmt::format_src(&src);
    assert!(out.contains("local a = 1 + 2;"), "缺赋值/加法空格：\n{out}");
    assert!(out.contains("3 - 4 * 5;"), "减法/乘法空格：\n{out}");
    assert!(out.contains("a == b"), "等于比较空格：\n{out}");
    assert!(out.contains("c >= d"), "比较空格：\n{out}");
    assert!(out.contains("x .. y"), "拼接运算符空格：\n{out}");
    assert!(out.contains("= -7;"), "一元负号：\n{out}");
}

#[test]
fn string_literal_contents_untouched() {
    let src = wrap("  local s = \"a,b+c -- d\";");
    let out = lumen::fmt::format_src(&src);
    assert!(out.contains("\"a,b+c -- d\""), "字符串内容被改写：\n{out}");
    // 字符串里的逗号/加号两侧不得插入空格
    assert!(!out.contains("a , b"), "字符串内逗号被加空格：\n{out}");
}

#[test]
fn comma_call_and_bracket_rules() {
    let src = wrap("  print( f(1,2) , arr[ 0 ] );");
    let out = lumen::fmt::format_src(&src);
    assert!(out.contains("f(1, 2)"), "调用逗号：\n{out}");
    assert!(out.contains("arr[0]"), "下标内侧空格：\n{out}");
    assert!(out.contains("print(f(1, 2), arr[0])"), "调用名与 ( 之间：\n{out}");
}

#[test]
fn hash_prefix_not_separated_from_paren() {
    // Wave-1 审查发现：`#(` 曾被 LParen 分支抢占，插成 `# (`。前缀 `#` 后必须不留空格。
    let src = wrap("  local i = #( [1,2] );");
    let out = lumen::fmt::format_src(&src);
    assert!(!out.contains("# ("), "`#(` 被插空格：\n{out}");
    assert!(out.contains("[1, 2]"), "数组字面量逗号未规范化：\n{out}");
    assert_eq!(
        lumen::fmt::format_src(&out),
        out,
        "`#(` 一行不幂等：\n{out}"
    );
}

#[test]
fn semicolon_separated_same_line() {
    let src = wrap("  local a = 1;local b = 2;");
    let out = lumen::fmt::format_src(&src);
    assert!(out.contains("local a = 1; local b = 2;"), "分号后空格：\n{out}");
}

#[test]
fn comment_kept_with_two_spaces() {
    let src = wrap("  local a=1;-- comment");
    let out = lumen::fmt::format_src(&src);
    assert!(out.contains(";  -- comment"), "注释前至少两个空格：\n{out}");
    assert!(out.contains("-- comment"), "注释内容丢失：\n{out}");
}

#[test]
fn block_comment_line_skipped_verbatim() {
    let src = "function main(): int\n  --[[ never closed\n  return 0\nend\n";
    let out = lumen::fmt::format_src(src);
    assert_eq!(out, src, "块注释内部行被改写：\n{out}");
}

// grammar-tests/invalid 下有两类文件，处理方式不同（v0.4.0 起）：
//   1. 词法/语法阶段就失败（E1xxx / E2xxx）——formatter 必须逐字节原样返回，绝不改半句；
//   2. 语法合法、仅检查期报错（如 E3020「返回类型无自然零值」）——这类文件格式是合法的，
//      允许规范化，但必须幂等。
// 早期版本一律要求"原样返回"，W1 引入 e3020 用例后该断言失真，这里按阶段区分。
#[test]
fn invalid_files_no_panic_and_parse_failures_verbatim() {
    let dir = suite_dir().join("invalid");
    let mut n = 0usize;
    let mut parsed_ok = 0usize;
    for e in fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().map(|x| x != "lm").unwrap_or(true) {
            continue;
        }
        let src = fs::read_to_string(&p).unwrap();
        let r = std::panic::catch_unwind(|| lumen::fmt::format_src(&src));
        let out = r.unwrap_or_else(|_| panic!("格式化 panic：{}", p.display()));
        if lumen::parse_program(&src).is_err() {
            assert_eq!(out, src, "词法/语法失败的文件被改写：{}", p.display());
            assert_eq!(
                lumen::fmt::diff_lines(&src),
                0,
                "词法/语法失败的文件被判为需要改动：{}",
                p.display()
            );
        } else {
            let again = lumen::fmt::format_src(&out);
            assert_eq!(again, out, "语法合法文件的格式化不幂等：{}", p.display());
            parsed_ok += 1;
        }
        n += 1;
    }
    assert!(n > 0, "未收集到 invalid 用例");
    assert!(parsed_ok >= 1, "未收集到「语法合法、检查期非法」的用例");
}

#[test]
fn check_semantics() {
    let dirty = wrap("  local a=1+2;");
    assert!(lumen::fmt::diff_lines(&dirty) > 0, "未格式化的源应判定为需要改动");
    let clean = lumen::fmt::format_src(&dirty);
    assert_eq!(lumen::fmt::diff_lines(&clean), 0, "格式化后应判定为干净");
}
