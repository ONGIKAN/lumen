//! I/O 失败原因码 `io_error_code()` 三档对拍（S17 / v0.10.0）。
//!
//! 四种情形：读不存在文件（ENOENT → 2）、读目录（EISDIR → 21）、读 0o000
//! 文件（EACCES → 13，非 root 才有）、读普通文件成功（→ 0）。解释档 / 默认 C
//! 后端（多段 fast）/ `--legacy` 单 TU 三档返回同一组码；没有 C 编译器时原生两档
//! 跳过（与 `fs_ok.rs` / `fs_error_text.rs` 同一约定）。
//!
//! 权限用例：检测到有效 UID 为 0（root）时跳过该子用例并打印原因——root 对 0o000
//! 文件仍可读，EACCES 不会出现，静默通过会掩盖口径错误。非 Unix 平台该用例同样跳过。

use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

/// 当前进程的有效 UID；非 Unix 平台 / 读不到 `/proc/self/status` 时返回 None（按跳过处理）。
fn effective_uid() -> Option<u32> {
    #[cfg(unix)]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() >= 2 {
                    return parts[1].parse::<u32>().ok();
                }
            }
        }
        None
    }
    #[cfg(not(unix))]
    {
        None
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

/// 构造探针源码。`with_perm` 为 false 时（root / 非 Unix）不插入权限用例。
fn probe_src(missing: &str, dir: &str, perm: &str, ok: &str, with_perm: bool) -> String {
    let perm_block = if with_perm {
        format!(
            "  clear_error();\n  local p = read_file_ok(\"{perm}\");\n  print(\"perm:\", io_error_code());\n"
        )
    } else {
        String::new()
    };
    format!(
        r#"function main(): int
  clear_error();
  local m = read_file_ok("{missing}");
  print("missing:", io_error_code());
  clear_error();
  local d = read_file_ok("{dir}");
  print("dir:", io_error_code());
{perm_block}  clear_error();
  local o = read_file_ok("{ok}");
  print("ok:", io_error_code());
  return 0
end
"#
    )
}

fn run_interp(src: &str) -> Result<String, String> {
    let prog = lumen::parse_program(src).map_err(|e| format!("解析失败：{}", e))?;
    lumen::interp::run_capture(&prog, Vec::new())
        .map(|(_code, out)| out)
        .map_err(|e| e.to_string())
}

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
    std::fs::write(tmp.join("lm_rt.h"), &split.header).unwrap();
    std::fs::write(tmp.join("lm_rt.c"), &split.body).unwrap();

    let cfile = tmp.join(format!("{}.c", name));
    let efile = tmp.join(name);
    std::fs::write(&cfile, &c).unwrap();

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
fn io_error_code_three_modes_agree() {
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_io_code_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();

    let missing = tmp.join("missing.txt");
    let dir = tmp.join("adirectory");
    let perm = tmp.join("perm.txt");
    let ok = tmp.join("ok.txt");

    std::fs::create_dir(&dir).unwrap();
    std::fs::write(&ok, "hello").unwrap();

    // 权限用例：Unix 下造一个 0o000 文件；root 仍可读，故 root / 非 Unix 跳过。
    let uid = effective_uid().unwrap_or(1);
    let with_perm = cfg!(unix) && uid != 0;
    if cfg!(unix) && uid == 0 {
        eprintln!(
            "跳过权限用例：有效 UID 为 0（root），root 可读 0o000 文件，EACCES 不会出现"
        );
    }
    if !cfg!(unix) {
        eprintln!("跳过权限用例：非 Unix 平台，无法制造 0o000 文件");
    }
    #[cfg(unix)]
    if with_perm {
        std::fs::write(&perm, "secret").unwrap();
        std::fs::set_permissions(&perm, std::fs::Permissions::from_mode(0o000)).unwrap();
    }

    let src = probe_src(
        missing.to_str().unwrap(),
        dir.to_str().unwrap(),
        perm.to_str().unwrap(),
        ok.to_str().unwrap(),
        with_perm,
    );

    let mut fails: Vec<String> = Vec::new();

    let interp = match run_interp(&src) {
        Ok(o) => o,
        Err(e) => {
            fails.push(format!("解释档失败: {}", e));
            String::new()
        }
    };
    // 解释档逐行核对原因码
    for line in interp.lines() {
        let (label, want) = match line.split(':').collect::<Vec<&str>>().as_slice() {
            ["missing", v] => ("missing", v.trim()),
            ["dir", v] => ("dir", v.trim()),
            ["perm", v] => ("perm", v.trim()),
            ["ok", v] => ("ok", v.trim()),
            _ => {
                fails.push(format!("解释档出现无法识别的输出行: `{line}`"));
                continue;
            }
        };
        let expected = match label {
            "missing" => "2",
            "dir" => "21",
            "perm" => "13",
            "ok" => "0",
            _ => "?",
        };
        if want != expected {
            fails.push(format!("解释档 {label} 原因码应为 {expected}，实际 {want}"));
        }
    }

    if cc.is_none() {
        // 无 C 编译器：只核对解释档；恢复权限后清理临时目录。
        #[cfg(unix)]
        if with_perm {
            let _ = std::fs::set_permissions(&perm, std::fs::Permissions::from_mode(0o644));
        }
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(fails.is_empty(), "解释档用例不一致：\n{}", fails.join("\n"));
        return;
    }

    let mut natives: Vec<(String, String)> = Vec::new();
    for (fast, label) in [(true, "fast"), (false, "legacy")] {
        let native = match run_native(&src, &tmp, "io_code", fast) {
            Ok(o) => o,
            Err(e) => {
                fails.push(format!("  [{}]: 编译档失败 {}", label, e));
                continue;
            }
        };
        let (n_stdout, n_stderr, n_code) = native;
        if n_stdout != interp {
            fails.push(format!(
                "  [{}]: 与解释档输出不符\n  解释档:\n{}\n  实际:\n{}",
                label, interp, n_stdout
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
        natives.push((label.to_string(), n_stdout));
    }

    // 三档逐字节相等：解释档 == fast == legacy
    if let Some((_, first)) = natives.first() {
        if first != &interp {
            fails.push("原生档之间或与解释档文案不一致".to_string());
        }
        for (label, out) in &natives[1..] {
            if out != first {
                fails.push(format!("原生档 [{}] 与 fast 文案不一致", label));
            }
        }
    }

    #[cfg(unix)]
    if with_perm {
        let _ = std::fs::set_permissions(&perm, std::fs::Permissions::from_mode(0o644));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}
