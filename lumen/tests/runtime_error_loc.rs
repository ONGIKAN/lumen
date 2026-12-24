//! 运行时错误带源位置：数组越界 / 字符串下标越界 / 除零 / 取模零，
//! 默认 fast 后端、`--legacy` 后端、解释档 `lumen run` 三档都要报出 `[文件:行]`，
//! 且行号是出错语句所在行（不是函数首行）。
//!
//! 位置未设置时必须优雅降级：只打印原文案，不得出现 `[:0]` / `[main.lm:0]` 这类后缀。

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
    let t = std::env::temp_dir().join(format!("lumen-rterr-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t).unwrap();
    t
}

struct Case {
    name: &'static str,
    src: &'static str,
    /// 解释档出错原文案（逐字节，不含位置后缀）
    msg_interp: &'static str,
    /// 原生档（fast / legacy 共用 rt.rs）出错原文案
    msg_native: &'static str,
    /// 出错语句所在行（1 起）
    line: u32,
}

/// 五个覆盖类：数组越界、字符串下标越界、除零、取模零（数组写越界顺带覆盖）。
/// S30 起字符串越界三档文案已统一（`字符串越界：下标 X，长度 N`），不再分档断言。
const CASES: &[Case] = &[
    Case {
        name: "array_oob",
        src: "function main(): int\n  local a = [1, 2, 3];\n  local x = a[5];\n  return 0\nend\n",
        msg_interp: "数组越界：下标 5，长度 3",
        msg_native: "数组越界：下标 5，长度 3",
        line: 3,
    },
    Case {
        name: "array_oob_set",
        src: "function main(): int\n  local a = [1, 2, 3];\n  a[5] = 9;\n  return 0\nend\n",
        msg_interp: "数组越界：下标 5，长度 3",
        msg_native: "数组越界：下标 5，长度 3",
        line: 3,
    },
    Case {
        name: "string_oob",
        src: "function main(): int\n  local s = \"abc\";\n  local c = s[5];\n  return 0\nend\n",
        msg_interp: "字符串越界：下标 5，长度 3",
        msg_native: "字符串越界：下标 5，长度 3",
        line: 3,
    },
    Case {
        name: "div_zero",
        src: "function main(): int\n  local x = 1 / 0;\n  return 0\nend\n",
        msg_interp: "整数除以零",
        msg_native: "整数除以零",
        line: 2,
    },
    Case {
        name: "mod_zero",
        src: "function main(): int\n  local x = 1 % 0;\n  return 0\nend\n",
        msg_interp: "整数取模零",
        msg_native: "整数取模零",
        line: 2,
    },
];

/// 跑解释档（`lumen run`）。JIT 在本测试里关闭：位置跟踪挂在解释器语句边界上，
/// JIT 合成出口（jit_rt.rs）属于本波次禁止改动的文件，单列在报告的已知缺口里。
fn run_interp(proj: &PathBuf, file: &PathBuf) -> String {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .env("LUMEN_NO_JIT", "1")
        .output()
        .expect("启动 lumen run 失败");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// 编译并跑原生后端。`legacy` 为 true 走 `--legacy` 单 TU；否则默认 fast 多段。
/// 越界检查默认被 `-DLM_NO_BOUNDS` 编掉，所以原生档一律带 `--safe`。
fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool) -> String {
    let exe = proj.join("prog");
    let file_s = file.to_string_lossy().into_owned();
    let exe_s = exe.to_string_lossy().into_owned();
    let mut args: Vec<String> = vec!["build".into(), "--safe".into()];
    if legacy {
        args.push("--legacy".into());
    }
    args.push(file_s);
    args.push("-o".to_string());
    args.push(exe_s);
    let built = Command::new(lumen_bin())
        .args(&args)
        .current_dir(proj)
        .output()
        .expect("启动 lumen build 失败");
    if !built.status.success() {
        return format!(
            "[build 失败]\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
    }
    let out = Command::new(&exe)
        .current_dir(proj)
        .output()
        .expect("运行产物失败");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn check_stderr(stderr: &str, msg: &str, file: &str, line: u32) {
    let want = format!("lumen runtime error: {}  [{}:{}]", msg, file, line);
    assert!(
        stderr.contains(&want),
        "stderr 未带正确位置后缀：\n期望: {}\n实际:\n{}",
        want,
        stderr
    );
    // 不许出现垃圾后缀：未设置位置时只能降级，不能打出 [:0] / [x:0]
    assert!(!stderr.contains(":0]"), "stderr 出现行号 0 的垃圾后缀:\n{}", stderr);
    assert!(!stderr.contains("[:]"), "stderr 出现空位置后缀:\n{}", stderr);
}

#[test]
fn runtime_errors_carry_location_three_modes() {
    let cc = std::env::var("LUMEN_CC")
        .is_ok()
        || std::process::Command::new("cc")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if !cc {
        eprintln!("跳过：找不到 C 编译器");
        return;
    }

    let mut fails: Vec<String> = Vec::new();
    for case in CASES {
        let proj = scratch(case.name);
        let file = proj.join("main.lm");
        fs::write(&file, case.src).unwrap();
        let file_name = file.file_name().unwrap().to_string_lossy().into_owned();

        let interp = run_interp(&proj, &file);
        if let Err(e) = std::panic::catch_unwind(|| {
            check_stderr(&interp, case.msg_interp, &file_name, case.line)
        }) {
            fails.push(format!("[interp/{}] {:?}", case.name, e));
        }

        let fast = run_native(&proj, &file, false);
        if let Err(e) = std::panic::catch_unwind(|| {
            check_stderr(&fast, case.msg_native, &file_name, case.line)
        }) {
            fails.push(format!("[fast/{}] {:?}\n{}", case.name, e, fast));
        }

        let legacy = run_native(&proj, &file, true);
        if let Err(e) = std::panic::catch_unwind(|| {
            check_stderr(&legacy, case.msg_native, &file_name, case.line)
        }) {
            fails.push(format!("[legacy/{}] {:?}\n{}", case.name, e, legacy));
        }
    }
    assert!(fails.is_empty(), "位置断言失败：\n{}", fails.join("\n"));
}

/// 位置可选：RtError 不带位置时 Display 不得追加任何后缀。
#[test]
fn rt_error_location_is_optional() {
    let e = lumen::interp::RtError {
        msg: "x".into(),
        short: None,
        loc: None,
    };
    assert_eq!(e.to_string(), "lumen runtime error: x");

    let e2 = lumen::interp::RtError {
        msg: "x".into(),
        short: None,
        loc: Some(("main.lm".into(), 12)),
    };
    assert_eq!(e2.to_string(), "lumen runtime error: x  [main.lm:12]");
}
