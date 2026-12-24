//! S30：字符串越界文案三档（fast 默认 / `--legacy` / 解释档 `lumen run`）逐字节一致回归网。
//!
//! 覆盖形状：
//!
//! - `char_at(s, i)`：下标 == 长度、下标为负；
//! - `s[i]` 读：下标 == 长度、下标为负；
//! - 内建 `substr(s, lo, hi)`：hi 超长、lo 为负按区间夹紧切片；lo > hi 反区间返回空串，均不致命；
//! - 合法边界：下标 0 与 len-1 必须正常返回，不受越界检查影响。
//!
//! 致命用例三档退出码都为 1，stderr 逐字节相同（含 Wave-10 既有 `[文件:行]` 定位）；
//! 非致命用例三档退出码 0、stderr 为空、stdout 逐字节相同。
//!
//! 越界检查默认被 `-DLM_NO_BOUNDS` 编掉，原生两档一律带 `--safe`；解释档始终检查。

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
    let t = std::env::temp_dir().join(format!("lumen-s30-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t).unwrap();
    t
}

struct Case {
    name: &'static str,
    src: &'static str,
    /// 致命用例的出错原文案（不含位置后缀）；None 表示不应报错。
    msg: Option<&'static str>,
    /// 出错语句所在行（1 起）；非致命用例填 0。
    line: u32,
    /// 非致命用例期望 stdout；致命用例留空。
    want_stdout: &'static str,
}

/// 八个形状：四个致命（char_at 两 + 下标两），三个 substr 夹紧，一个合法边界负对照。
const CASES: &[Case] = &[
    Case {
        name: "char_at_eq_len",
        src: "function main(): int\n  local s = \"abc\";\n  local c = char_at(s, 3);\n  return 0\nend\n",
        msg: Some("char_at 越界：下标 3，长度 3"),
        line: 3,
        want_stdout: "",
    },
    Case {
        name: "char_at_neg",
        src: "function main(): int\n  local s = \"abc\";\n  local c = char_at(s, -1);\n  return 0\nend\n",
        msg: Some("char_at 越界：下标 -1，长度 3"),
        line: 3,
        want_stdout: "",
    },
    Case {
        name: "idx_eq_len",
        src: "function main(): int\n  local s = \"abc\";\n  local c = s[3];\n  return 0\nend\n",
        msg: Some("字符串越界：下标 3，长度 3"),
        line: 3,
        want_stdout: "",
    },
    Case {
        name: "idx_neg",
        src: "function main(): int\n  local s = \"abc\";\n  local c = s[-1];\n  return 0\nend\n",
        msg: Some("字符串越界：下标 -1，长度 3"),
        line: 3,
        want_stdout: "",
    },
    Case {
        name: "substr_hi_oob",
        src: "function main(): int\n  local s = \"abc\";\n  local t = substr(s, 1, 9);\n  print(\"[\" .. t .. \"]\");\n  return 0\nend\n",
        msg: None,
        line: 0,
        want_stdout: "[bc]\n",
    },
    Case {
        name: "substr_neg_lo",
        src: "function main(): int\n  local s = \"abc\";\n  local t = substr(s, -2, 2);\n  print(\"[\" .. t .. \"]\");\n  return 0\nend\n",
        msg: None,
        line: 0,
        want_stdout: "[ab]\n",
    },
    Case {
        name: "substr_reversed",
        src: "function main(): int\n  local s = \"abc\";\n  local t = substr(s, 2, 1);\n  print(\"[\" .. t .. \"]\");\n  return 0\nend\n",
        msg: None,
        line: 0,
        want_stdout: "[]\n",
    },
    Case {
        name: "legal_boundaries",
        src: "function main(): int\n  local s = \"abc\";\n  print(char_at(s, 0), char_at(s, 2), s[0], s[2]);\n  return 0\nend\n",
        msg: None,
        line: 0,
        // 'a'=97, 'c'=99
        want_stdout: "97\t99\t97\t99\n",
    },
];

/// 三档运行结果：退出码、stdout、stderr。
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

fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool) -> Outcome {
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

#[test]
fn string_oob_msg_three_modes_byte_identical() {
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
        let fast = run_native(&proj, &file, false);
        let legacy = run_native(&proj, &file, true);

        let tiers = [("interp", &interp), ("fast", &fast), ("legacy", &legacy)];

        // 1. 三档退出码必须相同。
        let codes = [interp.code, fast.code, legacy.code];
        if codes.iter().any(|c| *c != codes[0]) {
            fails.push(format!(
                "[{}] 退出码三档不一致：interp={} fast={} legacy={}",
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

        // 3. 三档 stdout 逐字节相同。
        let stdout_blob = [&interp.stdout, &fast.stdout, &legacy.stdout];
        if stdout_blob[1] != stdout_blob[0] || stdout_blob[2] != stdout_blob[0] {
            fails.push(format!(
                "[{}] stdout 三档不一致：\ninterp:\n{}\nfast:\n{}\nlegacy:\n{}",
                case.name, interp.stdout, fast.stdout, legacy.stdout
            ));
        }

        match case.msg {
            Some(msg) => {
                let want = format!("lumen runtime error: {}  [{}:{}]", msg, file_name, case.line);
                for (label, out) in tiers {
                    if out.code != 1 {
                        fails.push(format!("[{}/{}] 期望退出码 1，实际 {}", label, case.name, out.code));
                    }
                    if !out.stderr.contains(&want) {
                        fails.push(format!(
                            "[{}/{}] stderr 未带正确位置后缀：\n期望: {}\n实际:\n{}",
                            label, case.name, want, out.stderr
                        ));
                    }
                    if out.stdout != case.want_stdout {
                        fails.push(format!(
                            "[{}/{}] 致命用例 stdout 应为空，实际:\n{}",
                            label, case.name, out.stdout
                        ));
                    }
                }
                // 不许出现垃圾后缀：未设置位置时只能降级，不能打出 [:0] / [x:0]
                for (label, out) in tiers {
                    if out.stderr.contains(":0]") {
                        fails.push(format!("[{}/{}] stderr 出现行号 0 垃圾后缀:\n{}", label, case.name, out.stderr));
                    }
                }
            }
            None => {
                for (label, out) in tiers {
                    if out.code != 0 {
                        fails.push(format!("[{}/{}] 期望退出码 0，实际 {}，stderr:\n{}", label, case.name, out.code, out.stderr));
                    }
                    if !out.stderr.is_empty() {
                        fails.push(format!("[{}/{}] 非致命用例 stderr 应为空，实际:\n{}", label, case.name, out.stderr));
                    }
                    if out.stdout != case.want_stdout {
                        fails.push(format!(
                            "[{}/{}] stdout 不符：\n期望: {}\n实际: {}",
                            label, case.name, case.want_stdout, out.stdout
                        ));
                    }
                }
            }
        }
    }

    assert!(fails.is_empty(), "字符串越界文案三档一致性失败：\n{}", fails.join("\n"));
}
