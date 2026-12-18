//! `[deps]` 集成测试：依赖根目录解析、dep 不存在报错、相对路径按 lumen.toml 目录解析，
//! 以及 Wave 3 的传递性展开：A→B→C 三级可达、成环报错含环路径、按绝对路径去重保序、
//! 无 lumen.toml 的依赖当叶子、单级老工程回归。
//!
//! 用子进程起编译好的 lumen 二进制，造真实工程目录，不只单测解析器。

use std::collections::HashSet;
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

// ---------- Wave 3：传递性依赖 ----------

const C_LM: &str = r#"module c
  export function answer(): int
    return 777
  end
end
"#;

/// ① A→B→C：A 的 import 能落到 B 的依赖 C 里的模块。
#[test]
fn transitive_a_b_c_reaches_c() {
    let root = scratch_dir("abc");
    let a = root.join("a");
    let b = root.join("b");
    let c = root.join("c");
    std::fs::create_dir_all(a.join("src")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::create_dir_all(&c).unwrap();

    write(&c.join("c.lm"), C_LM);
    write(
        &b.join("lumen.toml"),
        r#"[package]
name = "b"
version = "0.1.0"

[deps]
c = "../c"
"#,
    );
    write(
        &a.join("lumen.toml"),
        r#"[package]
name = "a"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"

[deps]
b = "../b"
"#,
    );
    write(
        &a.join("src/main.lm"),
        r#"import "c.lm"

function main(): int
  print(answer());
  return 0
end
"#,
    );

    let out = Command::new(lumen_bin())
        .arg("build")
        .current_dir(&a)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "A→B→C 三级传递必须构建成功\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(a.join("app")).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "777",
        "应能调用到 C 模块的 answer()"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// ② 环 A→B→A：必须非零退出，报错里有完整环路径（A → B → A 的目录）。
#[test]
fn cycle_a_b_a_reports_ring_path() {
    let root = scratch_dir("cycle");
    let a = root.join("a");
    let b = root.join("b");
    std::fs::create_dir_all(a.join("src")).unwrap();
    std::fs::create_dir_all(&b).unwrap();

    write(
        &b.join("lumen.toml"),
        r#"[package]
name = "b"
version = "0.1.0"

[deps]
a = "../a"
"#,
    );
    write(
        &a.join("lumen.toml"),
        r#"[package]
name = "a"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"

[deps]
b = "../b"
"#,
    );
    write(&a.join("src/main.lm"), "function main(): int\n  return 0\nend\n");

    let out = Command::new(lumen_bin())
        .arg("build")
        .current_dir(&a)
        .output()
        .unwrap();
    assert!(!out.status.success(), "成环依赖必须非零退出");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("依赖成环"), "报错必须点明成环: {}", err);
    assert!(err.contains(" → "), "报错必须给出环路径箭头: {}", err);
    assert!(err.contains("a"), "环路径必须包含目录 a: {}", err);
    assert!(err.contains("b"), "环路径必须包含目录 b: {}", err);
    // 环必须首尾相接：路径里 a 出现两次（A → B → A）。
    let a_hits = err.matches("/a").count();
    assert!(a_hits >= 2, "环路径应首尾相接回到 a: {}", err);

    let _ = std::fs::remove_dir_all(&root);
}

/// ③ 同一依赖被两条路径引入：按规范化绝对路径去重，只出现一次；
///    顺序保持「直接依赖按声明顺序，间接依赖按 BFS 层序」。
///    另外：不同工程可以用同一个依赖名，去重键是路径不是名字。
#[test]
fn shared_dep_dedup_by_abs_path_keeps_order() {
    let root = scratch_dir("dedup");
    let proj = root.join("proj");
    let b = root.join("b");
    let c = root.join("c");
    let d = root.join("d");
    let e = root.join("e");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    for d in [&b, &c, &d, &e] {
        std::fs::create_dir_all(d).unwrap();
    }

    // B 与 C 都依赖 D（同一路径）；两边还用了同一个依赖名 "lib" 指向不同目录。
    write(
        &b.join("lumen.toml"),
        r#"[deps]
lib = "../d"
"#,
    );
    write(
        &c.join("lumen.toml"),
        r#"[deps]
lib = "../e"
"#,
    );
    write(
        &proj.join("lumen.toml"),
        r#"[package]
name = "app"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"

[deps]
b = "../b"
c = "../c"
"#,
    );
    write(&proj.join("src/main.lm"), "function main(): int\n  return 0\nend\n");

    let mf = lumen::toml::load(proj.join("lumen.toml").to_str().unwrap())
        .expect("toml 读取失败");
    let deps = mf.resolved_deps_transitive().expect("依赖图无环");

    // 顺序：b, c（直接依赖，声明序）→ d, e（BFS 第一层间接依赖）。
    let names: Vec<&str> = deps.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["b", "c", "lib", "lib"], "BFS 顺序: {:?}", names);

    // 路径去重：四个条目对应四个不同绝对路径，D 只出现一次。
    let paths: HashSet<PathBuf> = deps.iter().map(|(_, p)| p.clone()).collect();
    assert_eq!(paths.len(), 4, "按路径去重后应剩 4 个根: {:?}", deps);
    let d_count = deps
        .iter()
        .filter(|(_, p)| p.canonicalize().unwrap() == d.canonicalize().unwrap())
        .count();
    assert_eq!(d_count, 1, "D 被两条路径引入，只应保留一次: {:?}", deps);

    let _ = std::fs::remove_dir_all(&root);
}

/// ④ 依赖目录里没有 lumen.toml：当叶子处理，不报错；LUMEN_DEBUG=1 时 stderr 留痕。
#[test]
fn dep_without_manifest_is_leaf() {
    let root = scratch_dir("leaf");
    let proj = root.join("proj");
    let plain = root.join("plain");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::create_dir_all(&plain).unwrap();

    write(
        &plain.join("util.lm"),
        r#"module util
  export function value(): int
    return 42
  end
end
"#,
    );
    write(
        &proj.join("lumen.toml"),
        r#"[package]
name = "app"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"

[deps]
plain = "../plain"
"#,
    );
    write(
        &proj.join("src/main.lm"),
        r#"import "util.lm"

function main(): int
  print(value());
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
        "无 lumen.toml 的叶子依赖应构建成功\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(proj.join("app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");

    // 调试痕迹：LUMEN_DEBUG=1 时 stderr 必须能查到「按叶子依赖处理」。
    let debug = Command::new(lumen_bin())
        .env("LUMEN_DEBUG", "1")
        .arg("build")
        .current_dir(&proj)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&debug.stderr);
    assert!(
        err.contains("无 lumen.toml，按叶子依赖处理"),
        "LUMEN_DEBUG=1 应留下叶子依赖痕迹: {}",
        err
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// ⑤ 单级老工程回归：显式给文件名时不读 lumen.toml；带 toml 的单级依赖工程
///    构建/运行输出与旧版一致。
#[test]
fn legacy_single_level_project_regression() {
    let root = scratch_dir("legacy");
    let proj = root.join("proj");
    let std_dir = root.join("std");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::create_dir_all(&std_dir).unwrap();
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
  print(gcd(20, 8));
  return 0
end
"#,
    );

    // 走 toml（省略文件名）：单级依赖行为不变。
    let build = Command::new(lumen_bin())
        .arg("build")
        .current_dir(&proj)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "单级老工程构建失败: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(proj.join("app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "4");

    // 显式给文件名：不读 lumen.toml，依赖根目录不生效；同目录找不到 math.lm，
    // 旧行为是 loader 报「找不到」。
    let direct = Command::new(lumen_bin())
        .arg("run")
        .arg("src/main.lm")
        .current_dir(&proj)
        .output()
        .unwrap();
    let direct_err = String::from_utf8_lossy(&direct.stderr);
    assert!(
        !direct.status.success(),
        "显式文件名且同目录缺 math.lm 时必须失败: {}",
        direct_err
    );
    assert!(
        direct_err.contains("找不到"),
        "报错应来自 loader 找不到文件（toml 依赖未挂上来）: {}",
        direct_err
    );

    let _ = std::fs::remove_dir_all(&root);
}
