//! `--safe` 边界覆盖回归网（任务 A）。
//!
//! 默认编译档不检查数组/字符串下标越界（为性能，见手册 §11 与 `--safe` 说明），
//! 只有 `lumen build --safe` 或解释执行才查。本文件把 `--safe` 的覆盖面锁成回归网：
//! 八个形状在 fast（默认多段）、`--legacy`（单 TU 装箱）、解释档 `lumen run`
//! 三档都必须：退出码非 0，stderr 含出错原文案，并带 `[<文件名>:<行号>]`，
//! 行号对得上出错语句。
//!
//! 另含一个负对照：`for i = 0, #a - 1` 不得报错、退出码 0、输出与解释档逐字节一致。
//!
//! S30 起字符串越界三档文案已统一（`字符串越界：下标 X，长度 N`），不再分档断言。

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
    let t = std::env::temp_dir().join(format!("lumen-safeb-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t).unwrap();
    t
}

struct Case {
    name: &'static str,
    src: &'static str,
    /// 解释档出错原文案（不含位置后缀）
    msg_interp: &'static str,
    /// 原生档（fast / legacy 共用 rt.rs）出错原文案
    msg_native: &'static str,
    /// 出错语句所在行（1 起）；负对照为 0（不报错）
    line: u32,
    /// 负对照：期望退出码 0、stdout 等于 want_stdout
    good: bool,
    want_stdout: &'static str,
}

const CASES: &[Case] = &[
    Case {
        // 1. 数组读越界
        name: "array_read_oob",
        src: "function main(): int\n  local a = [1, 2, 3];\n  local x = a[5];\n  return 0\nend\n",
        msg_interp: "数组越界：下标 5，长度 3",
        msg_native: "数组越界：下标 5，长度 3",
        line: 3,
        good: false,
        want_stdout: "",
    },
    Case {
        // 2. 数组写越界
        name: "array_write_oob",
        src: "function main(): int\n  local a = [1, 2, 3];\n  a[5] = 9;\n  return 0\nend\n",
        msg_interp: "数组越界：下标 5，长度 3",
        msg_native: "数组越界：下标 5，长度 3",
        line: 3,
        good: false,
        want_stdout: "",
    },
    Case {
        // 3. 经函数传参后的下标越界（实参共享缓冲，检查发生在被调函数体内）
        name: "param_oob",
        src: "function probe(a: int[]): int\n  return a[5]\nend\n\nfunction main(): int\n  local b = [1, 2, 3];\n  return probe(b)\nend\n",
        msg_interp: "数组越界：下标 5，长度 3",
        msg_native: "数组越界：下标 5，长度 3",
        line: 2,
        good: false,
        want_stdout: "",
    },
    Case {
        // 4. 嵌套数组下标（a[1][2]）
        name: "nested_array_oob",
        src: "function main(): int\n  local a = [[1, 2], [3, 4]];\n  local x = a[1][2];\n  return 0\nend\n",
        msg_interp: "数组越界：下标 2，长度 2",
        msg_native: "数组越界：下标 2，长度 2",
        line: 3,
        good: false,
        want_stdout: "",
    },
    Case {
        // 5. string 下标越界（S30 起三档文案统一）
        name: "string_oob",
        src: "function main(): int\n  local s = \"abc\";\n  local c = s[5];\n  return 0\nend\n",
        msg_interp: "字符串越界：下标 5，长度 3",
        msg_native: "字符串越界：下标 5，长度 3",
        line: 3,
        good: false,
        want_stdout: "",
    },
    Case {
        // 6. 结构体数组空表取元素
        name: "sarr_empty_oob",
        src: "type P = struct x: int, y: int end\n\nfunction main(): int\n  local ps: P[] = [];\n  return ps[0].x\nend\n",
        msg_interp: "数组越界：下标 0，长度 0",
        msg_native: "数组越界：下标 0，长度 0",
        line: 5,
        good: false,
        want_stdout: "",
    },
    Case {
        // 7. `for i = 0, #a` 上界：i == #a 必须报（i == #a-1 见负对照）
        name: "for_upper_bound_oob",
        src: "function main(): int\n  local a = [1, 2, 3];\n  for i = 0, #a do\n    local x = a[i]\n  end;\n  return 0\nend\n",
        msg_interp: "数组越界：下标 3，长度 3",
        msg_native: "数组越界：下标 3，长度 3",
        line: 4,
        good: false,
        want_stdout: "",
    },
    Case {
        // 8. 负数下标
        name: "negative_index_oob",
        src: "function main(): int\n  local a = [1, 2, 3];\n  local x = a[-1];\n  return 0\nend\n",
        msg_interp: "数组越界：下标 -1，长度 3",
        msg_native: "数组越界：下标 -1，长度 3",
        line: 3,
        good: false,
        want_stdout: "",
    },
    Case {
        // 负对照：`for i = 0, #a - 1` 全部下标合法，不得报错。
        name: "for_upper_bound_ok",
        src: "function main(): int\n  local a = [1, 2, 3];\n  local s = 0;\n  for i = 0, #a - 1 do\n    s = s + a[i]\n  end;\n  print(\"sum:\", s);\n  return 0\nend\n",
        msg_interp: "",
        msg_native: "",
        line: 0,
        good: true,
        want_stdout: "sum:\t6\n",
    },
];

/// 跑解释档（`lumen run`）。JIT 在本测试里关闭：位置跟踪挂在解释器语句边界上。
fn run_interp(proj: &PathBuf, file: &PathBuf) -> (i32, String, String) {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .env("LUMEN_NO_JIT", "1")
        .output()
        .expect("启动 lumen run 失败");
    let code = out.status.code().unwrap_or(-1);
    (
        code,
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 编译并跑原生后端。`legacy` 为 true 走 `--legacy` 单 TU；否则默认 fast 多段。
/// 越界检查默认被 `-DLM_NO_BOUNDS` 编掉，所以原生档一律带 `--safe`。
fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool) -> (i32, String, String) {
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
        return (
            built.status.code().unwrap_or(-1),
            String::new(),
            format!("[build 失败]\n{}", String::from_utf8_lossy(&built.stderr)),
        );
    }
    let out = Command::new(&exe)
        .current_dir(proj)
        .output()
        .expect("运行产物失败");
    let code = out.status.code().unwrap_or(-1);
    (
        code,
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn check_error(stderr: &str, code: i32, msg: &str, file: &str, line: u32) {
    assert!(code != 0, "期望退出码非 0，实际 {}（stderr: {}）", code, stderr);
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

fn check_ok(stdout: &str, stderr: &str, code: i32, want: &str) {
    assert_eq!(code, 0, "负对照期望退出码 0，实际 {}（stderr: {}）", code, stderr);
    assert_eq!(stdout, want, "负对照 stdout 不符：\n期望: {:?}\n实际: {:?}", want, stdout);
    assert!(stderr.trim().is_empty(), "负对照 stderr 应为空: {}", stderr);
}

#[test]
fn safe_bounds_three_modes() {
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
            if case.good {
                check_ok(&interp.1, &interp.2, interp.0, case.want_stdout);
            } else {
                check_error(&interp.2, interp.0, case.msg_interp, &file_name, case.line);
            }
        }) {
            fails.push(format!("[interp/{}] {:?}", case.name, e));
        }

        for (legacy, label) in [(false, "fast"), (true, "legacy")] {
            let native = run_native(&proj, &file, legacy);
            if let Err(e) = std::panic::catch_unwind(|| {
                if case.good {
                    check_ok(&native.1, &native.2, native.0, case.want_stdout);
                } else {
                    check_error(&native.2, native.0, case.msg_native, &file_name, case.line);
                }
            }) {
                fails.push(format!("[{}/{}] {:?}\n{}", label, case.name, e, native.2));
            }
        }
    }
    assert!(fails.is_empty(), "边界覆盖断言失败：\n{}", fails.join("\n"));
}
