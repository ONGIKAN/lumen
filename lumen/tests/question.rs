//! `?` 短路错误传播运算符的端到端测试。
//!
//! 覆盖：无错路径取值、有错短路（零值 + 错误槽保留）、两层嵌套传播、
//! 跨模块传播，以及解释档与 C 编译档逐字节一致。JIT 档对含 `?` 的函数
//! 整只退回解释执行（见 jit.rs 的 Scan 策略），三档行为一致。

use std::fs;
use std::process::Command;

// ---------------------------------------------------------------- 辅助

fn check_prog(prog: &lumen::ast::Program) {
    let errs = lumen::checker::check(prog);
    assert!(errs.is_empty(), "类型检查失败: {:?}", errs);
}

fn parse_src(src: &str) -> lumen::ast::Program {
    match lumen::parse_program(src) {
        Ok(p) => p,
        Err(e) => panic!("解析失败: {}", e),
    }
}

fn interp_prog(prog: &lumen::ast::Program) -> String {
    lumen::interp::run_capture(prog, Vec::new())
        .map(|(_, out)| out)
        .expect("解释执行失败")
}

fn interp_src(src: &str) -> String {
    let prog = parse_src(src);
    check_prog(&prog);
    interp_prog(&prog)
}

/// 临时目录里落地多文件，按 import 关系载入（入口为列表第一项）。
fn load_files(entries: &[(String, String)]) -> lumen::ast::Program {
    let dir = std::env::temp_dir().join(format!("lumen_question_test_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (name, src) in entries {
        fs::write(dir.join(name), src).unwrap();
    }
    let paths: Vec<String> = entries
        .iter()
        .map(|(n, _)| dir.join(n).to_string_lossy().into_owned())
        .collect();
    lumen::loader::load(&paths).expect("载入多文件失败")
}

fn find_cc() -> Option<String> {
    if let Ok(c) = std::env::var("LUMEN_CC") {
        if !c.is_empty() {
            return Some(c);
        }
    }
    for c in ["cc", "gcc", "clang"] {
        if Command::new(c)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Some(c.to_string());
        }
    }
    None
}

/// C 后端编译并运行；缺 C 编译器时返回 None（环境缺工具不算失败）。
fn native_run(prog: &lumen::ast::Program) -> Option<String> {
    let cc = find_cc()?;
    let split = lumen::rt::split_rt();
    let tmp = std::env::temp_dir().join(format!("lumen_question_native_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    fs::write(tmp.join("lm_rt.h"), &split.header).unwrap();
    fs::write(tmp.join("lm_rt.c"), &split.body).unwrap();

    let c = match lumen::codegen::generate(prog) {
        Ok(c) => c,
        Err(e) => panic!("代码生成失败: {}", e),
    };
    let cf = tmp.join("prog.c");
    let ef = tmp.join("prog");
    fs::write(&cf, c).unwrap();

    let st = Command::new(&cc)
        .args(["-std=c11", "-O1", "-w"])
        .arg(&cf)
        .arg(tmp.join("lm_rt.c"))
        .arg("-o")
        .arg(&ef)
        .arg("-lm")
        .output()
        .expect("调用 C 编译器失败");
    if !st.status.success() {
        panic!(
            "C 编译失败:\n{}",
            String::from_utf8_lossy(&st.stderr)
        );
    }
    let out = Command::new(&ef).output().expect("运行原生程序失败");
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

// ---------------------------------------------------------------- 用例源码

/// 无错路径：`?` 取值即内层值。
const SRC_NO_ERROR: &str = r#"
function may_fail(): int
  return 42
end

function caller(): int
  local v = may_fail()?;
  return v
end

function main(): int
  print(caller());
  return 0
end
"#;

/// 有错短路：mid 不再执行后续语句，按 int 零值 0 返回，错误槽保留。
const SRC_SHORT: &str = r#"
function risky(): int
  set_error("boom");
  return 7
end

function mid(): int
  local v = risky()?;
  print("after");
  return v
end

function main(): int
  local r = mid();
  print(r);
  print(last_error());
  return 0
end
"#;

/// 两层嵌套传播：risky → mid → top，两层 `?` 依次短路。
const SRC_NESTED: &str = r#"
function risky(): int
  set_error("boom");
  return 7
end

function mid(): int
  local v = risky()?;
  return v
end

function top(): int
  local w = mid()?;
  return w
end

function main(): int
  local r = top();
  print(r);
  print(last_error());
  return 0
end
"#;

/// 闭包内短路：闭包返回 int，出错按零值 0 返回。
const SRC_CLOSURE: &str = r#"
function risky(): int
  set_error("boom");
  return 7
end

function main(): int
  local f = function(): int
    local v = risky()?;
    return v
  end;
  local r = f();
  print(r);
  print(last_error());
  return 0
end
"#;

const MOD_A: &str = r#"
module A
export function risky(): int
  set_error("boom");
  return 7
end
end
"#;

const MOD_B: &str = r#"
import "mod_a.lm"

function top(): int
  local w = risky()?;
  return w
end

function main(): int
  local r = top();
  print(r);
  print(last_error());
  return 0
end
"#;

// ---------------------------------------------------------------- 解释档

#[test]
fn question_no_error_passes_through() {
    assert_eq!(interp_src(SRC_NO_ERROR), "42\n");
}

#[test]
fn question_short_circuits_with_zero_and_keeps_slot() {
    // 0（int 零值）；错误槽仍是 boom；"after" 不得打印
    assert_eq!(interp_src(SRC_SHORT), "0\nboom\n");
}

#[test]
fn question_nested_two_layer_propagation() {
    assert_eq!(interp_src(SRC_NESTED), "0\nboom\n");
}

#[test]
fn question_multi_module_propagation() {
    let prog = load_files(&[
        ("mod_b.lm".to_string(), MOD_B.to_string()),
        ("mod_a.lm".to_string(), MOD_A.to_string()),
    ]);
    check_prog(&prog);
    assert_eq!(interp_prog(&prog), "0\nboom\n");
}

// ---------------------------------------------------------------- 两档一致

#[test]
fn native_matches_interpreter() {
    let cc = match find_cc() {
        Some(c) => c,
        None => {
            eprintln!("跳过：找不到 C 编译器");
            return;
        }
    };

    let cases: Vec<(&str, Option<lumen::ast::Program>)> = vec![
        (SRC_NO_ERROR, None),
        (SRC_SHORT, None),
        (SRC_NESTED, None),
        (SRC_CLOSURE, None),
    ];
    for (src, _) in cases {
        let prog = parse_src(src);
        check_prog(&prog);
        let interp = interp_prog(&prog);
        let native = match native_run(&prog) {
            Some(s) => s,
            None => panic!("C 编译器 {} 不可用", cc),
        };
        assert_eq!(interp, native, "解释档与原生档输出不一致:\n解释档:\n{}\n原生档:\n{}", interp, native);
    }

    // 跨模块用例同样两档对拍
    let prog = load_files(&[
        ("mod_b.lm".to_string(), MOD_B.to_string()),
        ("mod_a.lm".to_string(), MOD_A.to_string()),
    ]);
    check_prog(&prog);
    let interp = interp_prog(&prog);
    let native = match native_run(&prog) {
        Some(s) => s,
        None => panic!("C 编译器 {} 不可用", cc),
    };
    assert_eq!(interp, native, "跨模块用例两档输出不一致:\n解释档:\n{}\n原生档:\n{}", interp, native);
}
