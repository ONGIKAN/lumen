//! 非致命文件内建（`read_file_ok` / `write_file_ok` / `file_exists`）三档对拍。
//!
//! 覆盖：写成功、读到内容、读不存在文件（`""` + 错误槽非空）、写到不存在目录
//! （`false` + 错误槽非空）、`file_exists` 文件 / 目录 / 不存在三态、空文件读回 `""`、
//! 非 UTF-8 字节（`\xFF`）往返不 panic。解释档 / 默认 C 多段 / `--legacy` 单 TU 三档
//! 输出逐字节一致；没有 C 编译器时原生两档跳过（与 `barr.rs` 同一约定）。

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const PROBE: &str = r#"
function main(): int
  local F = "/tmp/lumen_fs_ok_file.txt";
  local M = "/tmp/lumen_fs_ok_missing.txt";
  local BAD = "/tmp/lumen_fs_ok_no_such_dir/nope.txt";
  local E = "/tmp/lumen_fs_ok_empty.txt";
  local B = "/tmp/lumen_fs_ok_bin.txt";

  clear_error();
  local w1 = write_file_ok(F, "hello");
  print("write1: " .. to_string(w1));
  local r1 = read_file_ok(F);
  print("read1: " .. r1);

  clear_error();
  local r2 = read_file_ok(M);
  print("readmiss len: " .. to_string(#r2));
  if has_error() == 1 then print("readmiss err: yes") else print("readmiss err: no") end;

  clear_error();
  local w2 = write_file_ok(BAD, "x");
  print("writebad: " .. to_string(w2));
  if has_error() == 1 then print("writebad err: yes") else print("writebad err: no") end;

  print("exists file: " .. to_string(file_exists(F)));
  print("exists dir: " .. to_string(file_exists("/tmp")));
  print("exists miss: " .. to_string(file_exists(M)));

  clear_error();
  local we = write_file_ok(E, "");
  local re = read_file_ok(E);
  print("empty write: " .. to_string(we));
  print("empty read len: " .. to_string(#re));

  local b = chr(255) .. "A" .. chr(255);
  local wb = write_file_ok(B, b);
  local back = read_file_ok(B);
  print("bin write: " .. to_string(wb));
  print("bin eq: " .. to_string(back == b));
  return 0
end
"#;

const WANT: &str = "write1: true\nread1: hello\nreadmiss len: 0\nreadmiss err: yes\nwritebad: false\nwritebad err: yes\nexists file: true\nexists dir: true\nexists miss: false\nempty write: true\nempty read len: 0\nbin write: true\nbin eq: true\n";

const FILES: &[&str] = &[
    "lumen_fs_ok_file.txt",
    "lumen_fs_ok_missing.txt",
    "lumen_fs_ok_empty.txt",
    "lumen_fs_ok_bin.txt",
];

fn clean() {
    for f in FILES {
        let _ = fs::remove_file(std::env::temp_dir().join(f));
    }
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

fn run_interp(src: &str) -> Result<String, String> {
    let prog = lumen::parse_program(src).map_err(|e| format!("解析失败：{}", e))?;
    lumen::interp::run_capture(&prog, Vec::new())
        .map(|(_code, out)| out)
        .map_err(|e| e.to_string())
}

/// 编译并运行一个 C 后端产物。`fast = true` 走默认 C 后端（多段），`false` 走 `--legacy` 单 TU。
/// 返回 (stdout, stderr, 退出码)。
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
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let code = out.status.code().unwrap_or(-1);
    Ok((stdout, stderr, code))
}

#[test]
fn fs_ok_three_modes_agree() {
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_fs_ok_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let mut fails: Vec<String> = Vec::new();

    clean();
    let interp = match run_interp(PROBE) {
        Ok(o) => o,
        Err(e) => {
            fails.push(format!("解释档失败: {}", e));
            String::new()
        }
    };
    if interp != WANT {
        fails.push(format!(
            "解释档输出不符\n  期望:\n{}\n  实际:\n{}",
            WANT, interp
        ));
    }

    if cc.is_none() {
        let _ = fs::remove_dir_all(&tmp);
        clean();
        assert!(fails.is_empty(), "解释档用例不一致：\n{}", fails.join("\n"));
        return;
    }

    for (fast, label) in [(true, "fast"), (false, "legacy")] {
        clean();
        let native = match run_native(PROBE, &tmp, "fs_ok", fast) {
            Ok(o) => o,
            Err(e) => {
                fails.push(format!("  [{}]: 编译档失败 {}", label, e));
                continue;
            }
        };
        let (n_stdout, n_stderr, n_code) = native;
        if n_stdout != WANT {
            fails.push(format!(
                "  [{}]: 输出不符\n  期望:\n{}\n  实际:\n{}",
                label, WANT, n_stdout
            ));
        }
        if n_code != 0 {
            fails.push(format!(
                "  [{}]: 退出码应为 0，实际 {}（stderr: {}）",
                label, n_code, n_stderr
            ));
        }
        if !n_stderr.is_empty() {
            fails.push(format!("  [{}]: stderr 应为空，实际: {}", label, n_stderr));
        }
    }

    let _ = fs::remove_dir_all(&tmp);
    clean();
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}
