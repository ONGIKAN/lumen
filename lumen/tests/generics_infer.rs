//! G2 推断缺口收口回归测试（Wave-19 · P1）。
//!
//! 口径（docs/design/generics.md §4.1 / §6 G2 记录）：
//!   - 负字面量 / 负表达式在 mono 推断阶段有静态数值类型（int / float），同一泛型函数
//!     先传正整数、再传负字面量必须共用同一实例，不得推出两个签名撞 mangle 名报 E3023；
//!   - 泛型结构体字面量直传泛型函数：`Box<int>{…}` 经 mono 改写成实例字面量后，推断
//!     类型是普通具名实例（`Box__int`），不再被当成泛型原型查表而误报 E3025；
//!   - 未标注局部按初始化表达式推断类型并进入 mono 自身 env，结构体字面量 / 泛型调用
//!     返回值都能作为后续泛型调用的实参类型；
//!   - 四档（解释 / JIT / 快后端 fast / legacy 装箱后端）输出与退出码逐档一致；
//!   - 闸门口径不变：实参推不出静态类型仍 E3023、类型实参个数不符仍 E3025、
//!     裸用泛型结构体仍 E3022。
//!
//! 说明：按 G2 既定口径（generics.md §6「解释执行兜底路径沿用 G2 口径：原型层类型错误
//! 不在解释前强制中止」），泛型调用点在原型层只宽松过实参表达式本身；实例化后的具体
//! 类型由单态化产物上的第二遍检查兜底。本文件正向用例的管线为 解析 → mono → 实例层补查，
//! 与 `lumen run` 兜底口径一致；负向用例走完整 解析 → 原型层检查 → mono → 实例层补查。

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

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

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/lumen")
}

/// 完整管线：解析 → 原型层检查 → 单态化 → 实例层补查（负向用例 / 原型层干净的正向用例）。
fn mono_program_full(src: &str) -> Result<lumen::Program, String> {
    let prog = lumen::parse_program(src).map_err(|e| e.to_string())?;
    let first = lumen::checker::check(&prog);
    if !first.is_empty() {
        return Err(first
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; "));
    }
    let (m, _, _) = lumen::mono::monomorphize_with_map(&prog).map_err(|es| {
        es.iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let errs = lumen::checker::check(&m);
    if !errs.is_empty() {
        return Err(errs
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; "));
    }
    Ok(m)
}

/// `lumen run` 兜底口径管线：解析 → 单态化 → 实例层补查（原型层不强制中止）。
fn mono_program_run(src: &str) -> Result<lumen::Program, String> {
    let prog = lumen::parse_program(src).map_err(|e| e.to_string())?;
    let (m, _, _) = lumen::mono::monomorphize_with_map(&prog).map_err(|es| {
        es.iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let errs = lumen::checker::check(&m);
    if !errs.is_empty() {
        return Err(errs
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; "));
    }
    Ok(m)
}

fn interp_run(prog: &lumen::Program) -> Result<(i32, String), String> {
    lumen::interp::run_capture(prog, Vec::new())
        .map(|(code, out)| (code, out))
        .map_err(|e| e.to_string())
}

/// 把一段 C 源码编成可执行文件并跑起来，返回 (退出码, stdout)。
fn c_run(src: &str, tag: &str, tmp: &PathBuf) -> Result<(i32, String), String> {
    let cc = find_cc().ok_or_else(|| "找不到 C 编译器".to_string())?;
    let split = lumen::rt::split_rt();
    fs::write(tmp.join("lm_rt.h"), &split.header).unwrap();
    fs::write(tmp.join("lm_rt.c"), &split.body).unwrap();
    let cfile = tmp.join(format!("{}.c", tag));
    let efile = tmp.join(tag);
    fs::write(&cfile, src).unwrap();
    let st = Command::new(&cc)
        .args(["-std=c11", "-O1", "-w", "-pthread"])
        .arg(&cfile)
        .arg(tmp.join("lm_rt.c"))
        .arg("-o")
        .arg(&efile)
        .arg("-lm")
        .arg("-ldl")
        .output();
    match st {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            return Err(format!(
                "C 编译失败：\n{}",
                String::from_utf8_lossy(&o.stderr)
            ));
        }
        Err(e) => return Err(format!("调用 {cc} 失败：{e}")),
    }
    let out = Command::new(&efile).output().unwrap();
    let code = out.status.code().unwrap_or(-1);
    Ok((code, String::from_utf8_lossy(&out.stdout).to_string()))
}

/// 子进程跑 `lumen run`（JIT 档在内），返回 (退出码, stdout)。
fn cli_run(src: &str, tag: &str) -> Result<(i32, String), String> {
    let dir = std::env::temp_dir().join(format!("lumen-infer-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.lm");
    fs::write(&file, src).unwrap();
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(&file)
        .output()
        .expect("启动 lumen 失败");
    let code = out.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&out.stderr);
    // main 的返回值经 ExitCode 透出（如返回字段值 5 / 7），不是编译 / 运行失败；
    // 只有 stderr 带错误码或退出码为 1（类型错误 / panic 兜底）才算失败。
    let fatal = code == 1 || stderr.contains("error[E30") || stderr.contains("runtime error");
    if fatal {
        return Err(format!("CLI run 失败（rc={code}）：{stderr}"));
    }
    Ok((code, String::from_utf8_lossy(&out.stdout).to_string()))
}

/// 四档一致性：解释 / JIT(CLI run) / fast / legacy 的退出码与 stdout 必须逐档相同。
fn four_modes_agree(src: &str) -> Result<(i32, String), String> {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp = std::env::temp_dir().join(format!("lumen-infer-c-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let prog = mono_program_run(src)?;
    let (interp_code, interp_out) = interp_run(&prog)?;

    let (jit_code, jit_out) = cli_run(src, &format!("jit-{n}"))?;

    let fast = lumen::codegen::generate_fast(&prog).map_err(|e| format!("快后端：{e}"))?;
    let fast_out = c_run(&fast, "fast", &tmp)?;

    let legacy = lumen::codegen::generate(&prog).map_err(|e| format!("legacy：{e}"))?;
    let legacy_out = c_run(&legacy, "legacy", &tmp)?;

    let modes = [
        ("解释", (interp_code, interp_out.clone())),
        ("JIT", (jit_code, jit_out)),
        ("fast", fast_out),
        ("legacy", legacy_out),
    ];
    for (name, (code, out)) in &modes {
        if *code != interp_code || *out != interp_out {
            return Err(format!(
                "四档不一致：\n解释: rc={interp_code} out={interp_out:?}\n{name}: rc={code} out={out:?}"
            ));
        }
    }
    Ok((interp_code, interp_out))
}

// ① 负字面量直传泛型函数：正整数 / 负字面量两次调用共用同一实例，输出 `3 0`。
#[test]
fn neg_literal_shares_instance() {
    let src = r#"
function take<T>(xs: T[], n: int): T[]
  local k = n;
  if k < 0 then k = 0 end;
  local out: T[] = [];
  local i = 0;
  while i < k do
    if i < #xs then push(out, xs[i]) end;
    i = i + 1
  end;
  return out
end

function main(): int
  local xs: int[] = [5,3,9];
  local a = take(xs, 3);
  local b = take(xs, -2);
  print(to_string(#a), to_string(#b));
  return 0
end
"#;
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("3"), "缺少首元素长度 3：{out:?}");
    assert!(out.contains("0"), "缺少次元素长度 0：{out:?}");
}

// ② 泛型结构体字面量直传泛型函数：返回实例值，退出码 5（= 读出的 value）。
#[test]
fn struct_literal_direct_arg() {
    let src = r#"
type Box<T> = struct value: T end

function get<T>(b: T): T
  return b
end

function main(): int
  local x = get(Box<int> { value = 5 });
  return x.value
end
"#;
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 5, "退出码应为实例字段值 5：{out:?}");
    assert!(out.is_empty());
}

// ③ 未标注局部接住结构体字面量，再传给泛型函数：env 按初始化表达式推断类型，退出码 7。
#[test]
fn unannotated_local_struct_arg() {
    let src = r#"
type Box<T> = struct value: T end

function get<T>(b: T): T
  return b
end

function main(): int
  local b = Box<int> { value = 7 };
  local y = get(b);
  return y.value
end
"#;
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 7, "退出码应为实例字段值 7：{out:?}");
    assert!(out.is_empty());
}

// ④ 负浮点字面量推断为 float：泛型恒等函数拿到 -1.5，四档一致。
#[test]
fn neg_float_literal_inferred() {
    let src = r#"
function id<T>(x: T): T
  return x
end

function main(): int
  local y = id(-1.5);
  print(y);
  return 0
end
"#;
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(!out.trim().is_empty(), "float 结果不应为空：{out:?}");
}

// ⑤ 正 / 负 int 两次调用只落一个 int 实例（不撞 mangle、不出第二个签名）。
#[test]
fn pos_neg_int_single_instance() {
    let src = r#"
function id<T>(x: T): T
  return x
end

function main(): int
  local a = id(3);
  local b = id(-2);
  print(to_string(a), to_string(b));
  return 0
end
"#;
    let prog = mono_program_run(src).unwrap();
    let int_instances: Vec<&String> = prog
        .items
        .iter()
        .filter_map(|it| match it {
            lumen::ast::Item::Func(f) if f.name.starts_with("id__") => Some(&f.name),
            _ => None,
        })
        .collect();
    assert_eq!(
        int_instances.len(),
        1,
        "正负 int 应共用同一实例，实际：{int_instances:?}"
    );
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("3"), "缺少 3：{out:?}");
    assert!(out.contains("-2"), "缺少 -2：{out:?}");
}

// ⑥ 泛型函数穿过泛型结构体：标注局部 + 字面量构造 + 字段读出，四档一致（既有 G3 形状回归）。
#[test]
fn generic_fn_over_struct_agree() {
    let src = r#"
type Box<T> = struct value: T end

function get<T>(b: T): T
  return b
end

function wrap<T>(v: T): Box<T>
  return Box<T>{ value = v }
end

function main(): int
  local b = wrap(9);
  print("wrap:", get(b));
  local c = wrap("zz");
  print("wrap2:", get(c));
  return 0
end
"#;
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("9"), "缺少 wrap 结果 9：{out:?}");
    assert!(out.contains("zz"), "缺少 wrap2 结果 zz：{out:?}");
}

// ⑦ 负向：形参位置确实推不出静态类型（算术二元表达式结果在 mono 推断里仍是 unknown），
//    仍报 E3023，不许把 unknown 默认成 int 蒙混。
//    注：Wave-20 起结构体字段访问已经能推断静态类型，原「字段访问 unknown」形状已转正，
//    挪到 generics_infer2.rs 做正向回归；这里换成二元算术表达式这条仍推不出的形状。
#[test]
fn unknown_arg_still_e3023() {
    let src = r#"
type Box<T> = struct value: T end

function id<T>(x: T): T
  return x
end

function main(): int
  local b: Box<int> = Box<int>{ value = 5 };
  local z = id(b.value + 1);
  return 0
end
"#;
    let err = mono_program_full(src).unwrap_err();
    assert!(err.contains("E3023"), "缺少 E3023：{err}");
}

// ⑧ 负向：裸用泛型结构体（标注不带实参）仍 E3022。
#[test]
fn bare_struct_annotation_still_e3022() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b: Box = Box{ value = 1 };
  return 0
end
"#;
    let err = mono_program_full(src).unwrap_err();
    assert!(err.contains("E3022"), "缺少 E3022：{err}");
}

// ⑨ 负向：类型实参个数不符仍 E3025。
#[test]
fn arity_mismatch_still_e3025() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b = Box<int, string>{ value = 1 };
  return 0
end
"#;
    let err = mono_program_full(src).unwrap_err();
    assert!(err.contains("E3025"), "缺少 E3025：{err}");
}
