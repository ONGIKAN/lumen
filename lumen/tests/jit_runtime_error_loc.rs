//! JIT 运行时错误出口带源位置：除零 / 取模零 / 行号=出错语句行 / 位置不可知降级。
//!
//! 口径与解释档（`interp.rs`）、编译档（`rt.rs`）逐字节对齐：
//! `lumen runtime error: <文案>  [<文件>:<行>]`；位置不可知时只打原文案，
//! 不许出现 `[:0]` / `[main.lm:0]` 这类垃圾后缀。
//!
//! 覆盖范围：JIT 接手的标量函数。带数组局部的函数不进 JIT（实测退回解释档），
//! 其越界出口不在本测试的可达路径上。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let root = PathBuf::from(&manifest).parent().expect("crate root").to_path_buf();
    for cand in [root.join("target/release/lumen"), root.join("target/debug/lumen")] {
        if cand.exists() {
            return cand;
        }
    }
    root.join("target/debug/lumen")
}

/// 子进程跑 `lumen run`（JIT 开启），返回 (stdout, stderr)。
/// 每个用例独立临时目录；不使用进程环境变量做跨用例共享状态。
fn jit_run(src: &str) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lumen-jit-rterr-{}-{}", std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.lm");
    fs::write(&file, src).unwrap();
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(&file)
        .env("LUMEN_JIT_DEBUG", "1")
        .output()
        .expect("启动 lumen 失败");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 从 `[jit] ok = ["a", "b"]` 行里取出集合成员。
fn jit_set(stderr: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in stderr.lines() {
        let Some(rest) = line.strip_prefix("[jit] ok = ") else {
            continue;
        };
        let body = rest.trim_matches(|c: char| c == '[' || c == ']');
        for item in body.split(',') {
            let item = item.trim().trim_matches('"');
            if !item.is_empty() {
                out.push(item.to_string());
            }
        }
    }
    out
}

/// 除零：JIT 接手的函数内 `a / b`，除数为 0。
const DIV_SRC: &str = r#"
function f(a: int, b: int): int
  local q = a / b;
  return q
end

function main(): int
  print(f(1, 0));
  return 0
end
"#;

#[test]
fn jit_div_zero_reports_location() {
    let (stdout, stderr) = jit_run(DIV_SRC);
    // 除零前应有一次正常调用输出（f(1, 0) 之前未触发故障）。
    assert!(stdout.trim().is_empty() || stdout.contains("5"), "意外 stdout: {}", stdout);
    let want = "lumen runtime error: 整数除以零  [main.lm:3]";
    assert!(
        stderr.contains(want),
        "stderr 缺除零位置后缀：\n期望: {}\n实际:\n{}",
        want,
        stderr
    );
    let set = jit_set(&stderr);
    assert!(
        set.iter().any(|n| n == "f"),
        "f 应在 JIT 集合里，实际: {:?}",
        set
    );
}

/// 取模零：JIT 接手的函数内 `a % b`，除数为 0。
const MOD_SRC: &str = r#"
function g(a: int, b: int): int
  return a % b
end

function main(): int
  print(g(10, 0));
  return 0
end
"#;

#[test]
fn jit_mod_zero_reports_location() {
    let (_stdout, stderr) = jit_run(MOD_SRC);
    let want = "lumen runtime error: 整数取模零  [main.lm:3]";
    assert!(
        stderr.contains(want),
        "stderr 缺取模零位置后缀：\n期望: {}\n实际:\n{}",
        want,
        stderr
    );
    let set = jit_set(&stderr);
    assert!(
        set.iter().any(|n| n == "g"),
        "g 应在 JIT 集合里，实际: {:?}",
        set
    );
}

/// 行号 = 出错语句所在行：除零语句前面有两条无关局部语句，
/// 位置必须落在除法语句行（第 4 行），不能是函数首行（第 2 行）或上一条（第 3 行）。
const LINE_SRC: &str = r#"
function f(a: int, b: int): int
  local x = a;
  local y = a / b;
  return y
end

function main(): int
  print(f(1, 0));
  return 0
end
"#;

#[test]
fn jit_error_line_is_failing_statement() {
    let (_stdout, stderr) = jit_run(LINE_SRC);
    let want = "lumen runtime error: 整数除以零  [main.lm:4]";
    assert!(
        stderr.contains(want),
        "stderr 行号不是出错语句行：\n期望: {}\n实际:\n{}",
        want,
        stderr
    );
    assert!(
        !stderr.contains("[main.lm:1]")
            && !stderr.contains("[main.lm:2]")
            && !stderr.contains("[main.lm:3]"),
        "出现函数首行/上一条语句的位置：\n{}",
        stderr
    );
}

/// 位置不可知降级：标量捕获闭包提升出的合成函数名不在 `prog.segments` 里，
/// 文件指针为空。致命出口只能打原文案，不得追加 `[文件:行]` 或 `:0` 后缀。
const DEGRADE_SRC: &str = r#"
function main(): int
  local y = 5;
  local ci = function (x: int): int
    return y / x
  end;
  print(ci(0));
  return 0
end
"#;

#[test]
fn jit_unknown_location_degrades_without_suffix() {
    let (_stdout, stderr) = jit_run(DEGRADE_SRC);
    let line = stderr.lines().find(|l| l.contains("runtime error")).unwrap_or("");
    assert_eq!(
        line.trim(),
        "lumen runtime error: 整数除以零",
        "位置不可知时必须优雅降级，不得带后缀：\n{}",
        stderr
    );
    assert!(!stderr.contains(":0]"), "出现行号 0 的垃圾后缀:\n{}", stderr);
    assert!(!stderr.contains("[:]"), "出现空位置后缀:\n{}", stderr);
    let set = jit_set(&stderr);
    assert!(
        set.iter().any(|n| n.starts_with("__c")),
        "提升出的带捕获闭包应在 JIT 集合里，实际: {:?}",
        set
    );
}
