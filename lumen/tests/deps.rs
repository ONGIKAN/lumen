//! `[deps]` 集成测试：依赖根目录解析、dep 不存在报错、相对路径按 lumen.toml 目录解析。
//!
//! 用子进程起编译好的 lumen 二进制，造两个真实工程目录（依赖方 + 被依赖方），
//! 不只单测解析器。

use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/lumen")
}

fn scratch_dir(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-deps-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    t
}

/// 被依赖的 `std/math.lm`：最小 gcd（模块私有实现 + 导出）。
const MATH_LM: &str = r#"module math
  function gcd_nonneg(a: int, b: int): int
    local x = a;
    local y = b;
    while y != 0 do
      local t = y;
      y = x % y;
      x = t
    end;
    return x
  end

  export function gcd(a: int, b: int): int
    return gcd_nonneg(a, b)
  end
end
"#;

fn write(path: &PathBuf, content: &str) {
    std::fs::write(path, content).unwrap();
}

#[test]
fn deps_resolve_and_builds_across_projects() {
    let root = scratch_dir("ok");
    let std_dir = root.join("std");
    let proj = root.join("proj");
    std::fs::create_dir_all(std_dir.join("src")).unwrap();
    std::fs::create_dir_all(proj.join("src")).unwrap();
    write(&std_dir.join("math.lm"), MATH_LM);

    write(
        &proj.join("lumen.toml"),
        r#"[package]
name = "app"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"

[deps]
std = "../std"
"#,
    );
    write(
        &proj.join("src/main.lm"),
        r#"import "math.lm"

function main(): int
  print(gcd(12, 18));
  return 0
end
"#,
    );

    let out = Command::new(lumen_bin())
        .arg("build")
        .current_dir(&proj)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "带 [deps] 的工程必须构建成功\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let run = Command::new(proj.join("app"))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "6",
        "gcd(12, 18) 应为 6"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn missing_dep_reports_dep_name() {
    let root = scratch_dir("missing");
    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    write(
        &proj.join("lumen.toml"),
        r#"[package]
name = "app"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"

[deps]
std = "../no-such-dir"
"#,
    );
    write(
        &proj.join("src/main.lm"),
        "function main(): int\n  return 0\nend\n",
    );

    let out = Command::new(lumen_bin())
        .arg("build")
        .current_dir(&proj)
        .output()
        .unwrap();
    assert!(!out.status.success(), "dep 目录不存在时必须非零退出");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("std"), "报错必须指明是哪个依赖: {}", err);
    assert!(err.contains("不存在"), "报错必须说明目录不存在: {}", err);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn relative_dep_path_is_relative_to_toml_dir() {
    // 造一个嵌套工程：lumen.toml 在 proj/ 里，dep 写 "../shared"。
    // 解析基准必须是 lumen.toml 所在目录（proj/），而不是测试进程的 cwd。
    let root = scratch_dir("rel");
    let shared = root.join("shared");
    let proj = root.join("proj");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::create_dir_all(proj.join("src")).unwrap();
    write(&shared.join("math.lm"), MATH_LM);
    let toml = proj.join("lumen.toml");
    write(
        &toml,
        r#"[package]
name = "app"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"

[deps]
std = "../shared"
"#,
    );

    let mf = lumen::toml::load(toml.to_str().unwrap()).expect("toml 读取失败");
    let deps = mf.resolved_deps().expect("dep 目录应存在");
    assert_eq!(deps.len(), 1);
    let (name, path) = &deps[0];
    assert_eq!(name, "std");
    // 必须解析成 <root>/shared，而不是相对测试 cwd 的某个路径。
    assert_eq!(path.canonicalize().unwrap(), shared.canonicalize().unwrap());
    assert!(path.is_absolute(), "相对 dep 必须解析成绝对路径: {}", path.display());

    let _ = std::fs::remove_dir_all(&root);
}
