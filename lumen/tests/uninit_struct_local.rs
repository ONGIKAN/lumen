//! M5：跨模块「未初始化类型化局部变量」编译失败回归测试。
//!
//! 现象：`types.lm` 定义结构体，`main.lm` `import "types.lm"` 后写 `local r: Res;`，
//! 默认多段后端报 `lm_fld_Res undeclared` / `lm_st_new` 参数过多；解释档把结构体字段
//! 一律填 `Void`，嵌套字段取成员报错。
//!
//! 覆盖：
//! 1. 跨模块 `local r: Res;`：fast（默认多段）/ `--legacy`（单 TU）/ 解释三档输出一致；
//! 2. 同模块 `local r: Res;` 回归（修跨模块不能弄坏同模块）；
//! 3. 字段类型至少覆盖 int、float、string、嵌套 Named 结构体。
//!
//! 用子进程起编译好的 lumen 二进制，在临时目录落真实多文件工程（同 `deps.rs` 约定），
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
    let t = std::env::temp_dir().join(format!("lumen-uninit-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    t
}

fn write(path: &PathBuf, content: &str) {
    std::fs::write(path, content).unwrap();
}

/// 共享结构体定义：int / float / string / 嵌套 Named 四类字段。
const TYPES_LM: &str = r#"type Deep = struct a: int, b: float end
type Res = struct code: int, score: float, msg: string, nest: Deep end
"#;

/// 跨模块入口：import 类型所在文件，声明未初始化的 `Res` 局部并逐字段打印零值。
const MAIN_XMOD_LM: &str = r#"import "types.lm"

function main(): int
  local r: Res;
  print("code:", r.code);
  print("score:", r.score);
  print("msg:", r.msg);
  print("nest:", r.nest.a, r.nest.b);
  return 0
end
"#;

/// 同模块入口：类型与 main 同文件，声明未初始化的 `Res` 局部并逐字段打印零值。
const MAIN_SAME_LM: &str = r#"type Deep = struct a: int, b: float end
type Res = struct code: int, score: float, msg: string, nest: Deep end

function main(): int
  local r: Res;
  print("code:", r.code);
  print("score:", r.score);
  print("msg:", r.msg);
  print("nest:", r.nest.a, r.nest.b);
  return 0
end
"#;

/// 三档共同期望：int 0 / float 0 / string 空 / 嵌套结构体 0 0。
const WANT: &str = "code:\t0\nscore:\t0\nmsg:\t\nnest:\t0\t0\n";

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

/// 起 lumen 子进程；`bin_out` 给定时编译后再跑该产物，返回其 stdout。
fn run_lumen(
    proj: &PathBuf,
    args: &[&str],
    bin_out: Option<&PathBuf>,
) -> Result<String, String> {
    let out = Command::new(lumen_bin())
        .args(args)
        .current_dir(proj)
        .output()
        .map_err(|e| format!("启动 lumen 失败: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "lumen 执行失败（args: {:?}）:\n{}",
            args,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    match bin_out {
        Some(bin) => {
            let run = Command::new(bin)
                .output()
                .map_err(|e| format!("启动产物失败: {}", e))?;
            if !run.status.success() {
                return Err(format!(
                    "产物运行失败:\n{}",
                    String::from_utf8_lossy(&run.stderr)
                ));
            }
            Ok(String::from_utf8_lossy(&run.stdout).to_string())
        }
        None => Ok(String::from_utf8_lossy(&out.stdout).to_string()),
    }
}

/// 把一档结果并入失败列表：`label` 为档位名，`out` 为该档实际 stdout。
fn check_mode(fails: &mut Vec<String>, label: &str, out: Result<String, String>) {
    match out {
        Ok(o) if o != WANT => fails.push(format!(
            "[{}] 输出不符\n  期望:\n{}\n  实际:\n{}",
            label, WANT, o
        )),
        Ok(_) => {}
        Err(e) => fails.push(format!("[{}] 编译/运行失败: {}", label, e)),
    }
}

/// 跨模块：`local r: Res;` 在 fast / legacy / 解释三档都能编过，且零值输出一致。
#[test]
fn cross_module_uninit_struct_local_three_modes_agree() {
    let root = scratch_dir("xmod");
    let types = root.join("types");
    let proj = root.join("proj");
    std::fs::create_dir_all(&types).unwrap();
    std::fs::create_dir_all(proj.join("src")).unwrap();
    write(&types.join("types.lm"), TYPES_LM);
    write(
        &proj.join("lumen.toml"),
        r#"[package]
name = "app"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "app"

[deps]
types = "../types"
"#,
    );
    write(&proj.join("src/main.lm"), MAIN_XMOD_LM);

    let mut fails: Vec<String> = Vec::new();

    // 解释档（不依赖 C 编译器，任何环境都跑）
    check_mode(&mut fails, "interp", run_lumen(&proj, &["run"], None));

    // fast（默认多段）/ legacy（单 TU）：没有 C 编译器时跳过，同 struct_array.rs 约定
    if find_cc().is_some() {
        check_mode(
            &mut fails,
            "fast",
            run_lumen(&proj, &["build"], Some(&proj.join("app"))),
        );
        check_mode(
            &mut fails,
            "legacy",
            run_lumen(
                &proj,
                &["build", "--legacy", "-o", "app_legacy"],
                Some(&proj.join("app_legacy")),
            ),
        );
    }

    assert!(
        fails.is_empty(),
        "跨模块未初始化结构体局部变量三档不一致:\n{}",
        fails.join("\n")
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 同模块回归：类型与 main 同文件，`local r: Res;` 三档输出一致。
#[test]
fn same_module_uninit_struct_local_regression() {
    let root = scratch_dir("smod");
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
"#,
    );
    write(&proj.join("src/main.lm"), MAIN_SAME_LM);

    let mut fails: Vec<String> = Vec::new();

    check_mode(&mut fails, "interp", run_lumen(&proj, &["run"], None));

    if find_cc().is_some() {
        check_mode(
            &mut fails,
            "fast",
            run_lumen(&proj, &["build"], Some(&proj.join("app"))),
        );
        check_mode(
            &mut fails,
            "legacy",
            run_lumen(
                &proj,
                &["build", "--legacy", "-o", "app_legacy"],
                Some(&proj.join("app_legacy")),
            ),
        );
    }

    assert!(
        fails.is_empty(),
        "同模块未初始化结构体局部变量回归失败:\n{}",
        fails.join("\n")
    );
    let _ = std::fs::remove_dir_all(&root);
}
