//! 标准库第二批（`std/map.lm` / `std/set.lm` / `std/json.lm`）双档对拍与边界断言。
//!
//! - 每个新示例分别在解释档（`run_capture`）与 C 后端（`generate_fast` + `cc`）
//!   运行，三向比对：解释档 == 编译档 == `std/examples/expected/*.out`，逐字节一致。
//! - 边界用例（空表 / 删不存在的键 / 扩容回查 / JSON 转义中文·引号·换行·控制字符 /
//!   空集与自并）在两档下单独断言关键行。
//!
//! 没有 C 编译器时原生档跳过（环境缺工具不算失败），与 `native.rs` 同一约定。
//! 本文件只覆盖第二批三个示例；第一批四个示例由 `stdlib.rs` 负责。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn examples_dir() -> PathBuf {
    root().join("std").join("examples")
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

/// 载入示例（展开 import、解析模块私有改名），并跑类型检查；有错直接失败。
fn load_checked(path: &Path) -> Result<lumen::ast::Program, String> {
    let prog = lumen::loader::load(&[path.to_string_lossy().to_string()])?;
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        return Err(format!("类型检查失败：\n{}", msgs.join("\n")));
    }
    Ok(prog)
}

fn run_interp(prog: &lumen::ast::Program) -> Result<String, String> {
    lumen::interp::run_capture(prog, Vec::new())
        .map(|(_code, out)| out)
        .map_err(|e| e.to_string())
}

fn run_native(
    prog: &lumen::ast::Program,
    tmp: &Path,
    name: &str,
) -> Result<String, String> {
    let cc = find_cc().ok_or_else(|| "找不到 C 编译器（cc/gcc/clang）".to_string())?;
    let c = lumen::codegen::generate_fast(prog)?;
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

/// 第二批三个示例（按文件名固定，不混入第一批）。
fn collect_examples() -> Vec<PathBuf> {
    let wanted = ["map_demo.lm", "set_demo.lm", "json_demo.lm"];
    let mut files: Vec<PathBuf> = fs::read_dir(examples_dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension().map(|x| x == "lm").unwrap_or(false)
                && wanted.contains(
                    &p.file_name().unwrap().to_string_lossy().as_ref(),
                )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn stdlib2_examples_two_modes_match_golden() {
    let cc = find_cc();
    let files = collect_examples();
    assert_eq!(files.len(), 3, "第二批示例数量应为 3");

    let tmp = std::env::temp_dir().join(format!("lumen_std2_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let mut fails: Vec<String> = Vec::new();
    for f in &files {
        let name = f
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let prog = match load_checked(f) {
            Ok(p) => p,
            Err(e) => {
                fails.push(format!("  {}: 载入/检查失败\n{}", name, e));
                continue;
            }
        };

        let interp = match run_interp(&prog) {
            Ok(o) => o,
            Err(e) => {
                fails.push(format!("  {}: 解释档失败 {}", name, e));
                continue;
            }
        };

        let golden_path = examples_dir()
            .join("expected")
            .join(format!("{}.out", name));
        let golden = match fs::read_to_string(&golden_path) {
            Ok(g) => g,
            Err(e) => {
                fails.push(format!("  {}: 读不到期望输出 {}: {}", name, golden_path.display(), e));
                continue;
            }
        };

        if interp != golden {
            fails.push(format!(
                "  {}: 解释档与期望不一致\n--- 期望 ---\n{}--- 实际 ---\n{}",
                name, golden, interp
            ));
        }

        // C 后端档：缺 C 编译器时跳过本档比对（不算失败）
        if cc.is_some() {
            let native = match run_native(&prog, &tmp, &name) {
                Ok(o) => o,
                Err(e) => {
                    fails.push(format!("  {}: 编译档失败 {}", name, e));
                    continue;
                }
            };
            if native != golden {
                fails.push(format!(
                    "  {}: 编译档与期望不一致\n--- 期望 ---\n{}--- 实际 ---\n{}",
                    name, golden, native
                ));
            }
            if native != interp {
                fails.push(format!(
                    "  {}: 两档输出不一致\n--- 解释档 ---\n{}--- 编译档 ---\n{}",
                    name, interp, native
                ));
            }
        }
    }

    let _ = fs::remove_dir_all(&tmp);
    assert!(
        fails.is_empty(),
        "标准库第二批示例对拍失败：{} 个用例\n{}",
        fails.len(),
        fails.join("\n")
    );
}

#[test]
fn stdlib2_boundary_cases() {
    let cc = find_cc();
    let files = collect_examples();

    let mut interp_by: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut native_by: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();

    let tmp = std::env::temp_dir().join(format!("lumen_std2_b_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    for f in &files {
        let name = f
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let prog = load_checked(f).expect("第二批示例载入失败");
        let interp = run_interp(&prog).expect("解释档运行失败");
        interp_by.insert(name.clone(), interp);

        if let Some(_) = cc {
            let native = run_native(&prog, &tmp, &name).expect("编译档运行失败");
            native_by.insert(name.clone(), native);
        }
    }

    // map 边界：空表长度 0、空表查表写错误槽、删不存在的键后长度仍 0、扩容后全部查回
    let map_out = interp_by["map_demo"].as_str();
    let map_checks: &[&str] = &[
        "empty len: 0",
        "empty get err: map_get: 键不存在",
        "empty after del: 0",
        "rehash all back: true",
        "14",
    ];
    for line in map_checks {
        assert!(
            map_out.contains(line),
            "解释档 map 缺少边界行 `{}`\n实际输出：\n{}",
            line,
            map_out
        );
    }

    // set 边界：空集长度 0、自并长度等于自身、删除后不含该元素
    let set_out = interp_by["set_demo"].as_str();
    let set_checks: &[&str] = &[
        "empty len: 0",
        "self union len: 3",
        "3",
        "false",
    ];
    for line in set_checks {
        assert!(
            set_out.contains(line),
            "解释档 set 缺少边界行 `{}`\n实际输出：\n{}",
            line,
            set_out
        );
    }

    // json 边界：中文透传、双引号 / 反斜杠 / 换行 / 制表转义、控制字符 \u00XX
    let json_out = interp_by["json_demo"].as_str();
    let json_checks: &[&str] = &[
        "\"hello 中文\"",
        "\"quote\\\"back\\\\slash newline\\n tab\\t\"",
        "\"ctrl: \\u0001 end\"",
        "[1,2,3]",
        "{\"name\":\"json_demo\",\"score\":95,\"tags\":[\"x\",\"y\"]}",
    ];
    for line in json_checks {
        assert!(
            json_out.contains(line),
            "解释档 json 缺少边界行 `{}`\n实际输出：\n{}",
            line,
            json_out
        );
    }

    if let Some(_) = cc {
        for (name, native) in &native_by {
            let interp = interp_by[name].as_str();
            assert_eq!(
                interp, native,
                "边界用例 {name} 两档输出不一致"
            );
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}
