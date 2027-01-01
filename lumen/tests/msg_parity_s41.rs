//! S41 遗留三处文案口径跨档一致性回归网（Wave-20 P4）。
//!
//! 背景：基线 v0.22.0 / `342bfea` 实测三处文案在解释档 / fast / legacy 三档形状不一致，
//! 且类型位置打印的是值而不是类型名：
//!
//! 1. `shared[int].fetch_add(<非 int>)`：解释档曾报 `fetch_add 需要 int，实际 x`（打印字符串
//!    值），fast / legacy 曾报 `期望整数`。统一为 `fetch_add 需要 int，实际 <类型名>`，
//!    类型名走 `val_kind()` / `lm_typename()`，与 `push 需要数组，实际 int` 同惯例。
//! 2. 把非闭包值当闭包调用：解释档曾报 `不可调用：1`（打印值），原生档曾报
//!    `调用了一个不是函数的值`。统一为 `不可调用：<类型名>`（T_FN 口径 S41 起就叫
//!    「闭包」，不再说「函数」）。
//! 3. 解释档 `Value::Func` 类型名词表曾留「函数」，与 `T_FN` / `Value::Closure` 的
//!    「闭包」口径统一（本用例不进三档对拍：原生档没有 Func 值表示，引用顶层函数名
//!    在原生档落到 void，属既有跨档表示缺口，不在本包范围）。
//!
//! 覆盖形状：`fetch_add("x")`（string）、`fetch_add(1.5)`（float）、数组下标值 `int()`、
//! 字符串值 `string()`。致命用例三档退出码都为 1，stderr 逐字节相同（含 Wave-10 既有
//! `[文件:行]` 定位）；原生构建带 `LUMEN_NO_CHECK=1` 走到运行时类型不符分支（静态层会先
//! 按 E3003 / E3005 中止，那些静态文案属 checker 域，不在本包）。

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

struct Case {
    name: &'static str,
    src: &'static str,
    /// 致命用例的出错原文案（不含位置后缀）。
    msg: &'static str,
    /// 出错语句所在行（1 起）。
    line: u32,
}

const CASES: &[Case] = &[
    Case {
        name: "fetch_add_string",
        src: "function main(): int\n  local acc = shared[int] (0);\n  acc.fetch_add(\"x\");\n  return 0\nend\n",
        msg: "fetch_add 需要 int，实际 string",
        line: 3,
    },
    Case {
        name: "fetch_add_float",
        src: "function main(): int\n  local acc = shared[int] (0);\n  acc.fetch_add(1.5);\n  return 0\nend\n",
        msg: "fetch_add 需要 int，实际 float",
        line: 3,
    },
    Case {
        name: "call_non_callable_int",
        src: "function main(): int\n  local a = [1];\n  a[0]();\n  return 0\nend\n",
        msg: "不可调用：int",
        line: 3,
    },
    Case {
        name: "call_non_callable_string",
        src: "function main(): int\n  local s = \"x\";\n  s();\n  return 0\nend\n",
        msg: "不可调用：string",
        line: 3,
    },
];

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_interp(proj: &PathBuf, file: &PathBuf, no_jit: bool) -> Outcome {
    let mut cmd = Command::new(lumen_bin());
    cmd.arg("run").arg(file).current_dir(proj);
    if no_jit {
        cmd.env("LUMEN_NO_JIT", "1");
    }
    let out = cmd.output().expect("启动 lumen run 失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool) -> Outcome {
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
    cmd.env("LUMEN_NO_CHECK", "1");
    let built = cmd.output().expect("启动 lumen build 失败");
    if !built.status.success() {
        return Outcome {
            code: -1,
            stdout: String::new(),
            stderr: format!("[build 失败]\n{}", String::from_utf8_lossy(&built.stderr)),
        };
    }
    let out = Command::new(&exe)
        .current_dir(proj)
        .output()
        .expect("运行产物失败");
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
fn s41_msg_three_modes_byte_identical() {
    if !cc_available() {
        eprintln!("跳过：找不到 C 编译器");
        return;
    }

    let mut fails: Vec<String> = Vec::new();
    for case in CASES {
        let proj = scratch(case.name);
        let file = proj.join("main.lm");
        fs::write(&file, case.src).unwrap();
        let file_name = file.file_name().unwrap().to_string_lossy().into_owned();

        let interp = run_interp(&proj, &file, true);
        let interp_jit = run_interp(&proj, &file, false);
        let fast = run_native(&proj, &file, false);
        let legacy = run_native(&proj, &file, true);

        let tiers = [("interp", &interp), ("fast", &fast), ("legacy", &legacy)];

        // 1. 三档退出码必须相同且为 1。
        let codes = [interp.code, fast.code, legacy.code];
        if codes.iter().any(|c| *c != 1) {
            fails.push(format!(
                "[{}] 退出码三档不一致：interp={} fast={} legacy={}（期望全 1）",
                case.name, interp.code, fast.code, legacy.code
            ));
        }

        // 2. 三档 stderr 逐字节相同（含 [文件:行]）。
        let stderr_blob = [&interp.stderr, &fast.stderr, &legacy.stderr];
        if stderr_blob[1] != stderr_blob[0] || stderr_blob[2] != stderr_blob[0] {
            fails.push(format!(
                "[{}] stderr 三档不一致：\ninterp:\n{}\nfast:\n{}\nlegacy:\n{}",
                case.name, interp.stderr, fast.stderr, legacy.stderr
            ));
        }

        // 3. JIT 接手路径与解释档 stderr 也要一致（本批探针的内建/调用出口留在解释层，
        //    JIT 若介入，文案不得分叉）。
        if interp_jit.stderr != interp.stderr {
            fails.push(format!(
                "[{}] JIT 档 stderr 与解释档不一致：\nno-jit:\n{}\njit:\n{}",
                case.name, interp.stderr, interp_jit.stderr
            ));
        }

        // 4. 文案与位置后缀逐字节正确。
        let want = format!("lumen runtime error: {}  [{}:{}]", case.msg, file_name, case.line);
        for (label, out) in tiers {
            if out.stderr != format!("{}\n", want) {
                fails.push(format!(
                    "[{}/{}] stderr 不符：\n期望: {}\n实际:\n{}",
                    label, case.name, want, out.stderr
                ));
            }
            if !out.stdout.is_empty() {
                fails.push(format!(
                    "[{}/{}] 致命用例 stdout 应为空，实际:\n{}",
                    label, case.name, out.stdout
                ));
            }
            if out.stderr.contains(":0]") {
                fails.push(format!(
                    "[{}/{}] stderr 出现行号 0 垃圾后缀:\n{}",
                    label, case.name, out.stderr
                ));
            }
        }
    }

    assert!(fails.is_empty(), "S41 文案三档一致性失败：\n{}", fails.join("\n"));
}
