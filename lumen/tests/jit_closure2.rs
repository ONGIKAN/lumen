//! P5 第二阶段：带标量捕获的闭包（int / bool / float）+ 同函数内直接调用进 JIT。
//!
//! 支持形状：闭包体引用的外层变量全是标量，闭包只在声明它的函数体内被直接调用
//! （含循环 / if 内多次调用）。捕获按声明时快照：外层后续修改不影响闭包。
//!
//! 仍然安全退回解释执行的形状：
//! - 捕获容器（数组 / 映射 / 结构体 / 字符串）；
//! - 闭包存进数组 / 结构体 / map；
//! - 闭包作实参传给别的函数、跨函数传递。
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
    let dir = std::env::temp_dir().join(format!("lumen-jit-closure2-{}-{}", std::process::id(), n));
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

/// int / bool / float 三类标量捕获；闭包按声明时快照，外层后续修改不影响闭包。
const SCALAR_CAPTURE_SRC: &str = r#"
function add(a: int, b: int): int
  return a + b
end

function main(): int
  local y = 5;
  local flag = true;
  local r = 1.5;
  local ci = function (x: int): int
    return x + y;
  end;
  local cb = function (): bool
    return flag;
  end;
  local cf = function (x: float): float
    return x * r;
  end;
  print(ci(3));
  print(cb());
  print(cf(2.0));
  -- 快照语义：外层后续修改闭包不可见，仍按声明时的值计算
  y = 99;
  flag = false;
  r = 4.0;
  print(ci(4));
  print(cb());
  print(cf(2.0));
  return 0
end
"#;

#[test]
fn scalar_captures_jit_and_match_interp_with_snapshot() {
    let golden = interp_golden(SCALAR_CAPTURE_SRC);
    let (stdout, stderr) = jit_run(SCALAR_CAPTURE_SRC);

    assert_eq!(
        stdout, golden,
        "JIT 档 stdout 必须与解释档逐字节一致"
    );

    let set = jit_set(&stderr);
    assert!(
        set.iter().any(|n| n == "main"),
        "带标量捕获闭包所在 main 应进入 JIT 集合，实际: {:?}",
        set
    );
    assert!(
        set.iter().any(|n| n.starts_with("__c")),
        "提升出的带捕获闭包应在 JIT 集合里，实际: {:?}",
        set
    );
}

/// 闭包在循环体内创建并多次调用：每轮按当前值快照，结果与解释档一致。
const LOOP_SRC: &str = r#"
function main(): int
  for i = 1, 3 do
    local f = function (x: int): int
      return x + i;
    end;
    print(f(10));
  end;
  return 0
end
"#;

#[test]
fn closure_in_loop_jits_and_matches_interp() {
    let golden = interp_golden(LOOP_SRC);
    let (stdout, stderr) = jit_run(LOOP_SRC);

    assert_eq!(stdout, golden, "循环内闭包输出必须与解释档逐字节一致");

    let set = jit_set(&stderr);
    assert!(
        set.iter().any(|n| n == "main"),
        "循环内闭包所在 main 应进入 JIT 集合，实际: {:?}",
        set
    );
}

/// 捕获容器：不进机器码，外层函数安全退回解释执行，结果仍正确。
const ARRAY_CAPTURE_SRC: &str = r#"
function main(): int
  local a: int[] = [1, 2, 3];
  local f = function (): int
    return len(a);
  end;
  print(f());
  return 0
end
"#;

#[test]
fn container_capture_falls_back_to_interp() {
    let golden = interp_golden(ARRAY_CAPTURE_SRC);
    let (stdout, stderr) = jit_run(ARRAY_CAPTURE_SRC);

    assert_eq!(
        stdout, golden,
        "捕获容器闭包退回解释执行，输出仍须一致"
    );

    let set = jit_set(&stderr);
    assert!(
        !set.iter().any(|n| n == "main"),
        "捕获容器闭包所在 main 不得进 JIT，实际: {:?}",
        set
    );
}

/// 闭包存进数组：句柄出现在实参位置，外层函数安全退回解释执行。
const ARRAY_STORE_SRC: &str = r#"
function main(): int
  local dbl = function (x: int): int
    return x * 2;
  end;
  local fs: (fn(int) -> int)[] = [];
  push(fs, dbl);
  print(dbl(21));
  return 0
end
"#;

#[test]
fn closure_stored_in_array_falls_back_to_interp() {
    let golden = interp_golden(ARRAY_STORE_SRC);
    let (stdout, _) = jit_run(ARRAY_STORE_SRC);

    assert_eq!(
        stdout, golden,
        "闭包进数组退回解释执行，输出仍须一致"
    );
}

/// 闭包作实参跨函数传递：外层函数安全退回解释执行。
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
