//! P6 第三阶段：嵌套句柄调用 + 死入口剔除。
//!
//! 覆盖形状：
//! 1. 单层嵌套调用：外层闭包调用同一作用域提升出的另一个闭包；
//! 2. A→B→C 链式调用：三层已提升闭包互相直接调用；
//! 3. 循环体内创建闭包后嵌套调用；
//! 4. 创建后重赋值被捕获闭包名（按值快照语义，保守退回解释，三档一致）；
//! 5. int / bool / float 混合标量捕获，嵌套调用返回 float；
//! 6. 嵌套闭包返回 float / bool；
//! 7. 容器捕获安全退回解释执行，输出与解释档逐字节一致；
//! 8. 只声明、从未调用的死闭包不进 JIT 集合；
//! 9. 内层闭包带非空标量捕获、外层以句柄方式捕获内层（EnVPtr 非空内层路径）。
//!
//! 三档对拍口径：
//! - 解释档（`run_capture`，JIT 关闭）作为黄金输出；
//! - 默认 JIT 档（子进程 `lumen run`）stdout 必须与黄金逐字节一致；
//! - `--legacy`（C 后端 `lumen build --legacy -o` 后执行二进制）stdout 同样逐字节一致；
//! - `LUMEN_JIT_DEBUG=1` 的 `[jit] ok` 集合：应进 JIT 的函数在列，应退回的不在列。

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

/// 子进程跑默认 JIT 档，返回 (stdout, stderr)。
fn jit_run(src: &str) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lumen-jit-closure3-{}-{}", std::process::id(), n));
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

/// 子进程走 `--legacy` C 后端：先 `lumen build --legacy -o`，再执行二进制，返回 stdout。
fn legacy_run(src: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lumen-jit-closure3-legacy-{}-{}", std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.lm");
    let exe = dir.join("app");
    fs::write(&file, src).unwrap();
    let build = Command::new(lumen_bin())
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .arg("--legacy")
        .current_dir(&dir)
        .output()
        .expect("legacy 构建启动失败");
    assert!(
        build.status.success(),
        "legacy 构建失败: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe)
        .current_dir(&dir)
        .output()
        .expect("执行 legacy 二进制失败");
    assert!(
        run.status.success(),
        "legacy 二进制运行失败: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8_lossy(&run.stdout).into_owned()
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

/// 三档对拍：解释黄金 / 默认 JIT / legacy 必须逐字节一致。
fn three_tier_match(src: &str) -> String {
    let golden = interp_golden(src);
    let (jit_stdout, _) = jit_run(src);
    let legacy_stdout = legacy_run(src);
    assert_eq!(jit_stdout, golden, "默认 JIT 档 stdout 必须与解释档逐字节一致");
    assert_eq!(legacy_stdout, golden, "legacy 档 stdout 必须与解释档逐字节一致");
    golden
}

/// 1. 单层嵌套调用：f 调用同作用域提升出的 g，直接 FuncRef。
const SINGLE_NESTED_SRC: &str = r#"
function main(): int
  local g = function (x: int): int
    return x + 1;
  end;
  local f = function (x: int): int
    return g(x) * 2;
  end;
  print(f(10));
  return 0
end
"#;

#[test]
fn single_nested_call_jits_and_three_tier_match() {
    three_tier_match(SINGLE_NESTED_SRC);
    let (_, stderr) = jit_run(SINGLE_NESTED_SRC);
    let set = jit_set(&stderr);
    assert!(set.iter().any(|n| n == "main"), "main 应进 JIT 集合: {:?}", set);
    assert_eq!(
        set.iter().filter(|n| n.starts_with("__c")).count(),
        2,
        "g / f 两个合成闭包都应在 JIT 集合: {:?}",
        set
    );
}

/// 2. A→B→C 链式：a 调 b，b 调 c，三层全部直接 FuncRef。
const CHAIN_SRC: &str = r#"
function main(): int
  local c = function (x: int): int
    return x + 1;
  end;
  local b = function (x: int): int
    return c(x) * 2;
  end;
  local a = function (x: int): int
    return b(x) + 10;
  end;
  print(a(10));
  return 0
end
"#;

#[test]
fn three_level_chain_jits_and_three_tier_match() {
    three_tier_match(CHAIN_SRC);
    let (_, stderr) = jit_run(CHAIN_SRC);
    let set = jit_set(&stderr);
    assert!(set.iter().any(|n| n == "main"), "main 应进 JIT 集合: {:?}", set);
    assert_eq!(
        set.iter().filter(|n| n.starts_with("__c")).count(),
        3,
        "a / b / c 三个合成闭包都应在 JIT 集合: {:?}",
        set
    );
}

/// 3. 循环体内创建闭包后嵌套调用：每轮按当前值快照。
const LOOP_NESTED_SRC: &str = r#"
function main(): int
  local g = function (x: int): int
    return x + 1;
  end;
  for i = 1, 3 do
    local f = function (x: int): int
      return g(x) + i;
    end;
    print(f(10));
  end;
  return 0
end
"#;

#[test]
fn closure_in_loop_nested_call_jits_and_three_tier_match() {
    three_tier_match(LOOP_NESTED_SRC);
    let (_, stderr) = jit_run(LOOP_NESTED_SRC);
    let set = jit_set(&stderr);
    assert!(set.iter().any(|n| n == "main"), "main 应进 JIT 集合: {:?}", set);
    assert!(
        set.iter().any(|n| n.starts_with("__c")),
        "循环内闭包应进 JIT 集合: {:?}",
        set
    );
}

/// 4. 创建后重赋值被捕获闭包名：按值快照，外层重绑不影响已捕获的闭包。
///
/// JIT 无法对「可重绑的句柄变量」做直接调用解析，保守地让外层函数退回解释；
/// 三档输出仍须逐字节一致（解释器按值快照：A 创建这一刻存下旧闭包的 env 指针）。
const SNAPSHOT_SRC: &str = r#"
function main(): int
  local c = function (x: int): int
    return x + 1;
  end;
  local a = function (x: int): int
    return c(x) * 2;
  end;
  print(a(10));
  c = function (x: int): int
    return x + 100;
  end;
  print(a(10));
  return 0
end
"#;

#[test]
fn snapshot_rebind_handle_falls_back_but_three_tier_match() {
    let golden = three_tier_match(SNAPSHOT_SRC);
    // 两次调用都应沿旧闭包计算：(10+1)*2 = 22。
    assert_eq!(golden, "22\n22\n");
    let (_, stderr) = jit_run(SNAPSHOT_SRC);
    let set = jit_set(&stderr);
    assert!(
        !set.iter().any(|n| n == "main"),
        "句柄被整体重绑的 main 不得进 JIT: {:?}",
        set
    );
}

/// 5. int / bool / float 混合标量捕获，嵌套调用返回 float。
const MIXED_CAPTURE_SRC: &str = r#"
function main(): int
  local n = 5;
  local ok = true;
  local r = 1.5;
  local c = function (x: int): int
    return x + n;
  end;
  local a = function (x: int): float
    local s = c(x);
    return r * s;
  end;
  print(a(3));
  print(ok);
  return 0
end
"#;

#[test]
fn mixed_scalar_capture_jits_and_three_tier_match() {
    three_tier_match(MIXED_CAPTURE_SRC);
    let (_, stderr) = jit_run(MIXED_CAPTURE_SRC);
    let set = jit_set(&stderr);
    assert!(set.iter().any(|n| n == "main"), "main 应进 JIT 集合: {:?}", set);
    assert!(
        set.iter().any(|n| n.starts_with("__c")),
        "带混合标量捕获的闭包应进 JIT 集合: {:?}",
        set
    );
}

/// 6. 嵌套闭包返回 float / bool。
const RETURN_FLOAT_BOOL_SRC: &str = r#"
function main(): int
  local cf = function (x: int): float
    return x * 1.5;
  end;
  local cb = function (x: int): bool
    return x > 0;
  end;
  local fa = function (x: int): float
    return cf(x);
  end;
  local a = function (x: int): bool
    return cb(x);
  end;
  print(fa(4));
  print(a(10));
  print(a(-2));
  return 0
end
"#;

#[test]
fn nested_return_float_bool_jits_and_three_tier_match() {
    three_tier_match(RETURN_FLOAT_BOOL_SRC);
    let (_, stderr) = jit_run(RETURN_FLOAT_BOOL_SRC);
    let set = jit_set(&stderr);
    assert!(set.iter().any(|n| n == "main"), "main 应进 JIT 集合: {:?}", set);
    assert_eq!(
        set.iter().filter(|n| n.starts_with("__c")).count(),
        4,
        "四个合成闭包都应在 JIT 集合: {:?}",
        set
    );
}

/// 7. 容器捕获：不进机器码，外层函数安全退回解释执行，三档输出一致。
const CONTAINER_CAPTURE_SRC: &str = r#"
function main(): int
  local arr: int[] = [1, 2, 3];
  local f = function (x: int): int
    return arr[0] + x;
  end;
  print(f(10));
  return 0
end
"#;

#[test]
fn container_capture_falls_back_three_tier_match() {
    let golden = three_tier_match(CONTAINER_CAPTURE_SRC);
    assert_eq!(golden, "11\n");
    let (_, stderr) = jit_run(CONTAINER_CAPTURE_SRC);
    let set = jit_set(&stderr);
    assert!(
        !set.iter().any(|n| n == "main"),
        "捕获容器的 main 不得进 JIT: {:?}",
        set
    );
}

/// 8. 只声明、从未调用的死闭包：不进 JIT 集合，不编机器码；被调用的闭包在列。
const DEAD_CLOSURE_SRC: &str = r#"
function main(): int
  local unused = function (x: int): int
    return x + 99;
  end;
  local f = function (x: int): int
    return x * 2;
  end;
  print(f(21));
  return 0
end
"#;

#[test]
fn dead_closure_excluded_from_jit_set() {
    let golden = three_tier_match(DEAD_CLOSURE_SRC);
    assert_eq!(golden, "42\n");
    let (_, stderr) = jit_run(DEAD_CLOSURE_SRC);
    let set = jit_set(&stderr);
    assert!(set.iter().any(|n| n == "main"), "main 应进 JIT 集合: {:?}", set);
    // f 被调用，应在集合；unused 从未被调用，不应在集合。
    let synth: Vec<&String> = set.iter().filter(|n| n.starts_with("__c")).collect();
    assert_eq!(synth.len(), 1, "只应有一个被调用的合成闭包: {:?}", set);
}

/// 9. 内层闭包带非空标量捕获，外层以句柄方式捕获内层（EnvPtr 非空内层路径）。
const INNER_CAPTURE_SRC: &str = r#"
function main(): int
  local n = 5;
  local m = 7;
  local c = function (x: int): int
    return x + n;
  end;
  local b = function (x: int): int
    return c(x) + m;
  end;
  print(b(10));
  return 0
end
"#;

#[test]
fn non_empty_inner_handle_jits_and_three_tier_match() {
    three_tier_match(INNER_CAPTURE_SRC);
    let (_, stderr) = jit_run(INNER_CAPTURE_SRC);
    let set = jit_set(&stderr);
    assert!(set.iter().any(|n| n == "main"), "main 应进 JIT 集合: {:?}", set);
    assert_eq!(
        set.iter().filter(|n| n.starts_with("__c")).count(),
        2,
        "c / b 两个合成闭包都应在 JIT 集合: {:?}",
        set
    );
}
