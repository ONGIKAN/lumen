//! 标准库（`std/`）双档对拍与边界断言。
//!
//! - 每个 `std/examples/*.lm` 分别在解释档（`run_capture`）与 C 后端（`generate_fast` + `cc`）
//!   运行，三向比对：解释档 == 编译档 == `std/examples/expected/*.out`，逐字节一致。
//! - 边界用例（空串 / 中文串 / 负数 / 越界 / 除零保护）在 `boundary.lm` 上单独断言关键行。
//!
//! 没有 C 编译器时原生档跳过（环境缺工具不算失败），与 `native.rs` 同一约定。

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

/// 载入示例（展开 import、解析模块私有改名），跑原型层检查 → 单态化 → 实例层补查；有错直接失败。
fn load_checked(path: &Path) -> Result<lumen::ast::Program, String> {
    let prog = lumen::loader::load(&[path.to_string_lossy().to_string()])?;
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        return Err(format!("类型检查失败：\n{}", msgs.join("\n")));
    }
    let (mono, n_inst) = lumen::mono::monomorphize(&prog).map_err(|es| {
        es.iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    if n_inst > 0 {
        let errs = lumen::checker::check(&mono);
        if !errs.is_empty() {
            let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
            return Err(format!("实例层类型检查失败：\n{}", msgs.join("\n")));
        }
    }
    Ok(mono)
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

/// 明确豁免黄金对拍的示例：必须是「原生/JIT 专用、解释档无时钟源或输出不确定」的那几个，
/// 各自有本批次的专用测试兜底。**只允许列名字，不许拿"没写黄金输出"当豁免理由**——
/// 表外来路不明的新示例会在这里直接判失败，防止有人靠漏写 expected 悄悄逃过对拍。
const NATIVE_ONLY: &[&str] = &["time_demo"];

/// 自断言示例（v0.11.0 框架层）：输出里带 cwd、主机名、时间戳、线程调度顺序或
/// 依赖图形环境，天然不可能有稳定的黄金输出。它们的正确性由「退出码 + PASS/FAIL 计数」
/// 判定（dev/verify-framework.sh 全量跑一遍），因此不进黄金对拍。
/// 与 NATIVE_ONLY 的区别：这些示例在**两档都跑得起来**，只是输出不稳定。
const SELF_ASSERT: &[&str] = &[
    "gui_geometry",
    "gui_charts",
    "http_parse_test",
    "http_client_demo",
    "svc_path",
    "svc_log",
    "svc_config",
    "svc_rand",
    "svc_task",
];

fn collect_examples() -> Vec<PathBuf> {
    // 收集口径：examples/*.lm 全部纳入黄金对拍（解释档 == 编译档 == expected/<名>.out）；
    // 只有 NATIVE_ONLY 里点名的示例豁免，且豁免项必须**存在**对应的 .lm，否则同样判失败。
    let mut files: Vec<PathBuf> = Vec::new();
    for e in fs::read_dir(examples_dir()).unwrap() {
        let p = match e {
            Ok(e) => e.path(),
            Err(_) => continue,
        };
        if p.extension().map(|x| x != "lm").unwrap_or(true) {
            continue;
        }
        let stem = p.file_stem().unwrap().to_string_lossy().to_string();
        let golden = examples_dir().join("expected").join(format!("{}.out", stem));
        if NATIVE_ONLY.contains(&stem.as_str()) || SELF_ASSERT.contains(&stem.as_str()) {
            continue;
        }
        assert!(
            golden.exists(),
            "示例 {} 没有黄金输出 {}；要么补上 expected，要么这是原生专用示例而必须在 NATIVE_ONLY 里点名",
            p.display(),
            golden.display()
        );
        files.push(p);
    }
    // 自断言表同样不许有僵尸条目
    for name in SELF_ASSERT {
        assert!(
            examples_dir().join(format!("{}.lm", name)).exists(),
            "SELF_ASSERT 里的 {} 没有对应示例文件（名字写错或示例已被删）",
            name
        );
    }
    // 豁免表不许有僵尸条目：点名了却找不到文件，说明名字写错或示例被删
    for name in NATIVE_ONLY {
        assert!(
            examples_dir().join(format!("{}.lm", name)).exists(),
            "NATIVE_ONLY 里的 {} 没有对应示例文件（名字写错或示例已被删）",
            name
        );
    }
    files.sort();
    files
}

#[test]
fn stdlib_examples_two_modes_match_golden() {
    let cc = find_cc();
    let files = collect_examples();
    assert!(!files.is_empty(), "std/examples 下没有示例");

    let tmp = std::env::temp_dir().join(format!("lumen_std_{}", std::process::id()));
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
        "标准库示例对拍失败：{} 个用例\n{}",
        fails.len(),
        fails.join("\n")
    );
}

#[test]
fn stdlib_boundary_cases() {
    let cc = find_cc();
    let f = examples_dir().join("boundary.lm");
    let prog = load_checked(&f).expect("boundary.lm 载入失败");

    let interp = run_interp(&prog).expect("解释档运行失败");

    // 关键边界行（Tab 分隔）：空串、中文字节、负数、越界区间、除零保护、空数组、解析失败
    let checks: &[&str] = &[
        "empty len\t0",
        "empty is_empty\ttrue",
        "empty trim\t[]",
        "zh bytes\t9",
        "abs -17\t17",
        "gcd neg\t6",
        "substr ok\tcde",
        "gcd 0 0\t0",
        "lcm 0 5\t0",
        "max empty\t0",
        "to_int bad\t0",
    ];
    for line in checks {
        assert!(
            interp.contains(line),
            "解释档缺少边界行 `{}`\n实际输出：\n{}",
            line,
            interp
        );
    }

    if let Some(_) = cc {
        let tmp = std::env::temp_dir().join(format!("lumen_std_b_{}", std::process::id()));
        fs::create_dir_all(&tmp).unwrap();
        let native = run_native(&prog, &tmp, "boundary").expect("编译档运行失败");
        for line in checks {
            assert!(
                native.contains(line),
                "编译档缺少边界行 `{}`\n实际输出：\n{}",
                line,
                native
            );
        }
        assert_eq!(
            interp, native,
            "边界用例两档输出不一致"
        );
        let _ = fs::remove_dir_all(&tmp);
    }
}
