//! 双模式一致性：同一份 .lm，解释器与 C 后端产出的原生程序必须输出完全相同的字节。
//!
//! 没有 C 编译器时整个测试跳过（环境缺工具不算失败）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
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
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Some(c.to_string());
        }
    }
    None
}

#[test]
fn native_and_interpreter_agree() {
    let cc = match find_cc() {
        Some(c) => c,
        None => {
            eprintln!("跳过：找不到 C 编译器");
            return;
        }
    };

    let ex = root().join("examples");
    let mut files: Vec<PathBuf> = fs::read_dir(&ex)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "lm").unwrap_or(false))
        .collect();
    files.sort();
    assert!(files.len() >= 5);

    let tmp = std::env::temp_dir().join(format!("lumen_native_test_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let mut fails = Vec::new();
    for f in &files {
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        let src = fs::read_to_string(f).unwrap();
        let prog = match lumen::parse_program(&src) {
            Ok(p) => p,
            Err(e) => {
                fails.push(format!("  {}: 解析失败 {}", name, e));
                continue;
            }
        };

        // 解释器输出
        let interp = match lumen::interp::run_capture(&prog, Vec::new()) {
            Ok((_, out)) => out,
            Err(e) => {
                fails.push(format!("  {}: 解释失败 {}", name, e));
                continue;
            }
        };

        // C 后端输出
        let c = match lumen::codegen::generate(&prog) {
            Ok(c) => c,
            Err(e) => {
                fails.push(format!("  {}: 代码生成失败 {}", name, e));
                continue;
            }
        };
        // 生成的 C 只 include 运行时头，先把头写出来
        let split = lumen::rt::split_rt();
        fs::write(tmp.join("lm_rt.h"), &split.header).unwrap();
        fs::write(tmp.join("lm_rt.c"), &split.body).unwrap();
        let cfile = tmp.join(format!("{}.c", name));
        let efile = tmp.join(&name);
        fs::write(&cfile, c).unwrap();
        let st = Command::new(&cc)
            .args(["-std=c11", "-O1", "-w"])
            .arg(&cfile)
            .arg(tmp.join("lm_rt.c"))
            .arg("-o")
            .arg(&efile)
            .arg("-lm")
            .output();
        match st {
            Ok(o) if o.status.success() => {}
            Ok(o) => {
                fails.push(format!(
                    "  {}: C 编译失败\n{}",
                    name,
                    String::from_utf8_lossy(&o.stderr)
                ));
                continue;
            }
            Err(e) => {
                fails.push(format!("  {}: 调用 {} 失败 {}", name, cc, e));
                continue;
            }
        }
        let out = Command::new(&efile).output().unwrap();
        let native = String::from_utf8_lossy(&out.stdout).to_string();

        if interp != native {
            fails.push(format!(
                "  {}: 两种模式输出不一致\n   解释器:\n{}\n   原生:\n{}",
                name, interp, native
            ));
        }
        let _ = fs::remove_file(&cfile);
        let _ = fs::remove_file(&efile);
    }
    let _ = fs::remove_dir_all(&tmp);
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}