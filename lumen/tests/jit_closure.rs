//! P5 第一阶段：零捕获闭包 + 直接调用进 JIT 的端到端测试。
//!
//! 支持形状：`local f = function (x: T): U ... end; f(args)`，闭包体不引用任何外层
//! 变量。带标量捕获的闭包见 `jit_closure2.rs`；捕获容器、闭包进数组/结构体/map、
//! 闭包跨函数传递的程序一律安全退回解释执行。
//!
//! 校验口径：
//! - 解释档（`run_capture`，JIT 关闭）作为黄金输出；
//! - 子进程 `lumen run`（JIT 开启）stdout 必须与黄金逐字节一致；
//! - `LUMEN_JIT_DEBUG=1` 的 `[jit] ok` 集合里，应进 JIT 的函数必须在列。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let root = PathBuf::from(&manifest).parent().expect("crate root").to_path_buf();
    for cand in [root.join("target/debug/lumen"), root.join("target/release/lumen")] {
        if cand.exists() {
            return cand;
        }
    }
    root.join("target/debug/lumen")
}

fn parse_check(src: &str) -> lumen::ast::Program {
    let prog = lumen::parse_program(src).expect("解析失败");
    let errs = lumen::checker::check(&prog);
    assert!(errs.is_empty(), "类型检查失败: {:?}", errs);
    prog
}

/// 解释档黄金输出（JIT 关闭，与 `run_capture` 语义一致）。
fn interp_golden(src: &str) -> String {
    let prog = parse_check(src);
    lumen::interp::run_capture(&prog, Vec::new())
        .map(|(_, out)| out)
        .expect("解释执行失败")
}

/// 子进程跑 JIT 档，返回 (stdout, stderr)。
fn jit_run(src: &str) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lumen-jit-closure-{}-{}", std::process::id(), n));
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

const ZERO_CAPTURE_SRC: &str = r#"
function add(a: int, b: int): int
  return a + b
end

function main(): int
  local f = function (x: int): int
    return x * 2;
  end;
  print(f(3));
  local g = function (x: int): int
    return add(x, 1);
  end;
  print(g(f(21)));
  local h = function (x: float): float
    return x * 1.5 + 0.25;
  end;
  print(h(4.0));
  return 0
end
"#;

#[test]
fn zero_capture_direct_call_jits_and_matches_interp() {
    let golden = interp_golden(ZERO_CAPTURE_SRC);
    let (stdout, stderr) = jit_run(ZERO_CAPTURE_SRC);

    assert_eq!(
        stdout, golden,
        "JIT 档 stdout 必须与解释档逐字节一致"
    );

    let set = jit_set(&stderr);
    assert!(
        set.iter().any(|n| n == "main"),
        "main 应进入 JIT 集合，实际: {:?}",
        set
    );
    assert!(
        set.iter().any(|n| n.starts_with("__c")),
        "提升出的零捕获闭包应在 JIT 集合里，实际: {:?}",
        set
    );
    // 顶层被闭包调用的函数也要在集合里
    assert!(set.iter().any(|n| n == "add"), "add 应在 JIT 集合，实际: {:?}", set);
}

const CAPTURE_SRC: &str = r#"
function main(): int
  local a: int[] = [1, 2, 3];
  local f = function (x: int): int
    return x + len(a);
  end;
  print(f(3));
  return 0
end
"#;

#[test]
fn captured_closure_falls_back_to_interp() {
    let golden = interp_golden(CAPTURE_SRC);
    let (stdout, stderr) = jit_run(CAPTURE_SRC);

    assert_eq!(stdout, golden, "带捕获闭包退回解释执行，输出仍须一致");

    let set = jit_set(&stderr);
    assert!(
        !set.iter().any(|n| n == "main"),
        "带捕获闭包所在函数不得进 JIT，实际: {:?}",
        set
    );
}

const PASSED_AS_ARG_SRC: &str = r#"
function apply(f: fn(int) -> int, v: int): int
  return f(v);
end

function main(): int
  local dbl = function (x: int): int
    return x * 2;
  end;
  print(apply(dbl, 21));
  return 0
end
"#;

#[test]
fn closure_passed_as_arg_falls_back_to_interp() {
    let golden = interp_golden(PASSED_AS_ARG_SRC);
    let (stdout, _) = jit_run(PASSED_AS_ARG_SRC);

    assert_eq!(
        stdout, golden,
        "闭包跨函数传递（作实参）退回解释执行，输出仍须一致"
    );
}
