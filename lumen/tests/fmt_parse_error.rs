//! `lumen fmt` 对语法 / 词法坏掉文件的回归测试（Wave-14 S36）。
//!
//! 历史缺陷：词法 / 语法失败时 `format_src` 原样返回源码，CLI 把它和"本来就是
//! 规范格式"混在一起，坏文件被 `lumen fmt` / `lumen fmt --check` 判为 exit 0。
//! 本测试用子进程直跑编译好的 `lumen` 二进制，锁住：
//!   - 坏文件：exit 1，stderr 带 `文件:行:列: error[EXXXX]: 文案`，坏文件一字节不写回；
//!   - 空文件：0 字节必须 exit 0，不许误报；
//!   - 合法文件：exit 0，内容逐字节不变。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    // cargo 跑集成测试时把 [[bin]] 路径放进 CARGO_BIN_EXE_lumen；
    // 缺省兜底 target/release/lumen（与 tests/new_project.rs 同一口径）。
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/lumen")
}

fn scratch(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-fmt-err-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t).unwrap();
    t
}

/// 在临时目录写一个 `case.lm`，跑 `lumen fmt [--check] <file>`，返回执行结果。
fn run_fmt(dir: &PathBuf, name: &str, src: &str, check_only: bool) -> std::process::Output {
    let path = dir.join(name);
    fs::write(&path, src).unwrap();
    let mut cmd = Command::new(lumen_bin());
    cmd.arg("fmt");
    if check_only {
        cmd.arg("--check");
    }
    cmd.arg(&path);
    cmd.output().expect("拉起 lumen 二进制失败")
}

/// 断言 stderr 里有一行形如 `<file>:<line>:<col>: error[<code>]: <msg>`。
fn assert_error_loc(stderr: &str, file: &str) {
    let mut hit = false;
    for line in stderr.lines() {
        let rest = match line.strip_prefix(file) {
            Some(r) => r,
            None => continue,
        };
        // rest 形如 `:2:9: error[E1001]: ...`
        let rest = rest.trim_start_matches(':');
        let (line_part, col_rest) = rest.split_once(':').unwrap_or(("", ""));
        let (col_part, _msg) = col_rest.split_once(':').unwrap_or(("", ""));
        if !line_part.is_empty()
            && line_part.chars().all(|c| c.is_ascii_digit())
            && !col_part.is_empty()
            && col_part.chars().all(|c| c.is_ascii_digit())
        {
            hit = true;
            break;
        }
    }
    assert!(
        hit,
        "stderr 缺少 `<file>:<行>:<列>` 报错定位，实际 stderr：\n{stderr}"
    );
}

/// 坏文件用例公共断言：exit 1、stderr 带文件行号定位；写回模式下坏文件一字节不变。
fn check_bad_case(src: &str, tag: &str) {
    let dir = scratch(tag);
    let name = "case.lm";
    let path = dir.join(name);

    // ① `--check` 路径：exit 1 + 报错定位
    let out = run_fmt(&dir, name, src, true);
    assert!(
        !out.status.success(),
        "坏文件 `{tag}` 在 --check 下必须非零退出，实际 {:?}\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "坏文件 `{tag}` 退出码必须是 1（不许退成 2 的 IO 错误口径）"
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert_error_loc(&stderr, &path.to_string_lossy());

    // ② 写回路径：坏文件保持原样，不许写回
    let before = fs::read(&path).unwrap();
    let out = run_fmt(&dir, name, src, false);
    assert!(!out.status.success(), "坏文件 `{tag}` 写回模式下必须非零退出");
    assert_eq!(out.status.code(), Some(1));
    let after = fs::read(&path).unwrap();
    assert_eq!(
        before, after,
        "坏文件 `{tag}` 被 fmt 改写了，原样必须一字节不动"
    );
}

// ① 未闭合字符串（词法 E1001）
#[test]
fn unclosed_string_rejected() {
    check_bad_case(
        "function main(): int\n  print(\"abc);\n  return 0\nend\n",
        "unclosed-string",
    );
}

// ② 非法字符 `&`（词法 E1005）
#[test]
fn illegal_char_rejected() {
    check_bad_case(
        "function main(): int\n  local x = 1 & 2;\n  return 0\nend\n",
        "illegal-char",
    );
}

// ③ 块未闭合：`else if` 连写（Lumen 只有 `elseif`）
#[test]
fn else_if_split_rejected() {
    check_bad_case(
        "function main(): int\n  if x > 1 then\n    return 1\n  else if x > 2 then\n    return 2\n  end\nend\n",
        "else-if-split",
    );
}

// ③ 备选：漏 `end`（函数块未闭合，E2004）
#[test]
fn unclosed_block_missing_end_rejected() {
    check_bad_case(
        "function main(): int\n  if x then\n    return 1\n",
        "missing-end",
    );
}

// ④ 缺 `then`（语法 E2001）
#[test]
fn missing_then_rejected() {
    check_bad_case(
        "function main(): int\n  if x > 1\n    return 1\n  end\nend\n",
        "missing-then",
    );
}

// ⑤ 多余 `end`（顶层 E2001）
#[test]
fn extra_end_rejected() {
    check_bad_case(
        "function main(): int\n  return 0\nend\nend\n",
        "extra-end",
    );
}

// ⑥ 空文件：0 字节必须 exit 0，不许误报
#[test]
fn empty_file_ok() {
    let dir = scratch("empty");
    let name = "empty.lm";
    let path = dir.join(name);
    fs::write(&path, "").unwrap();

    for check_only in [true, false] {
        let mut cmd = Command::new(lumen_bin());
        cmd.arg("fmt");
        if check_only {
            cmd.arg("--check");
        }
        cmd.arg(&path);
        let out = cmd.output().expect("拉起 lumen 二进制失败");
        assert!(
            out.status.success(),
            "0 字节空文件必须 exit 0（check_only={check_only}）\nstderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).is_empty(),
            "空文件不许在 stderr 报错"
        );
        // 空文件写回后仍为 0 字节
        assert_eq!(fs::read(&path).unwrap(), b"");
    }
}

// ⑦ 合法文件：exit 0，内容逐字节不变
#[test]
fn valid_file_unchanged() {
    let dir = scratch("valid");
    let name = "ok.lm";
    let src = "function main(): int\n  local a = 1 + 2;\n  print(a);\n  return 0\nend\n";

    let out = run_fmt(&dir, name, src, true);
    assert!(
        out.status.success(),
        "合法文件 --check 必须 exit 0\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let after = fs::read(dir.join(name)).unwrap();
    assert_eq!(src.as_bytes(), &after[..], "合法文件内容被改动");

    // 写回模式同样不改字节
    let out = run_fmt(&dir, name, src, false);
    assert!(out.status.success());
    let after = fs::read(dir.join(name)).unwrap();
    assert_eq!(src.as_bytes(), &after[..], "合法文件写回后被改动");
}
