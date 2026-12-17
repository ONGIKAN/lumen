//! 内建遮蔽回归：用户定义的函数可遮蔽同名内建函数，解释档（`run_capture`）与
//! C 后端（`generate_fast` + `cc`）行为必须逐字节一致。
//!
//! 覆盖：
//! - 成功路径：用户函数遮蔽内建 `len`，两档都返回用户函数的结果。
//! - 错误槽路径：用户函数遮蔽内建 `substr`，函数体内 `set_error` 后 `has_error()` 为 1，
//!   两档都必须落到用户函数（不能一档落内建、一档落用户函数）。
//!
//! 语言现状（本测试不提供、也不假设任何"绕过遮蔽访问原内建"的语法）：
//! 一旦用户在顶层定义了与内建同名的函数/外部声明，该名字在本程序内即指向用户定义，
//! 原内建不可再通过该名字访问；需要保留原内建语义时，应在遮蔽前另起名字调用。

use std::fs;
use std::path::Path;
use std::process::Command;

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

/// 遮蔽内建 `substr`（错误槽路径）与 `len`（成功路径）。
/// 期望：两档都调用用户函数，输出 `X / 1 / 42`。
const SRC: &str = r#"
function substr(s: string, lo: int, hi: int): string
  set_error("my substr");
  return "X"
end

function len(x: string): int
  return 42
end

function main(): int
  print(substr("abc", 5, 9));
  print(has_error());
  print(len("hello"));
  return 0
end
"#;

const GOLDEN: &str = "X\n1\n42\n";

fn run_interp(src: &str) -> Result<String, String> {
    let prog = lumen::parse_program(src).map_err(|e| e.to_string())?;
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        return Err(format!("类型检查失败：\n{}", msgs.join("\n")));
    }
    lumen::interp::run_capture(&prog, Vec::new())
        .map(|(_code, out)| out)
        .map_err(|e| e.to_string())
}

fn run_native(src: &str, tmp: &Path, name: &str) -> Result<String, String> {
    let cc = find_cc().ok_or_else(|| "找不到 C 编译器（cc/gcc/clang）".to_string())?;
    let prog = lumen::parse_program(src).map_err(|e| e.to_string())?;
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        return Err(format!("类型检查失败：\n{}", msgs.join("\n")));
    }
    let c = lumen::codegen::generate_fast(&prog)?;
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
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

#[test]
fn builtin_shadow_two_modes_match_golden() {
    let interp = run_interp(SRC).expect("解释档运行失败");
    assert_eq!(interp, GOLDEN, "解释档输出与黄金值不符");

    // 没有 C 编译器时原生档跳过（环境缺工具不算失败），与 native.rs / stdlib.rs 同一约定。
    if find_cc().is_none() {
        eprintln!("跳过编译档：未找到 C 编译器");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("lumen_shadow_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let native = run_native(SRC, &tmp, "shadow").expect("编译档运行失败");
    assert_eq!(native, GOLDEN, "编译档输出与黄金值不符");
    assert_eq!(interp, native, "解释档与编译档输出不一致");
}
