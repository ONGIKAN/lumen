//! S3c2 / S24 闭包 env 生命周期统计测试。
//!
//! 口径（见 `docs/closure-env-lifetime.md`）：
//! - `LUMEN_JIT_ENV_STATS=1` 时进程退出打印 `env: alloc=N free=M live=L bytes=A`；
//! - IIFE 窄情形（闭包字面量直接作为调用被调者）调用返回后 env 立即归还：alloc == free；
//! - 绑定到局部变量后按名调用、且未逃出当前词法块的闭包，在块边界归还 env：alloc == free；
//! - 逃逸形状（进容器 / 跨函数传递 / 作返回值等）当前安全退回解释执行，JIT 不物化 env，
//!   留作后续逃逸分析落地时的回归用例。
//!
//! 本文件里的逃逸反例形状标 `#[ignore]`：它们当前安全退回解释执行，JIT 不物化 env。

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

fn interp_golden(src: &str) -> String {
    let prog = parse_check(src);
    lumen::interp::run_capture(&prog, Vec::new())
        .map(|(_, out)| out)
        .expect("解释执行失败")
}

/// 子进程跑 JIT 档；`stats` 控制是否打开 `LUMEN_JIT_ENV_STATS`。返回 (stdout, stderr)。
fn jit_run(src: &str, stats: bool) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lumen-jit-env-stats-{}-{}", std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.lm");
    fs::write(&file, src).unwrap();
    let mut cmd = Command::new(lumen_bin());
    cmd.arg("run").arg(&file).env("LUMEN_JIT_DEBUG", "1");
    if stats {
        cmd.env("LUMEN_JIT_ENV_STATS", "1");
    }
    let out = cmd.output().expect("启动 lumen 失败");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 解析 `env: alloc=N free=M bytes=A` 一行；未找到返回 `(0, 0, 0)`。
fn parse_stats(stderr: &str) -> (u64, u64, u64) {
    for line in stderr.lines() {
        let Some(rest) = line.strip_prefix("env: alloc=") else {
            continue;
        };
        let mut alloc = 0u64;
        let mut free = 0u64;
        let mut bytes = 0u64;
        for (ti, tok) in rest.split_whitespace().enumerate() {
            if ti == 0 {
                alloc = tok.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("free=") {
                free = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("bytes=") {
                bytes = v.parse().unwrap_or(0);
            }
        }
        return (alloc, free, bytes);
    }
    (0, 0, 0)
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

/// IIFE 零捕获：不物化 env，alloc == free（都为 0）。
const IIFE_ZERO_SRC: &str = r#"
function main(): int
  local r = (function(a: int): int
    return a + 1
  end)(3);
  print(r);
  return 0
end
"#;

#[test]
fn iife_zero_capture_alloc_eq_free() {
    let golden = interp_golden(IIFE_ZERO_SRC);
    let (stdout, stderr) = jit_run(IIFE_ZERO_SRC, true);
    assert_eq!(stdout, golden, "JIT 档 stdout 必须与解释档逐字节一致");
    let (alloc, free, _) = parse_stats(&stderr);
    assert_eq!(
        alloc, free,
        "IIFE 零捕获：alloc==free（alloc={} free={}）",
        alloc, free
    );
}

/// IIFE 带标量捕获：env 在 IIFE 调用返回后立即归还，alloc == free（各 1）。
const IIFE_CAPTURE_SRC: &str = r#"
function main(): int
  local y = 5;
  local r = (function(a: int): int
    return a + y
  end)(3);
  print(r);
  return 0
end
"#;

#[test]
fn iife_scalar_capture_env_freed_after_call() {
    let golden = interp_golden(IIFE_CAPTURE_SRC);
    let (stdout_on, stderr_on) = jit_run(IIFE_CAPTURE_SRC, true);
    let (stdout_off, _) = jit_run(IIFE_CAPTURE_SRC, false);

    assert_eq!(stdout_on, golden, "开统计时 stdout 必须与解释档逐字节一致");
    assert_eq!(stdout_off, golden, "关统计时 stdout 必须与解释档逐字节一致");
    assert_eq!(
        stdout_on, stdout_off,
        "统计开关不得改变程序输出（逐字节一致）"
    );

    let (alloc, free, bytes) = parse_stats(&stderr_on);
    let set = jit_set(&stderr_on);
    assert!(
        set.iter().any(|n| n == "main"),
        "本用例 main 应进 JIT 集合，实际: {:?}",
        set
    );
    assert_eq!(
        alloc, free,
        "IIFE 带捕获：调用返回后 env 立即归还，alloc==free（alloc={} free={} bytes={}）",
        alloc, free, bytes
    );
    assert!(alloc >= 1, "IIFE 带捕获应至少分配 1 个 env，实际 alloc={}", alloc);
}

/// 绑定到局部变量后按名调用：句柄未逃出当前词法块，env 在块边界归还 → alloc == free。
const BOUND_CLOSURE_SRC: &str = r#"
function main(): int
  local y = 5;
  local f = function(a: int): int
    return a + y
  end;
  print(f(3));
  return 0
end
"#;

#[test]
fn bound_closure_env_freed_at_block_end() {
    let golden = interp_golden(BOUND_CLOSURE_SRC);
    let (stdout, stderr) = jit_run(BOUND_CLOSURE_SRC, true);
    assert_eq!(stdout, golden, "JIT 档 stdout 必须与解释档逐字节一致");
    let (alloc, free, bytes) = parse_stats(&stderr);
    assert_eq!(
        alloc, free,
        "绑定闭包（未逃出词法块）env 在块边界归还：alloc 应等于 free（alloc={} free={} bytes={}）",
        alloc, free, bytes
    );
    assert!(alloc >= 1, "应至少分配 1 个 env，实际 alloc={}", alloc);
}

// ---------------------------------------------------------------------------
// 逃逸反例形状（当前安全退回解释执行，JIT 不物化 env；保留为后续逃逸分析的回归用例）。
// 每条注释给出形状与「为什么现在不释放」的依据；落地可证明释放时机前，不许释放这些 env。
// ---------------------------------------------------------------------------

/// 闭包存进数组：句柄逃出当前作用域，数组可能在别处被索引调用，无法证明释放时机。
#[ignore = "逃逸形状：当前退回解释执行；待逃逸分析落地后回归"]
#[test]
fn escape_stored_in_array() {
    let src = r#"
function main(): int
  local dbl = function (x: int): int
    return x * 2
  end;
  local fs: (fn(int) -> int)[] = [];
  push(fs, dbl);
  print(dbl(21));
  return 0
end
"#;
    let golden = interp_golden(src);
    let (stdout, _) = jit_run(src, true);
    assert_eq!(stdout, golden);
}

/// 闭包作实参跨函数传递：被调方可能把句柄存进容器 / 返回，调用点无法证明存活区间。
#[ignore = "逃逸形状：当前退回解释执行；待逃逸分析落地后回归"]
#[test]
fn escape_passed_as_arg() {
    let src = r#"
function apply(f: fn(int) -> int, v: int): int
  return f(v);
end

function main(): int
  local dbl = function (x: int): int
    return x * 2
  end;
  print(apply(dbl, 21));
  return 0
end
"#;
    let golden = interp_golden(src);
    let (stdout, _) = jit_run(src, true);
    assert_eq!(stdout, golden);
}

/// 闭包作返回值返回外层：返回后原函数栈帧已退出，句柄可能被调用方长期持有。
#[ignore = "逃逸形状：当前退回解释执行；待逃逸分析落地后回归"]
#[test]
fn escape_returned_from_fn() {
    let src = r#"
function mk(): fn(int) -> int
  return function (x: int): int
    return x * 2
  end
end

function main(): int
  local f = mk();
  print(f(21));
  return 0
end
"#;
    let golden = interp_golden(src);
    let (stdout, _) = jit_run(src, true);
    assert_eq!(stdout, golden);
}
