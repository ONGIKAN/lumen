//! 用 grammar-tests/ 的用例集验证词法与语法实现。

use std::fs;
use std::path::{Path, PathBuf};

fn suite_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("找不到工程父目录")
        .join("grammar-tests")
}

fn collect(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("读取目录 {} 失败: {}", dir.display(), e))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "lm").unwrap_or(false))
        .collect();
    v.sort();
    v
}

fn header(src: &str) -> &str {
    src.lines().next().unwrap_or("")
}

#[test]
fn valid_cases_parse() {
    let dir = suite_dir().join("valid");
    let files = collect(&dir);
    assert!(!files.is_empty(), "valid/ 为空");

    let mut fails = Vec::new();
    for f in &files {
        let src = fs::read_to_string(f).unwrap();
        assert!(
            header(&src).contains("expect: accept"),
            "{} 缺少 `-- expect: accept` 头",
            f.display()
        );
        if let Err(e) = lumen::parse_program(&src) {
            fails.push(format!("  {}: {}", f.display(), e));
        }
    }
    assert!(
        fails.is_empty(),
        "{} / {} 个合法用例解析失败:\n{}",
        fails.len(),
        files.len(),
        fails.join("\n")
    );
}

#[test]
fn invalid_cases_reject_with_expected_code() {
    let dir = suite_dir().join("invalid");
    let files = collect(&dir);
    assert!(!files.is_empty(), "invalid/ 为空");

    let mut fails = Vec::new();
    for f in &files {
        let src = fs::read_to_string(f).unwrap();
        let h = header(&src);
        let expect = h
            .split("reject(")
            .nth(1)
            .and_then(|s| s.split(')').next())
            .unwrap_or_else(|| panic!("{} 缺少 `-- expect: reject(EXXXX)` 头", f.display()))
            .to_string();

        if expect.starts_with("E3") && expect != "E3024" {
            // 检查器层错误：先必须能解析，再跑类型检查，命中对应错误码即通过
            let prog = match lumen::parse_program(&src) {
                Ok(p) => p,
                Err(e) => {
                    fails.push(format!("  {}: 期望 {}，但解析失败: {}", f.display(), expect, e));
                    continue;
                }
            };
            let errs = lumen::checker::check(&prog);
            if !errs.iter().any(|e| e.code == expect) {
                fails.push(format!(
                    "  {}: 期望 {}，实际错误: {:?}",
                    f.display(),
                    expect,
                    errs.iter().map(|e| e.code).collect::<Vec<_>>()
                ));
            }
        } else {
            match lumen::parse_program(&src) {
                Ok(_) => fails.push(format!("  {}: 期望 {}，实际解析成功", f.display(), expect)),
                Err(e) => {
                    if e.code != expect {
                        fails.push(format!(
                            "  {}: 期望 {}，实际 {} —— {}",
                            f.display(),
                            expect,
                            e.code,
                            e.msg
                        ));
                    }
                }
            }
        }
    }
    assert!(
        fails.is_empty(),
        "{} / {} 个非法用例错误码不符:\n{}",
        fails.len(),
        files.len(),
        fails.join("\n")
    );
}