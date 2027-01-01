//! S37：内建参数「类型不符 / 取值非法」文案三档（fast 默认 / `--legacy` / 解释档 `lumen run`）逐字节一致回归网。
//!
//! 统一口径：
//!
//! - 类型不符 → `<内建名> 需要<期望类型>，实际 <实际类型名>`：期望类型名 ASCII
//!   开头时「需要」后空一格，中文开头时不空格（`ord 需要 string` / `push 需要数组`）；
//! - 取值非法 → `<内建名>(<实参>) 非法：<原因>`（`ord("")` 定为 `ord("") 非法：空字符串`）；
//! - 类型名词表两侧逐字相同：int / float / bool / string / 数组 / map / 结构体 /
//!   指针 / 闭包 / chan / future / shared / void（解释档 `val_kind()`，
//!   原生档 `lm_typename()`；S41 起 `Value::Func` / `T_FN` 口径统一为「闭包」）。
//!
//! 覆盖形状：`ord(1)`、`ord("")`、`parse_int(1)`、`parse_float(1)`、`char_at(1,0)`、
//! `substr(1,0,1)`、`find(1,"a")`、`find("a",1)`（第二个参数类型不符）、`push(1,2)`。
//! 致命用例三档退出码都为 1，stderr 逐字节相同（含 Wave-10 既有 `[文件:行]` 定位）。
//!
//! 备注：`push` 的接收者类型检查在 checker 静态层也有特判，原生档静态编译会先报
//! E3003 中止；为走到原生运行时类型不符分支，该用例的原生构建带 `LUMEN_NO_CHECK=1`。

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
    let t = std::env::temp_dir().join(format!("lumen-s37-{}-{}", tag, std::process::id()));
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
    /// 原生静态检查会先中止的用例，构建时跳过 checker。
    skip_check: bool,
}

const CASES: &[Case] = &[
    Case {
        name: "ord_int",
        src: "function main(): int\n  local x = ord(1);\n  return 0\nend\n",
        msg: "ord 需要 string，实际 int",
        line: 2,
        skip_check: false,
    },
    Case {
        name: "ord_empty_string",
        src: "function main(): int\n  local x = ord(\"\");\n  return 0\nend\n",
        msg: "ord(\"\") 非法：空字符串",
        line: 2,
        skip_check: false,
    },
    Case {
        name: "parse_int_int",
        src: "function main(): int\n  local x = parse_int(1);\n  return 0\nend\n",
        msg: "parse_int 需要 string，实际 int",
        line: 2,
        skip_check: false,
    },
    Case {
        name: "parse_float_int",
        src: "function main(): int\n  local x = parse_float(1);\n  return 0\nend\n",
        msg: "parse_float 需要 string，实际 int",
        line: 2,
        skip_check: false,
    },
    Case {
        name: "char_at_int",
        src: "function main(): int\n  local c = char_at(1, 0);\n  return 0\nend\n",
        msg: "char_at 需要 string，实际 int",
        line: 2,
        skip_check: false,
    },
    Case {
        name: "substr_int",
        src: "function main(): int\n  local t = substr(1, 0, 1);\n  return 0\nend\n",
        msg: "substr 需要 string，实际 int",
        line: 2,
        skip_check: false,
    },
    Case {
        name: "find_first_int",
        src: "function main(): int\n  local i = find(1, \"a\");\n  return 0\nend\n",
        msg: "find 需要 string，实际 int",
        line: 2,
        skip_check: false,
    },
    Case {
        name: "find_second_int",
        src: "function main(): int\n  local i = find(\"a\", 1);\n  return 0\nend\n",
        msg: "find 需要 string，实际 int",
        line: 2,
        skip_check: false,
    },
    Case {
        name: "push_int",
        src: "function main(): int\n  local x = push(1, 2);\n  return 0\nend\n",
        msg: "push 需要数组，实际 int",
        line: 2,
        skip_check: true,
    },
];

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
            stderr: format!(
                "[build 失败]\n{}",
                String::from_utf8_lossy(&built.stderr)
            ),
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

#[test]
fn builtin_type_msg_three_modes_byte_identical() {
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
        let fast = run_native(&proj, &file, false, case.skip_check);
        let legacy = run_native(&proj, &file, true, case.skip_check);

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

        // 3. 文案与位置后缀逐字节正确。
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
            // 不许出现垃圾后缀：未设置位置时只能降级，不能打出 [:0] / [x:0]
            if out.stderr.contains(":0]") {
                fails.push(format!(
                    "[{}/{}] stderr 出现行号 0 垃圾后缀:\n{}",
                    label, case.name, out.stderr
                ));
            }
        }
    }

    assert!(fails.is_empty(), "内建类型/取值非法文案三档一致性失败：\n{}", fails.join("\n"));
}
