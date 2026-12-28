//! G1 泛型骨架（S9 第一步）回归测试：语言认得泛型声明语法，但不打开实例化。
//!
//! 口径：
//!   - 只声明泛型函数 / 泛型结构体、不调用、不当类型用 → 编译通过、运行正常；
//!   - 泛型函数被调用 / 泛型结构体被当类型用 → 检查器报 E3022，非零退出；
//!   - 空类型参数表 `<>`、未闭合类型参数表 → 解析错 E2001，非零退出。
//!
//! 用子进程直跑编译好的 `lumen` 二进制，断言退出码与 stderr 原文；
//! 写法对齐 `fmt_parse_error.rs` / `native.rs`。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    // cargo 跑集成测试时把 [[bin]] 路径放进 CARGO_BIN_EXE_lumen；缺省兜底 release 产物。
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/lumen")
}

fn scratch(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-generics-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t).unwrap();
    t
}

/// 在临时目录写 `case.lm`，用指定子命令（`run` / `build`）拉起 lumen，返回执行结果。
fn run(dir: &PathBuf, src: &str, cmd: &str) -> std::process::Output {
    let path = dir.join("case.lm");
    fs::write(&path, src).unwrap();
    Command::new(lumen_bin())
        .arg(cmd)
        .arg(&path)
        .output()
        .expect("拉起 lumen 二进制失败")
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

// ① 只声明泛型函数、不调用：解释档直接跑通，退出码 0。
#[test]
fn generic_fn_declared_not_called_ok() {
    let dir = scratch("fn-decl");
    let src = "function id<T>(x: T): T\n  return x\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out = run(&dir, src, "run");
    assert!(
        out.status.success(),
        "只声明泛型函数不应报错，实际 stderr:\n{}",
        stderr(&out)
    );
}

// ② 声明泛型结构体、函数形参类型用类型参数 T、不实例化：通过。
#[test]
fn generic_struct_and_param_typaram_ok() {
    let dir = scratch("struct-decl");
    let src = "type Pair<T> = struct a: T, b: T end\n\nfunction wrap<T>(a: T): T\n  return a\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out = run(&dir, src, "run");
    assert!(
        out.status.success(),
        "泛型结构体 + 类型参数形参不应报错，实际 stderr:\n{}",
        stderr(&out)
    );
}

// ③ 调用泛型函数：E3022，退出码非 0，stderr 含「尚未实例化」。
#[test]
fn call_generic_fn_rejected() {
    let dir = scratch("call-fn");
    let src = "function id<T>(x: T): T\n  return x\nend\n\nfunction main(): int\n  local y = id(1);\n  return 0\nend\n";
    let out = run(&dir, src, "build");
    assert!(
        !out.status.success(),
        "调用泛型函数必须非零退出，实际 stdout:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = stderr(&out);
    assert!(err.contains("E3022"), "stderr 缺少 E3022:\n{err}");
    assert!(err.contains("尚未实例化"), "stderr 缺少「尚未实例化」:\n{err}");
}

// ④ 把泛型结构体用作变量类型：E3022，退出码非 0。
#[test]
fn generic_struct_as_var_type_rejected() {
    let dir = scratch("struct-as-type");
    let src = "type Box<T> = struct value: T end\n\nfunction main(): int\n  local b: Box = Box { value = 1 };\n  return 0\nend\n";
    let out = run(&dir, src, "build");
    assert!(
        !out.status.success(),
        "泛型结构体当类型用必须非零退出，实际 stdout:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = stderr(&out);
    assert!(err.contains("E3022"), "stderr 缺少 E3022:\n{err}");
    assert!(err.contains("泛型结构体 Box"), "stderr 缺少结构体名 Box:\n{err}");
    assert!(err.contains("尚未实例化"), "stderr 缺少「尚未实例化」:\n{err}");
}

// ⑤ 空类型参数表 `<>`：解析错 E2001，退出码非 0。
#[test]
fn empty_typarams_rejected() {
    let dir = scratch("empty-typarams");
    let src = "function f<>()\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out = run(&dir, src, "build");
    assert!(!out.status.success(), "`<>` 必须非零退出");
    let err = stderr(&out);
    assert!(err.contains("E2001"), "stderr 缺少 E2001:\n{err}");
}

// ⑥ 类型参数表未闭合（缺 `>`）：解析错 E2001，退出码非 0。
#[test]
fn unclosed_typarams_rejected() {
    let dir = scratch("unclosed-typarams");
    let src = "function f<T(x: int)\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out = run(&dir, src, "build");
    assert!(!out.status.success(), "未闭合类型参数表必须非零退出");
    let err = stderr(&out);
    assert!(err.contains("E2001"), "stderr 缺少 E2001:\n{err}");
}

// ⑦ 泛型结构体字面量（不带类型标注）：也要报 E3022，不能掉进「字段 T 与实际 int 不符」的错文案里。
#[test]
fn generic_struct_literal_rejected() {
    let dir = scratch("struct-lit");
    let src = "type Box<T> = struct value: T end\n\nfunction main(): int\n  local b = Box { value = 1 };\n  return 0\nend\n";
    let out = run(&dir, src, "build");
    assert!(
        !out.status.success(),
        "泛型结构体字面量必须非零退出，实际 stdout:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = stderr(&out);
    assert!(err.contains("E3022"), "stderr 缺少 E3022:\n{err}");
    assert!(err.contains("泛型结构体 Box"), "stderr 缺少结构体名 Box:\n{err}");
    assert!(
        !err.contains("字段 value 类型 T"),
        "落到了字段类型比较的错文案里（应该先拦字面量本身）:\n{err}"
    );
}

// ⑧ 泛型函数体内构造自家泛型结构体（实参也是 T）：以前会静默放行并编出字段类型未定的描述符。
#[test]
fn generic_struct_literal_inside_generic_fn_rejected() {
    let dir = scratch("struct-lit-inner");
    let src = "type Box<T> = struct value: T end\n\nfunction wrap<T>(a: T): T\n  local b = Box { value = a };\n  return a\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out = run(&dir, src, "build");
    assert!(
        !out.status.success(),
        "泛型函数体内构造泛型结构体必须非零退出，实际 stdout:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = stderr(&out);
    assert!(err.contains("E3022"), "stderr 缺少 E3022:\n{err}");
    assert!(err.contains("尚未实例化"), "stderr 缺少「尚未实例化」:\n{err}");
}
