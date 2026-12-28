//! S41：闭包类型名两侧口径 + 内建类型不符文案间距规则回归网。
//!
//! 背景：本语言没有函数值（函数不能当值传递），原生档 `T_FN` 只装闭包环境句柄，
//! 唯一由 `lm_mkfn()` 产生、调用点仅闭包字面量；解释档 `val_kind()` 早已报「闭包」，
//! 原生档曾误报「函数」，两侧口径不一致。本钉死：
//!
//! 1. `ord(f)` 把闭包传进期待 string 的内建：三档（解释 / 默认原生 / `--legacy` 原生）
//!    stderr 逐字节为 `ord 需要 string，实际 闭包`，退出码全 1；
//! 2. `push(1, 2)` 运行时类型不符：三档逐字节为 `push 需要数组，实际 int`
//!    （「需要」后期望类型名中文开头，不空格）；
//! 3. 静态层（不带 `LUMEN_NO_CHECK`）对 `push(1, 2)` 报 `E3003`，文案同为
//!    `push 需要数组，实际 int`，静态与运行时口径钉死在同一句上。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().expect("crate root");
    for cand in [root.join("target/release/lumen"), root.join("target/debug/lumen")] {
        if cand.exists() {
            return cand;
        }
    }
    root.join("target/debug/lumen")
}

fn scratch(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-s41-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t).unwrap();
    t
}

/// 闭包作实参传给期待 `fn(int) -> int` 的形参，再被 `ord` 当作 string 报错。
const CLOSURE_SRC: &str = r#"function take_closure(f: fn(int) -> int): int
  return ord(f);
end

function main(): int
  local g = function (x: int): int
    return x + 1;
  end;
  return take_closure(g);
end
"#;

/// 运行时 push 类型不符：接收者是 int 不是数组。
const PUSH_SRC: &str = r#"function main(): int
  local x = push(1, 2);
  return 0
end
"#;

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_interp(proj: &PathBuf, file: &PathBuf) -> Outcome {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .env("LUMEN_NO_JIT", "1")
        .output()
        .expect("启动 lumen run 失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool, skip_check: bool) -> Outcome {
    let exe = proj.join(if legacy { "prog-l" } else { "prog" });
    let file_s = file.to_string_lossy().into_owned();
    let exe_s = exe.to_string_lossy().into_owned();
    let mut args: Vec<String> = vec!["build".into(), "--safe".into()];
    if legacy {
        args.push("--legacy".into());
    }
    args.push(file_s);
    args.push("-o".to_string());
    args.push(exe_s);
    let mut cmd = Command::new(lumen_bin());
    cmd.args(&args).current_dir(proj);
    if skip_check {
        cmd.env("LUMEN_NO_CHECK", "1");
    }
    let built = cmd.output().expect("启动 lumen build 失败");
    if !built.status.success() {
        return Outcome {
            code: -1,
            stdout: String::new(),
            stderr: format!("[build 失败]\n{}", String::from_utf8_lossy(&built.stderr)),
        };
    }
    let out = Command::new(&exe).current_dir(proj).output().expect("运行产物失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn cc_available() -> bool {
    std::env::var("LUMEN_CC").is_ok()
        || std::process::Command::new("cc")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
}

#[test]
fn closure_typename_three_modes_byte_identical() {
    if !cc_available() {
        eprintln!("跳过：找不到 C 编译器");
        return;
    }
    let proj = scratch("closure");
    let file = proj.join("main.lm");
    fs::write(&file, CLOSURE_SRC).unwrap();
    let file_name = file.file_name().unwrap().to_string_lossy().into_owned();

    let interp = run_interp(&proj, &file);
    let fast = run_native(&proj, &file, false, true);
    let legacy = run_native(&proj, &file, true, true);

    let want = format!("lumen runtime error: ord 需要 string，实际 闭包  [{}:2]", file_name);
    for (label, out) in [("interp", &interp), ("fast", &fast), ("legacy", &legacy)] {
        assert_eq!(out.code, 1, "[{}] 退出码应为 1，实际 {}（stderr: {}）", label, out.code, out.stderr);
        assert_eq!(
            out.stderr,
            format!("{}\n", want),
            "[{}] stderr 不符",
            label
        );
        assert!(out.stdout.is_empty(), "[{}] 致命用例 stdout 应为空", label);
    }
    assert_eq!(fast.stderr, interp.stderr, "默认原生与解释档 stderr 不一致");
    assert_eq!(legacy.stderr, interp.stderr, "legacy 原生与解释档 stderr 不一致");
}

#[test]
fn push_runtime_msg_three_modes_byte_identical() {
    if !cc_available() {
        eprintln!("跳过：找不到 C 编译器");
        return;
    }
    let proj = scratch("push");
    let file = proj.join("main.lm");
    fs::write(&file, PUSH_SRC).unwrap();
    let file_name = file.file_name().unwrap().to_string_lossy().into_owned();

    let interp = run_interp(&proj, &file);
    let fast = run_native(&proj, &file, false, true);
    let legacy = run_native(&proj, &file, true, true);

    let want = format!("lumen runtime error: push 需要数组，实际 int  [{}:2]", file_name);
    for (label, out) in [("interp", &interp), ("fast", &fast), ("legacy", &legacy)] {
        assert_eq!(out.code, 1, "[{}] 退出码应为 1，实际 {}（stderr: {}）", label, out.code, out.stderr);
        assert_eq!(
            out.stderr,
            format!("{}\n", want),
            "[{}] stderr 不符",
            label
        );
        assert!(out.stdout.is_empty(), "[{}] 致命用例 stdout 应为空", label);
    }
    assert_eq!(fast.stderr, interp.stderr, "默认原生与解释档 push 文案不一致");
    assert_eq!(legacy.stderr, interp.stderr, "legacy 原生与解释档 push 文案不一致");
}

#[test]
fn push_static_checker_same_wording_as_runtime() {
    let proj = scratch("push-static");
    let file = proj.join("main.lm");
    fs::write(&file, PUSH_SRC).unwrap();

    // 不带 LUMEN_NO_CHECK：checker 静态层先中止，不进原生运行时。
    let built = Command::new(lumen_bin())
        .arg("build")
        .arg("--safe")
        .arg(&file)
        .arg("-o")
        .arg(proj.join("prog"))
        .current_dir(proj)
        .output()
        .expect("启动 lumen build 失败");
    let stderr = String::from_utf8_lossy(&built.stderr).into_owned();
    assert_eq!(built.status.code(), Some(1), "静态层应中止（退出码 1），实际: {:?}", built.status.code());
    assert!(stderr.contains("E3003"), "静态报错缺 E3003：\n{}", stderr);
    assert!(
        stderr.contains("push 需要数组，实际 int"),
        "静态文案与运行时不一致，期望含 `push 需要数组，实际 int`：\n{}",
        stderr
    );
}
