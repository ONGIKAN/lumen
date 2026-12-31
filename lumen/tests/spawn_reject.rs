//! Wave-19 P3 · `spawn` 拒绝口径四档统一（矩阵 S11）。
//!
//! 四档口径（与 `closure_shapes_matrix.rs` 同一套划分）：
//!
//! - `interp`：`LUMEN_NO_JIT=1 lumen run`（树遍历解释执行，JIT 关闭）
//! - `jit`：`lumen run`（热函数进机器码；逃逸形状按既有口径退回解释执行）
//! - `fast`：`lumen build`（默认 fast 多段 C 后端）
//! - `legacy`：`lumen build --legacy`（旧单 TU C 后端）
//!
//! 基线（87ce3e8 / v0.21.0）实测：interp / jit 走到运行时才报
//! `lumen runtime error: spawn 的目标函数 f 不存在`，fast / legacy 在编译期
//! 报 `E3013`。本包收口：非顶层函数目标在四档都必须于编译期拒绝，同一条
//! `E3013`、同一文案、退出码 1；顶层函数 `spawn` + `future.get()` 四档保持绿。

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
        .expect("启动 lumen run（解释档）失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn run_jit(proj: &PathBuf, file: &PathBuf) -> Outcome {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .output()
        .expect("启动 lumen run（JIT 档）失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool) -> Outcome {
    let exe = proj.join(if legacy { "progL" } else { "prog" });
    let file_s = file.to_string_lossy().into_owned();
    let exe_s = exe.to_string_lossy().into_owned();
    let mut args: Vec<String> = vec!["build".into()];
    if legacy {
        args.push("--legacy".into());
    }
    args.push(file_s);
    args.push("-o".into());
    args.push(exe_s);
    let built = Command::new(lumen_bin())
        .args(&args)
        .current_dir(proj)
        .output()
        .expect("启动 lumen build 失败");
    if !built.status.success() {
        return Outcome {
            code: built.status.code().unwrap_or(-1),
            stdout: String::new(),
            stderr: String::from_utf8_lossy(&built.stderr).into_owned(),
        };
    }
    let out = Command::new(&exe)
        .current_dir(proj)
        .output()
        .expect("运行原生产物失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn four_tiers(proj: &PathBuf, file: &PathBuf) -> [(&'static str, Outcome); 4] {
    [
        ("interp", run_interp(proj, file)),
        ("jit", run_jit(proj, file)),
        ("fast", run_native(proj, file, false)),
        ("legacy", run_native(proj, file, true)),
    ]
}

fn scratch(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-spawn-reject-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t).unwrap();
    t
}

/// 从 stderr 里抽出第一条 `error[E3013]` 整行（不含文件前缀差异之外的内容）。
fn e3013_line(stderr: &str) -> Option<&str> {
    stderr.lines().find(|l| l.contains("error[E3013]"))
}

/// 负向断言：四档都 rc=1、同一条 E3013 整行逐字节一致，且不再落到运行时
/// `spawn 的目标函数 … 不存在` 兜底路径。`want_msg` 是文案主体（不含错误码前缀）。
fn assert_reject_four_tiers(src: &str, want_msg: &str) {
    let proj = scratch(want_msg);
    let file = proj.join("main.lm");
    fs::write(&file, src).unwrap();

    let outcomes = four_tiers(&proj, &file);
    let mut lines: Vec<(&str, &str)> = Vec::new();
    let mut fails: Vec<String> = Vec::new();

    for (label, o) in &outcomes {
        if o.code != 1 {
            fails.push(format!("[{}] 退出码应为 1，实际 {}", label, o.code));
        }
        // 不许再出现运行时兜底报错这条路
        if o.stderr.contains("lumen runtime error: spawn 的目标函数") {
            fails.push(format!("[{}] 仍落到运行时 spawn 目标不存在：\n{}", label, o.stderr));
        }
        match e3013_line(&o.stderr) {
            Some(l) => lines.push((label, l)),
            None => fails.push(format!("[{}] stderr 没有 E3013：\n{}", label, o.stderr)),
        }
    }

    for (label, l) in &lines {
        if !l.contains(want_msg) {
            fails.push(format!("[{}] E3013 文案不符：\n期望含: {}\n实际: {}", label, want_msg, l));
        }
    }
    // 四档 E3013 整行逐字节一致（文件前缀同为 main.lm）
    if let Some((first_label, first)) = lines.first() {
        for (label, l) in &lines[1..] {
            if l != first {
                fails.push(format!(
                    "[{}] E3013 行与 [{}] 不一致：\n  {}: {}\n  {}: {}",
                    label, first_label, first_label, first, label, l
                ));
            }
        }
    }

    let _ = fs::remove_dir_all(&proj);
    assert!(fails.is_empty(), "spawn 拒绝口径四档不一致：\n{}", fails.join("\n"));
}

/// S11-a：局部闭包值当 `spawn` 目标。
#[test]
fn reject_local_closure_four_tiers() {
    let src = r#"
function main(): int
  local f: fn(int) -> int = function (x: int): int
    return x + 1
  end;
  local h: future[int] = spawn f(1);
  return 0
end
"#;
    assert_reject_four_tiers(src, "函数 main: spawn 只能作用于顶层函数，f 不是");
}

/// S11-b：闭包字面量里再嵌一层闭包，`spawn` 落在内层闭包体内。
#[test]
fn reject_nested_closure_four_tiers() {
    let src = r#"
function main(): int
  local outer = function (x: int): int
    local inner = function (y: int): int
      return y + 1
    end;
    local h: future[int] = spawn inner(1);
    return x
  end;
  local g: future[int] = spawn outer(1);
  return 0
end
"#;
    assert_reject_four_tiers(src, "函数 main: spawn 只能作用于顶层函数，inner 不是");
}

/// 正向：顶层函数 `spawn` + `future.get()` 四档都跑通，输出一致。
#[test]
fn accept_top_level_function_four_tiers() {
    let src = r#"
function work(n: int): int
  return n * 2
end

function main(): int
  local h: future[int] = spawn work(21);
  print(h.get());
  return 0
end
"#;
    let proj = scratch("positive");
    let file = proj.join("main.lm");
    fs::write(&file, src).unwrap();

    let outcomes = four_tiers(&proj, &file);
    let mut fails: Vec<String> = Vec::new();
    let mut stdout: Vec<(&str, &str)> = Vec::new();
    for (label, o) in &outcomes {
        if o.code != 0 {
            fails.push(format!("[{}] 退出码应为 0，实际 {}\nstderr:\n{}", label, o.code, o.stderr));
            continue;
        }
        stdout.push((label, o.stdout.trim()));
    }
    for (label, s) in &stdout {
        if *s != "42" {
            fails.push(format!("[{}] 期望输出 42，实际 {:?}", label, s));
        }
    }
    if let Some((first_label, first)) = stdout.first() {
        for (label, s) in &stdout[1..] {
            if s != first {
                fails.push(format!(
                    "[{}] 输出与 [{}] 不一致：\n  {}: {:?}\n  {}: {:?}",
                    label, first_label, first_label, first, label, s
                ));
            }
        }
    }
    let _ = fs::remove_dir_all(&proj);
    assert!(fails.is_empty(), "顶层函数 spawn 正向回归：\n{}", fails.join("\n"));
}
