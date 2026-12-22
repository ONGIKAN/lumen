//! S24 回归测试：绑定后按名调用的闭包 env 按词法块边界回收。
//!
//! 口径（见 `docs/closure-env-lifetime.md`）：
//! - 句柄未逃出当前词法块的绑定闭包，env 在块边界归还；循环体内创建的闭包每轮
//!   分配、每轮归还，存活数不随迭代次数线性增长；
//! - 逃逸形状（进容器 / 跨函数传参 / 作返回值）仍安全退回解释执行，不在此断言；
//! - 所有用例的 JIT 档 stdout 必须与解释档黄金输出逐字节一致。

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

/// 子进程跑 JIT 档；打开 env 统计。返回 (stdout, stderr)。
fn jit_run(src: &str) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lumen-jit-env-life-{}-{}", std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.lm");
    fs::write(&file, src).unwrap();
    let mut cmd = Command::new(lumen_bin());
    cmd.arg("run").arg(&file).env("LUMEN_JIT_DEBUG", "1");
    cmd.env("LUMEN_JIT_ENV_STATS", "1");
    let out = cmd.output().expect("启动 lumen 失败");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 解析 `env: alloc=N free=M live=L bytes=A`；缺项按 0 处理。
fn parse_stats(stderr: &str) -> (u64, u64, u64, u64) {
    for line in stderr.lines() {
        let Some(rest) = line.strip_prefix("env: alloc=") else {
            continue;
        };
        let mut alloc = 0u64;
        let mut free = 0u64;
        let mut live = 0u64;
        let mut bytes = 0u64;
        for (ti, tok) in rest.split_whitespace().enumerate() {
            if ti == 0 {
                alloc = tok.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("free=") {
                free = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("live=") {
                live = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("bytes=") {
                bytes = v.parse().unwrap_or(0);
            }
        }
        return (alloc, free, live, bytes);
    }
    (0, 0, 0, 0)
}

/// 循环体内绑定闭包（标量捕获）：每轮分配、块边界归还，alloc == free、live == 0。
fn loop_src(n: i64) -> String {
    format!(
        r#"
function main(): int
  local total = 0;
  for i = 1, {N} do
    local f = function(x: int): int
      return x + i;
    end;
    total = total + f(i);
  end;
  print(total);
  return 0
end
"#,
        N = n
    )
}

#[test]
fn loop_bound_closure_reclaimed_n10() {
    check_loop(10);
}

#[test]
fn loop_bound_closure_reclaimed_n100() {
    check_loop(100);
}

#[test]
fn loop_bound_closure_reclaimed_n1000() {
    check_loop(1000);
}

fn check_loop(n: i64) {
    let src = loop_src(n);
    let golden = interp_golden(&src);
    let (stdout, stderr) = jit_run(&src);
    assert_eq!(stdout, golden, "N={} JIT 档 stdout 必须与解释档逐字节一致", n);
    let (alloc, free, live, bytes) = parse_stats(&stderr);
    assert_eq!(
        alloc, free,
        "N={} 循环内绑定闭包 env 逐轮归还：alloc 应等于 free（alloc={} free={} bytes={}）",
        n, alloc, free, bytes
    );
    assert_eq!(
        live, 0,
        "N={} 退出时不应有存活 env（live={}，alloc={} free={}）",
        n, live, alloc, free
    );
    assert!(alloc >= 1, "N={} 应至少分配 1 个 env，实际 alloc={}", n, alloc);
}

/// 同函数体内多次调用的绑定闭包：env 在块边界归还，alloc == free。
const MULTI_CALL_SRC: &str = r#"
function main(): int
  local a = 3;
  local b = 4;
  local f = function(x: int): int
    return x * a + b;
  end;
  print(f(1));
  print(f(2));
  print(f(3));
  return 0
end
"#;

#[test]
fn multi_call_bound_closure_env_freed_at_block_end() {
    let golden = interp_golden(MULTI_CALL_SRC);
    let (stdout, stderr) = jit_run(MULTI_CALL_SRC);
    assert_eq!(stdout, golden, "JIT 档 stdout 必须与解释档逐字节一致");
    let (alloc, free, live, _) = parse_stats(&stderr);
    assert_eq!(alloc, free, "多次调用的绑定闭包 env 块边界归还：alloc={} free={}", alloc, free);
    assert_eq!(live, 0, "退出时 live 应为 0，实际 live={}", live);
}

/// 循环体内内层闭包捕获外层句柄（EnvPtr 路径）：外层句柄零捕获不物化 env，
/// 内层闭包 env 逐轮分配、块边界归还。
const LOOP_NESTED_SRC: &str = r#"
function main(): int
  local g = function(x: int): int
    return x + 1;
  end;
  local s = 0;
  for i = 1, 3 do
    local f = function(x: int): int
      return g(x) + i;
    end;
    s = s + f(10);
  end;
  print(s);
  return 0
end
"#;

#[test]
fn loop_nested_handle_env_reclaimed() {
    let golden = interp_golden(LOOP_NESTED_SRC);
    let (stdout, stderr) = jit_run(LOOP_NESTED_SRC);
    assert_eq!(stdout, golden, "JIT 档 stdout 必须与解释档逐字节一致");
    let (alloc, free, live, _) = parse_stats(&stderr);
    assert_eq!(alloc, free, "嵌套句柄闭包 env 块边界归还：alloc={} free={}", alloc, free);
    assert_eq!(live, 0, "退出时 live 应为 0，实际 live={}", live);
}

/// 绑定后从未调用的死闭包：env 同样在块边界归还，不滞留到进程退出。
const DEAD_CLOSURE_SRC: &str = r#"
function main(): int
  local y = 5;
  local f = function(x: int): int
    return x + y;
  end;
  print(42);
  return 0
end
"#;

#[test]
fn dead_bound_closure_env_freed_at_block_end() {
    let golden = interp_golden(DEAD_CLOSURE_SRC);
    let (stdout, stderr) = jit_run(DEAD_CLOSURE_SRC);
    assert_eq!(stdout, golden, "JIT 档 stdout 必须与解释档逐字节一致");
    let (alloc, free, live, _) = parse_stats(&stderr);
    assert_eq!(alloc, free, "死闭包 env 块边界归还：alloc={} free={}", alloc, free);
    assert_eq!(live, 0, "退出时 live 应为 0，实际 live={}", live);
}
