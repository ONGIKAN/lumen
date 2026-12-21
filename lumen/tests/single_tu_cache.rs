//! 单 TU 路径（`--legacy` / `--emit-c`）增量缓存测试。
//!
//! 与多段路径同口径命中：源码哈希 + 运行时哈希 + cc 名 + cc 参数 + codegen 模式，
//! 缺一不可。用子进程起编译好的 lumen 二进制，每个用例独立工程目录，避免互相污染缓存。
//!
//! 单 TU 的两档 codegen：
//!   - `--legacy` → `generate`（boxed），记为 legacy 模式；
//!   - `--emit-c` → `generate_fast`，记为 fast 模式（`--emit-c` 只决定是否把
//!     用户可见的 `<stem>.c` 留在工程目录，不改变产物形态）。

use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/lumen")
}

fn scratch_dir(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-single-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    t
}

fn write(path: &PathBuf, content: &str) {
    std::fs::write(path, content).unwrap();
}

fn main_lm(value: &str) -> String {
    format!(
        "function main(): int\n  print(\"{}\");\n  return 0\nend\n",
        value
    )
}

fn manifest_path(proj: &PathBuf) -> PathBuf {
    proj.join(".lumen-build/app/manifest.json")
}

/// fast 单 TU 档：--emit-c（generate_fast）。
const FAST: &[&str] = &["--emit-c"];
/// legacy 单 TU 档：--legacy（generate / boxed）。
const LEGACY: &[&str] = &["--legacy"];

/// 在工程目录里跑一次 `lumen build main.lm -o app --verbose`，可附加额外参数。
fn build(proj: &PathBuf, extra: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(lumen_bin());
    cmd.arg("build")
        .arg("main.lm")
        .arg("-o")
        .arg("app")
        .arg("--verbose")
        .args(extra)
        .current_dir(proj)
        .output()
        .unwrap()
}

fn run_app(proj: &PathBuf) -> String {
    let out = Command::new(proj.join("app")).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn unchanged_second_build_hits_cache() {
    let root = scratch_dir("hit");
    write(&root.join("main.lm"), &main_lm("42"));

    let first = build(&root, FAST);
    assert!(first.status.success(), "首次构建失败: {}", String::from_utf8_lossy(&first.stderr));

    let second = build(&root, FAST);
    let err = String::from_utf8_lossy(&second.stderr);
    assert!(second.status.success(), "二次构建失败: {}", err);
    assert!(err.contains("单 TU 缓存命中（fast）"), "无改动第二次应命中缓存: {}", err);
    assert!(!err.contains("单 TU 已重编"), "无改动第二次不应重编: {}", err);

    assert_eq!(run_app(&root), "42");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn changed_source_rebuilds() {
    let root = scratch_dir("change");
    write(&root.join("main.lm"), &main_lm("42"));
    assert!(build(&root, FAST).status.success());

    // 改源码内容：必须重编，不能命中旧 .o。
    write(&root.join("main.lm"), &main_lm("7"));
    let out = build(&root, FAST);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "改源码后构建失败: {}", err);
    assert!(err.contains("单 TU 已重编"), "改源码后应重编: {}", err);
    assert!(!err.contains("单 TU 缓存命中"), "改源码后不应命中: {}", err);

    assert_eq!(run_app(&root), "7");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn legacy_and_fast_do_not_cross_hit() {
    let root = scratch_dir("cross");
    write(&root.join("main.lm"), &main_lm("11"));

    // 第一档：--legacy（generate / boxed）
    let first = build(&root, LEGACY);
    let f1 = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "legacy 首次构建失败: {}", f1);
    assert_eq!(run_app(&root), "11");

    // 第二档：fast（generate_fast）。模式不同，绝不能命中 legacy 的 .o。
    let second = build(&root, FAST);
    let f2 = String::from_utf8_lossy(&second.stderr);
    assert!(second.status.success(), "fast 重建失败: {}", f2);
    assert!(f2.contains("单 TU 已重编（fast）"), "fast 模式应因模式不同而重编: {}", f2);
    assert!(!f2.contains("单 TU 缓存命中"), "fast 不应命中 legacy 缓存: {}", f2);
    assert_eq!(run_app(&root), "11");

    // 再切回 legacy：同样必须重编，不能命中 fast 的 .o。
    let third = build(&root, LEGACY);
    let f3 = String::from_utf8_lossy(&third.stderr);
    assert!(third.status.success(), "legacy 再切回失败: {}", f3);
    assert!(f3.contains("单 TU 已重编（legacy）"), "切回 legacy 应重编: {}", f3);
    assert!(!f3.contains("单 TU 缓存命中"), "切回 legacy 不应命中 fast 缓存: {}", f3);
    assert_eq!(run_app(&root), "11");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn rt_hash_mismatch_forces_rebuild() {
    let root = scratch_dir("rthash");
    write(&root.join("main.lm"), &main_lm("23"));
    assert!(build(&root, FAST).status.success());

    // 篡改 manifest 里记录的运行时哈希（模拟 lm_rt.h 的 static inline 内建被改过）。
    let mf = std::fs::read_to_string(manifest_path(&root)).expect("manifest 应存在");
    let corrupted = mf.replace("\"rt\":\"", "\"rt\":\"deadbeef00000000");
    assert_ne!(corrupted, mf, "应替换掉运行时哈希");
    write(&manifest_path(&root), &corrupted);

    let out = build(&root, FAST);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "rt_hash 不一致后构建失败: {}", err);
    assert!(err.contains("单 TU 已重编"), "运行时哈希不一致必须重编: {}", err);
    assert!(!err.contains("单 TU 缓存命中"), "运行时哈希不一致不应命中: {}", err);
    assert_eq!(run_app(&root), "23");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn corrupt_manifest_falls_back_to_full_rebuild() {
    let root = scratch_dir("corrupt");
    write(&root.join("main.lm"), &main_lm("34"));
    assert!(build(&root, FAST).status.success());

    // 写一堆乱码：必须被当作无缓存静默全量重建，不许崩溃。
    write(&manifest_path(&root), "{这不是合法 json!!!");
    let out = build(&root, FAST);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "损坏 manifest 后构建失败: {}", err);
    assert!(err.contains("单 TU 已重编"), "损坏 manifest 应全量重编: {}", err);
    // 可执行文件必须成功产出并运行。
    assert_eq!(run_app(&root), "34");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn old_version_manifest_falls_back_to_full_rebuild() {
    let root = scratch_dir("v2");
    write(&root.join("main.lm"), &main_lm("56"));
    assert!(build(&root, FAST).status.success());

    // 旧 v2 形状：版本号不符必须被当"无缓存"静默重建，不许解析失败/panic。
    write(&manifest_path(&root), "{\"version\":2,\"modules\":[]}");
    let out = build(&root, FAST);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "旧版本 manifest 后构建失败: {}", err);
    assert!(err.contains("单 TU 已重编"), "旧版本 manifest 应全量重编: {}", err);
    assert_eq!(run_app(&root), "56");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn emit_c_keeps_user_visible_source() {
    let root = scratch_dir("emitc");
    write(&root.join("main.lm"), &main_lm("78"));
    let out = build(&root, FAST);
    assert!(out.status.success(), "--emit-c 构建失败: {}", String::from_utf8_lossy(&out.stderr));

    // --emit-c 必须把用户可见的 <stem>.c 留在工程目录。
    let user_c = root.join("app.c");
    let body = std::fs::read_to_string(&user_c).expect("--emit-c 应写出 app.c");
    assert!(!body.trim().is_empty(), "app.c 不应为空");
    assert_eq!(run_app(&root), "78");

    let _ = std::fs::remove_dir_all(&root);
}
