//! 标准库第三批（`std/fs.lm` / `std/time.lm`）双档对拍与边界断言。
//!
//! - `fs_demo` 分别在解释档（`run_capture`）与 C 后端（`generate_fast` + `cc`）运行，
//!   三向比对：解释档 == 编译档 == `std/examples/expected/fs_demo.out`，逐字节一致；
//!   并在两档下断言正常读写 / 追加 / exists 真假 / 缺失读取 / join 斜杠 / lines 边界关键行。
//! - 注意：`fs_demo` 使用固定的 `/tmp` 演示文件，fs 相关断言集中在同一个测试函数内，
//!   避免并行测试线程共用同一临时文件互相踩踏。
//! - `time_demo` 的时间源是 libc `clock()`（extern FFI）；纯解释档已接入时钟源，extern `clock`
//!   与内建 `time_ms` 在解释档、JIT / C 原生后端均可调用。计时用例在两档下分别断言单调性与
//!   `elapsed_str` 定死格式，不锁死具体毫秒值。
//!
//! 没有 C 编译器时原生档跳过（环境缺工具不算失败），与 `native.rs` 同一约定。
//! 本文件只覆盖第三批；第一批由 `stdlib.rs`、第二批由 `stdlib2.rs` 负责。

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

/// 演示用到的固定临时文件（与 fs_demo.lm 内路径一致）；每次执行前清理，避免跨用例残留。
fn clean_demo_files() {
    for name in ["lumen_std_fs_p4_demo.txt", "lumen_std_fs_p4_missing.txt"] {
        let _ = fs::remove_file(std::env::temp_dir().join(name));
    }
}

/// 边界关键行：正常读写 / 追加 / exists 真假 / 缺失读取 / join 斜杠 / lines 边界。
const FS_CHECKS: &[&str] = &[
    "write ok: true",
    "read back:",
    "alpha",
    "beta",
    "gamma",
    "exists P: true",
    "exists M: false",
    "append ok: true",
    "after append:",
    "delta",
    "missing read len: 0",
    "missing err: fs.read: 文件不存在: /tmp/lumen_std_fs_p4_missing.txt",
    "join 1: /usr/local",
    "join 2: /usr/local",
    "join 3: usr/bin",
    "join 4: x",
    "join 5: y",
    "lines 1 count: 3",
    "lines 2 count: 0",
    "lines 3 count: 1",
    "lines 4 count: 3",
    "lines 5 count: 2",
];

#[test]
fn stdlib3_fs_demo_two_modes() {
    let cc = find_cc();
    let path = examples_dir().join("fs_demo.lm");
    let prog = load_checked(&path).expect("fs_demo 载入失败");

    let tmp = std::env::temp_dir().join(format!("lumen_std3_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    // 解释档
    clean_demo_files();
    let interp = run_interp(&prog).expect("解释档运行失败");

    let golden_path = examples_dir()
        .join("expected")
        .join("fs_demo.out");
    let golden = fs::read_to_string(&golden_path)
        .expect("读不到 fs_demo 黄金输出");

    assert_eq!(
        interp, golden,
        "解释档与黄金输出不一致\n--- 黄金 ---\n{}--- 解释 ---\n{}",
        golden, interp
    );
    for line in FS_CHECKS {
        assert!(
            interp.contains(line),
            "解释档 fs 缺少边界行 `{}`\n实际输出：\n{}",
            line, interp
        );
    }

    // C 后端档：缺 C 编译器时跳过本档比对（不算失败）
    if let Some(_) = cc {
        clean_demo_files();
        let native = run_native(&prog, &tmp, "fs_demo").expect("编译档运行失败");
        assert_eq!(
            native, golden,
            "编译档与黄金输出不一致\n--- 黄金 ---\n{}--- 编译 ---\n{}",
            golden, native
        );
        assert_eq!(interp, native, "fs 两档输出不一致");
        for line in FS_CHECKS {
            assert!(
                native.contains(line),
                "编译档 fs 缺少边界行 `{}`\n实际输出：\n{}",
                line, native
            );
        }
    }

    let _ = fs::remove_dir_all(&tmp);
    clean_demo_files();
}

/// 校验 `elapsed_str` 定死格式：`S.MMMs`（整数部分 + 三位毫秒小数 + 后缀 s）。
fn valid_elapsed(s: &str) -> bool {
    let s = s.trim();
    let Some(rest) = s.strip_suffix('s') else {
        return false;
    };
    let mut parts = rest.split('.');
    let int_part = match parts.next() {
        Some(x) => x,
        None => return false,
    };
    let frac_part = match parts.next() {
        Some(x) => x,
        None => return false,
    };
    if parts.next().is_some() {
        return false;
    }
    if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    frac_part.len() == 3 && frac_part.bytes().all(|b| b.is_ascii_digit())
}

#[test]
fn stdlib3_time_native_monotonic() {
    let path = examples_dir().join("time_demo.lm");
    let prog = load_checked(&path).expect("time_demo 载入失败");

    // 纯解释档已接入时钟源：extern `clock` 在该档可正常调用，两档都断言单调性与格式。
    let interp = run_interp(&prog).expect("解释档运行 time_demo 失败");
    assert!(
        interp.contains("monotonic: true"),
        "解释档计时单调性不成立：\n{}",
        interp
    );
    assert!(
        interp.contains("ms nonneg: true"),
        "解释档毫秒数出现负值：\n{}",
        interp
    );
    let interp_elapsed = interp
        .lines()
        .find(|l| l.starts_with("elapsed:"))
        .expect("解释档缺少 elapsed 输出行");
    let interp_value = interp_elapsed["elapsed:".len()..].trim();
    assert!(
        valid_elapsed(interp_value),
        "解释档 elapsed_str 格式非法：`{}`（期望 S.MMMs）",
        interp_value
    );

    let cc = match find_cc() {
        Some(c) => c,
        None => return, // 缺 C 编译器跳过原生档，不算失败
    };
    let _ = cc;

    let tmp = std::env::temp_dir().join(format!("lumen_std3_t_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let native = run_native(&prog, &tmp, "time_demo")
        .expect("time_demo 原生后端编译/运行失败");

    assert!(
        native.contains("monotonic: true"),
        "计时单调性不成立：\n{}",
        native
    );
    assert!(
        native.contains("ms nonneg: true"),
        "毫秒数出现负值：\n{}",
        native
    );

    // 抽取 `elapsed: <S.MMMs>` 一行，校验定死格式
    let elapsed_line = native
        .lines()
        .find(|l| l.starts_with("elapsed:"))
        .expect("缺少 elapsed 输出行");
    let value = elapsed_line["elapsed:".len()..].trim();
    assert!(
        valid_elapsed(value),
        "elapsed_str 格式非法：`{}`（期望 S.MMMs）",
        value
    );

    let _ = fs::remove_dir_all(&tmp);
}
