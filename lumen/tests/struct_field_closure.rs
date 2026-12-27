//! S39：结构体字段里的闭包调用。
//!
//! 形状覆盖（派单 2026-12-27 P1）：
//! 1. 零捕获闭包字段直接调用；
//! 2. 带标量捕获的闭包字段；
//! 3. 闭包字段带多个参数与返回值；
//! 4. 闭包字段在 `--legacy` 单 TU 档同样可调用（随每条用例的档位对拍覆盖）；
//! 5. 别名：`local f = b.f; f(1)` 经局部变量持有闭包字段再调用；
//! 6. 与内置方法同名的字段（`send`），确认没有被方法派发抢走；
//! 7. 嵌套：结构体套结构体，内层字段闭包调用。
//!
//! 每条用例四档对拍：解释档（`LUMEN_NO_JIT=1 lumen run`）== JIT 档（`lumen run`）
//! == 默认编译档（`lumen build` 多段 fast）== `--legacy` 单 TU 档，stdout 逐字节一致、
//! 退出码 0、stderr 为空。风格照抄 `jit_closure.rs`：`CARGO_BIN_EXE_lumen`、临时目录写
//! 文件、`Command` 跑子进程。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().expect("crate root");
    for cand in [root.join("target/release/lumen"), root.join("target/debug/lumen")] {
        if cand.exists() {
            return cand;
        }
    }
    root.join("target/debug/lumen")
}

struct Case {
    name: &'static str,
    src: &'static str,
    want: &'static str,
}

const ZERO_CAPTURE: &str = r#"
type Box = struct f: fn(int) -> int end
function main(): int
  local b = Box { f = function (x: int): int
    return x + 1;
  end };
  print(b.f(41));
  return 0
end
"#;

const CAPTURED_SCALAR: &str = r#"
type Box = struct f: fn(int) -> int end
function main(): int
  local n = 10;
  local b = Box { f = function (x: int): int
    return x + n;
  end };
  print(b.f(32));
  return 0
end
"#;

const TWO_PARAMS: &str = r#"
type Add = struct f: fn(int, int) -> int end
function main(): int
  local a = Add { f = function (x: int, y: int): int
    return x + y;
  end };
  print(a.f(20, 22));
  return 0
end
"#;

const ALIAS: &str = r#"
type Box = struct f: fn(int) -> int end
function main(): int
  local b = Box { f = function (x: int): int
    return x + 1;
  end };
  local f = b.f;
  print(f(41));
  return 0
end
"#;

const METHOD_NAME_FIELD: &str = r#"
type Named = struct send: fn(int) -> int, tag: string end
function main(): int
  local s = Named { send = function (x: int): int
    return x * 2;
  end, tag = "x" };
  print(s.send(20));
  return 0
end
"#;

const NESTED: &str = r#"
type Inner = struct g: fn(int) -> int end
type Outer = struct inner: Inner end
function main(): int
  local o = Outer { inner = Inner { g = function (x: int): int
    return x * 3;
  end } };
  print(o.inner.g(14));
  return 0
end
"#;

const STRING_RETURN: &str = r#"
type S = struct f: fn(int) -> string end
function main(): int
  local b = S { f = function (x: int): string
    return "hi";
  end };
  print(b.f(1));
  return 0
end
"#;

const CASES: &[Case] = &[
    Case { name: "zero_capture", src: ZERO_CAPTURE, want: "42\n" },
    Case { name: "captured_scalar", src: CAPTURED_SCALAR, want: "42\n" },
    Case { name: "two_params", src: TWO_PARAMS, want: "42\n" },
    Case { name: "alias_local", src: ALIAS, want: "42\n" },
    Case { name: "method_name_field", src: METHOD_NAME_FIELD, want: "40\n" },
    Case { name: "nested_inner_field", src: NESTED, want: "42\n" },
    Case { name: "string_return", src: STRING_RETURN, want: "hi\n" },
];

/// 解释档：JIT 关闭，树遍历解释执行。
fn run_interp(proj: &PathBuf, file: &PathBuf) -> (i32, String, String) {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .env("LUMEN_NO_JIT", "1")
        .output()
        .expect("启动 lumen run（解释档）失败");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// JIT 档：默认 `lumen run`，热函数进机器码。
fn run_jit(proj: &PathBuf, file: &PathBuf) -> (i32, String, String) {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .output()
        .expect("启动 lumen run（JIT 档）失败");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 原生后端：`legacy = false` 走默认 fast 多段，`legacy = true` 走 `--legacy` 单 TU。
fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool) -> (i32, String, String) {
    let exe = proj.join("prog");
    let file_s = file.to_string_lossy().into_owned();
    let exe_s = exe.to_string_lossy().into_owned();
    let mut args: Vec<String> = vec!["build".into()];
    if legacy {
        args.push("--legacy".into());
    }
    args.push(file_s);
    args.push("-o".into());
    args.push(exe_s);
    let built = Command::new(lumen_bin())
        .args(&args)
        .current_dir(proj)
        .output()
        .expect("启动 lumen build 失败");
    if !built.status.success() {
        return (
            built.status.code().unwrap_or(-1),
            String::new(),
            format!(
                "[build 失败]\n{}",
                String::from_utf8_lossy(&built.stderr)
            ),
        );
    }
    let out = Command::new(&exe)
        .current_dir(proj)
        .output()
        .expect("运行原生产物失败");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn struct_field_closure_four_modes_agree() {
    let mut fails: Vec<String> = Vec::new();

    for case in CASES {
        let proj = std::env::temp_dir().join(format!(
            "lumen-sfc-{}-{}",
            case.name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&proj);
        fs::create_dir_all(&proj).unwrap();
        let file = proj.join("main.lm");
        fs::write(&file, case.src).unwrap();

        let interp = run_interp(&proj, &file);
        let jit = run_jit(&proj, &file);
        let fast = run_native(&proj, &file, false);
        let legacy = run_native(&proj, &file, true);

        let modes = [
            ("interp", &interp),
            ("jit", &jit),
            ("fast", &fast),
            ("legacy", &legacy),
        ];
        for (label, (code, stdout, stderr)) in modes {
            if *code != 0 {
                fails.push(format!(
                    "[{} / {}]: 退出码应为 0，实际 {}（stderr: {}）",
                    case.name, label, code, stderr
                ));
            }
            if stdout != case.want {
                fails.push(format!(
                    "[{} / {}]: stdout 不符\n  期望: {:?}\n  实际: {:?}",
                    case.name, label, case.want, stdout
                ));
            }
            if !stderr.is_empty() {
                fails.push(format!(
                    "[{} / {}]: stderr 应为空，实际: {}",
                    case.name, label, stderr
                ));
            }
        }
        // 四档逐字节一致
        let golden = &interp.1;
        for (label, (_, stdout, _)) in [("jit", &jit), ("fast", &fast), ("legacy", &legacy)] {
            if stdout != golden {
                fails.push(format!(
                    "[{} / {}]: stdout 与解释档不一致\n  解释档: {:?}\n  {}: {:?}",
                    case.name, label, golden, label, stdout
                ));
            }
        }

        let _ = fs::remove_dir_all(&proj);
    }

    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}
