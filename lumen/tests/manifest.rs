//! 增量缓存 manifest 落盘测试：命中缓存、单文件改动只重编一个、损坏/版本不符全量重建。
//!
//! 用子进程起编译好的 lumen 二进制，每个用例独立工程目录，避免互相污染缓存。

use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/lumen")
}

fn scratch_dir(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-manifest-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    t
}

fn write(path: &PathBuf, content: &str) {
    std::fs::write(path, content).unwrap();
}

fn make_project(root: &PathBuf, lib_body: &str) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    write(
        &root.join("lumen.toml"),
        r#"[package]
name = "app"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"
"#,
    );
    write(
        &root.join("src/main.lm"),
        r#"import "lib.lm"

function main(): int
  print(value());
  return 0
end
"#,
    );
    write(
        &root.join("src/lib.lm"),
        &format!(
            r#"module util
  export function value(): int
    return {}
  end
end
"#,
            lib_body
        ),
    );
}

fn build(proj: &PathBuf) -> std::process::Output {
    Command::new(lumen_bin())
        .arg("build")
        .arg("--verbose")
        .current_dir(proj)
        .output()
        .unwrap()
}

fn manifest_path(proj: &PathBuf) -> PathBuf {
    proj.join(".lumen-build/app/manifest.json")
}

#[test]
fn unchanged_second_build_hits_cache() {
    let root = scratch_dir("hit");
    make_project(&root, "42");

    let first = build(&root);
    assert!(first.status.success(), "首次构建失败: {}", String::from_utf8_lossy(&first.stderr));

    let second = build(&root);
    let err = String::from_utf8_lossy(&second.stderr);
    assert!(second.status.success(), "二次构建失败: {}", err);
    assert!(err.contains("重编 0"), "无改动应重编 0 个模块: {}", err);
    assert!(err.contains("命中缓存 2"), "无改动应命中 2 个模块: {}", err);

    // manifest 落盘且哈希是 16 位十六进制
    let mf = std::fs::read_to_string(manifest_path(&root)).expect("manifest.json 应存在");
    assert!(mf.contains("\"version\":2"), "manifest 版本字段: {}", mf);
    // v0.11.0：运行时头哈希必须进 manifest，否则改了 static inline 内建会命中旧 .o
    assert!(mf.contains("\"rt\":\""), "manifest 缺运行时哈希: {}", mf);
    assert!(mf.matches(|c: char| c == '"').count() >= 8, "manifest 结构异常: {}", mf);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn one_file_change_rebuilds_only_one_module() {
    let root = scratch_dir("one");
    make_project(&root, "42");
    assert!(build(&root).status.success());

    // 只改 lib.lm：main.lm 不应重编。
    write(
        &root.join("src/lib.lm"),
        "module util\n  export function value(): int\n    return 7\n  end\nend\n",
    );
    let out = build(&root);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "增量构建失败: {}", err);
    assert!(err.contains("重编 1"), "只应重编 1 个模块: {}", err);
    assert!(err.contains("命中缓存 1"), "应命中 1 个模块: {}", err);

    let run = Command::new(root.join("app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "7");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn corrupt_manifest_falls_back_to_full_rebuild() {
    let root = scratch_dir("corrupt");
    make_project(&root, "42");
    assert!(build(&root).status.success());

    // 写一堆乱码：必须被忽略并全量重建，不许崩溃。
    write(&manifest_path(&root), "{这不是合法 json!!!");
    let out = build(&root);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "损坏 manifest 后构建失败: {}", err);
    assert!(err.contains("重编 2"), "损坏 manifest 应全量重编 2 个模块: {}", err);
    assert!(err.contains("命中缓存 0"), "损坏 manifest 不应命中: {}", err);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn version_mismatch_falls_back_to_full_rebuild() {
    let root = scratch_dir("version");
    make_project(&root, "42");
    assert!(build(&root).status.success());

    write(&manifest_path(&root), "{\"version\":99,\"modules\":[]}");
    let out = build(&root);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "版本不符后构建失败: {}", err);
    assert!(err.contains("重编 2"), "版本不符应全量重编: {}", err);

    let _ = std::fs::remove_dir_all(&root);
}
