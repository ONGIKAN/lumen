//! `bool[]` 运行时正确性：解释档、默认 C 后端（fast）、`--legacy` C 后端三向比对。
//!
//! 覆盖：元素读、元素写、`push`、`#b` 长度、`for..in` 遍历、结构体字段上的
//! `bool[]` 读写，以及下标越界读 / 越界写的报错文案（三档逐字节一致）。
//!
//! 没有 C 编译器时原生两档跳过（环境缺工具不算失败），与 `native.rs` 同一约定。

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

fn find_cc() -> Option<String> {
    if let Ok(c) = std::env::var("LUMEN_CC") {
        if !c.is_empty() {
            return Some(c);
        }
    }
    for c in ["cc", "gcc", "clang"] {
        if Command::new(c)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Some(c.to_string());
        }
    }
    None
}

/// 解释档运行：Ok(stdout) / Err(归一化后的报错文案，去掉 `lumen runtime error: ` 前缀)。
fn run_interp(src: &str) -> Result<String, String> {
    let prog = lumen::parse_program(src).map_err(|e| format!("解析失败：{}", e))?;
    match lumen::interp::run_capture(&prog, Vec::new()) {
        Ok((_, out)) => Ok(out),
        Err(e) => Ok(normalize_err(&e.to_string())),
    }
}

/// 去掉 C 运行时与解释器共有的 `lumen runtime error: ` 前缀与首尾空白，便于比对。
fn normalize_err(s: &str) -> String {
    s.trim()
        .strip_prefix("lumen runtime error: ")
        .unwrap_or(s.trim())
        .trim()
        .to_string()
}

/// 编译并运行一个 C 后端产物。`fast = true` 走默认 C 后端，`false` 走 `--legacy` 单 TU。
/// 返回 (stdout, stderr 归一化文案, 退出码)。边界检查保持开启（不定义 LM_NO_BOUNDS）。
fn run_native(
    src: &str,
    tmp: &Path,
    name: &str,
    fast: bool,
) -> Result<(String, String, i32), String> {
    let cc = find_cc().ok_or_else(|| "找不到 C 编译器（cc/gcc/clang）".to_string())?;
    let prog = lumen::parse_program(src).map_err(|e| format!("解析失败：{}", e))?;
    let c = if fast {
        lumen::codegen::generate_fast(&prog)?
    } else {
        lumen::codegen::generate(&prog)?
    };
    let split = lumen::rt::split_rt();
    fs::write(tmp.join("lm_rt.h"), &split.header).unwrap();
    fs::write(tmp.join("lm_rt.c"), &split.body).unwrap();

    let cfile = tmp.join(format!("{}.c", name));
    let efile = tmp.join(name);
    fs::write(&cfile, &c).unwrap();

    let st = Command::new(&cc)
        .args(["-std=c11", "-O1", "-w", "-pthread"])
        .arg(&cfile)
        .arg(tmp.join("lm_rt.c"))
        .arg("-o")
        .arg(&efile)
        .arg("-lm")
        .arg("-ldl")
        .output()
        .map_err(|e| format!("调用 {} 失败: {}", cc, e))?;
    if !st.status.success() {
        return Err(format!(
            "C 编译失败：\n{}",
            String::from_utf8_lossy(&st.stderr)
        ));
    }
    let out = Command::new(&efile).output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = normalize_err(&String::from_utf8_lossy(&out.stderr));
    let code = out.status.code().unwrap_or(-1);
    Ok((stdout, stderr, code))
}

struct Case {
    name: &'static str,
    src: &'static str,
    /// 期望的标准输出（越界用例为空，断言落在报错文案上）。
    want_out: &'static str,
    /// 期望的越界报错文案；None 表示应当正常退出。
    want_err: Option<&'static str>,
}

const BASIC: &str = r#"
function main()
  local t: bool[] = [true, false, true];
  print(#t);
  print(t[0], t[1], t[2]);
  t[1] = true;
  push(t, false);
  push(t, true);
  print(#t);
  print(t[1], t[3], t[4])
end
"#;

const STRUCT_FIELD: &str = r#"
type S = struct used: bool[], n: int end
function main()
  local s = S { used = [], n = 2 };
  push(s.used, true);
  push(s.used, false);
  s.used[1] = true;
  print(#s.used);
  print(s.used[0], s.used[1])
end
"#;

const FOR_IN: &str = r#"
function main()
  local t: bool[] = [true, false, true, false];
  for x in t do
    print(x)
  end;
  print(#t)
end
"#;

const OOB_READ: &str = r#"
function main()
  local a: bool[] = [false, true];
  print(a[5])
end
"#;

const OOB_WRITE: &str = r#"
function main()
  local a: bool[] = [false, true];
  a[5] = false;
  print(a[5])
end
"#;

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "basic_read_write_push_len",
            src: BASIC,
            want_out: "3\ntrue\tfalse\ttrue\n5\ntrue\tfalse\ttrue\n",
            want_err: None,
        },
        Case {
            name: "struct_field_bool_array",
            src: STRUCT_FIELD,
            want_out: "2\ntrue\ttrue\n",
            want_err: None,
        },
        Case {
            name: "for_in_iterate",
            src: FOR_IN,
            want_out: "true\nfalse\ntrue\nfalse\n4\n",
            want_err: None,
        },
        Case {
            name: "oob_read_message",
            src: OOB_READ,
            want_out: "",
            want_err: Some("数组越界：下标 5，长度 2"),
        },
        Case {
            name: "oob_write_message",
            src: OOB_WRITE,
            want_out: "",
            want_err: Some("数组越界：下标 5，长度 2"),
        },
    ]
}

#[test]
fn barr_three_modes_agree() {
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_barr_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let mut fails: Vec<String> = Vec::new();
    for case in cases() {
        let interp = match run_interp(case.src) {
            Ok(o) => o,
            Err(e) => {
                fails.push(format!("  {}: 解释档失败 {}", case.name, e));
                continue;
            }
        };

        // 解释档：正常用例比对 stdout；越界用例比对归一化报错文案。
        match case.want_err {
            Some(want) => {
                if interp != want {
                    fails.push(format!(
                        "  {}: 解释档越界文案不符\n   期望: {}\n   实际: {}",
                        case.name, want, interp
                    ));
                }
            }
            None => {
                if interp != case.want_out {
                    fails.push(format!(
                        "  {}: 解释档输出不符\n   期望:\n{}   实际:\n{}",
                        case.name, case.want_out, interp
                    ));
                }
            }
        }

        if cc.is_none() {
            continue;
        }

        for (fast, label) in [(true, "fast"), (false, "legacy")] {
            let native = match run_native(case.src, &tmp, case.name, fast) {
                Ok(o) => o,
                Err(e) => {
                    fails.push(format!("  {}[{}]: 编译档失败 {}", case.name, label, e));
                    continue;
                }
            };
            let (n_stdout, n_stderr, n_code) = native;
            match case.want_err {
                Some(want) => {
                    if n_stderr != want {
                        fails.push(format!(
                            "  {}[{}]: 越界文案不符\n   期望: {}\n   实际: {}",
                            case.name, label, want, n_stderr
                        ));
                    }
                    if n_code == 0 {
                        fails.push(format!(
                            "  {}[{}]: 越界用例退出码应为非 0，实际 {}",
                            case.name, label, n_code
                        ));
                    }
                }
                None => {
                    if n_stdout != case.want_out {
                        fails.push(format!(
                            "  {}[{}]: 输出不符\n   期望:\n{}   实际:\n{}",
                            case.name, label, case.want_out, n_stdout
                        ));
                    }
                    if n_code != 0 {
                        fails.push(format!(
                            "  {}[{}]: 正常用例退出码应为 0，实际 {}（stderr: {}）",
                            case.name, label, n_code, n_stderr
                        ));
                    }
                }
            }
        }
    }

    let _ = fs::remove_dir_all(&tmp);
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}
