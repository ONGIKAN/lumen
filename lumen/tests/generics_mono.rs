//! G2 泛型函数单态化（monomorphization）回归测试。
//!
//! 口径（docs/design/generics.md §4.1 / §6 G2 记录）：
//!   - 泛型函数按调用点实参类型克隆成具体实例，mangle 名 `{proto}__{类型签名}`；
//!   - 解释档（run_capture）、原生快后端（generate_fast）、legacy 装箱后端（generate）
//!     三档输出逐字节一致；
//!   - 推不出实参类型 / 显式类型实参 / 实例内类型错误 / 实例化超限，都在编译期报错；
//!   - 泛型结构体仍按 G1 报 E3022（G3 才做）。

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

/// 跑完整管线：解析 → 原型层检查 → 单态化 → 实例层补查。
/// 成功返回单态化后的程序；失败返回错误文案（含错误码）。
fn mono_program(src: &str) -> Result<lumen::Program, String> {
    let prog = lumen::parse_program(src).map_err(|e| e.to_string())?;
    let first = lumen::checker::check(&prog);
    if !first.is_empty() {
        return Err(first
            .iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; "));
    }
    let (m, _) = lumen::mono::monomorphize(&prog).map_err(|es| {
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

fn interp_out(prog: &lumen::Program) -> Result<String, String> {
    lumen::interp::run_capture(prog, Vec::new())
        .map(|(_, out)| out)
        .map_err(|e| e.to_string())
}

/// 把一段 C 源码编成可执行文件并跑起来，返回 stdout。
fn c_run(src: &str, tag: &str, tmp: &PathBuf) -> Result<String, String> {
    let cc = find_cc().ok_or_else(|| "找不到 C 编译器".to_string())?;
    let split = lumen::rt::split_rt();
    fs::write(tmp.join("lm_rt.h"), &split.header).unwrap();
    fs::write(tmp.join("lm_rt.c"), &split.body).unwrap();
    let cfile = tmp.join(format!("{}.c", tag));
    let efile = tmp.join(tag);
    fs::write(&cfile, src).unwrap();
    let st = Command::new(&cc)
        .args(["-std=c11", "-O1", "-w"])
        .arg(&cfile)
        .arg(tmp.join("lm_rt.c"))
        .arg("-o")
        .arg(&efile)
        .arg("-lm")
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
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 三档一致性：解释档 / 快后端 / legacy 装箱后端输出必须逐字节相同。
fn three_modes_agree(src: &str) -> Result<(), String> {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp = std::env::temp_dir().join(format!("lumen-mono-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let prog = mono_program(src)?;
    let interp = interp_out(&prog)?;

    let fast = lumen::codegen::generate_fast(&prog).map_err(|e| format!("快后端：{e}"))?;
    let fast_out = c_run(&fast, "fast", &tmp)?;

    let legacy = lumen::codegen::generate(&prog).map_err(|e| format!("legacy：{e}"))?;
    let legacy_out = c_run(&legacy, "legacy", &tmp)?;

    if interp != fast_out || interp != legacy_out {
        return Err(format!(
            "三档不一致：\n解释档:\n{interp}\n快后端:\n{fast_out}\nlegacy:\n{legacy_out}"
        ));
    }
    Ok(())
}

// ① 单类型参数恒等函数：int / float / string / bool 各出一个实例，三档一致。
#[test]
fn id_four_instances_agree() {
    let src = r#"
function id<T>(x: T): T
    return x
end

function main(): int
    print(id(7));
    print(id(2.5));
    print(id("s"));
    print(id(true));
    return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ② 同一程序两种类型调用：实例名 mangle 稳定，且两个实例各自正确。
#[test]
fn two_instances_mangled_names() {
    let src = r#"
function id<T>(x: T): T
    return x
end

function main(): int
    local a = id(7);
    local b = id("s");
    print(a);
    print(b);
    return 0
end
"#;
    let prog = mono_program(src).unwrap();
    let names: Vec<String> = prog
        .items
        .iter()
        .filter_map(|it| match it {
            lumen::ast::Item::Func(f) => Some(f.name.clone()),
            _ => None,
        })
        .collect();
    assert!(names.contains(&"id__int".to_string()), "缺少 int 实例：{names:?}");
    assert!(names.contains(&"id__string".to_string()), "缺少 string 实例：{names:?}");
    let out = interp_out(&prog).unwrap();
    assert_eq!(out, "7\ns\n");
}

// ③ 多类型参数：pick<T, U>(a: T, b: U): T，两种类型实参都能实例化。
#[test]
fn two_type_params_pick() {
    let src = r#"
function pick<T, U>(a: T, b: U): T
    return a
end

function main(): int
    print(pick(1, "x"));
    print(pick("y", 2));
    print(pick(1.5, true));
    return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ④ T[] 形参：head<T>(xs: T[]) 对 int[] / string[] 分别落地。
#[test]
fn array_param_head() {
    let src = r#"
function head<T>(xs: T[]): T
    return xs[0]
end

function main(): int
    print(head([1, 2, 3]));
    print(head(["a", "b"]));
    return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ⑤ 泛型调泛型：twice<T>(x) 内部 id(id(x))，两层实例化都落地。
#[test]
fn generic_calls_generic() {
    let src = r#"
function id<T>(x: T): T
    return x
end

function twice<T>(x: T): T
    return id(id(x))
end

function main(): int
    print(twice(42));
    print(twice("z"));
    return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ⑥ 泛型返回 T[]：pair<T>(a, b): T[] 把同类型两个值包成数组。
#[test]
fn generic_returns_array() {
    let src = r#"
function pair<T>(a: T, b: T): T[]
    return [a, b]
end

function main(): int
    local p = pair(1, 2);
    print(p[0]);
    print(p[1]);
    local q = pair("x", "y");
    print(q[1]);
    return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ⑦ 泛型透传给普通函数：实例化后普通辅助函数正常参与。
#[test]
fn generic_delegates_to_plain_fn() {
    let src = r#"
function inc(x: int): int
    return x + 1
end

function wrap<T>(x: T): int
    return inc(1)
end

function main(): int
    print(wrap(7));
    print(wrap("s"));
    return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ⑧ 类型参数只出现在返回位置：编译期 E3023，推不出来。
#[test]
fn only_return_position_rejected() {
    let src = r#"
function make<T>(): T
    return 1
end

function main(): int
    print(make());
    return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3023"), "缺少 E3023：{err}");
    assert!(err.contains("T"), "缺少类型参数名 T：{err}");
}

// ⑨ 显式类型实参 `id<int>(7)`：G2 不做，明确报 E3024，不许静默当成比较表达式。
#[test]
fn explicit_type_args_rejected() {
    let src = r#"
function id<T>(x: T): T
    return x
end

function main(): int
    print(id<int>(7));
    return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3024"), "缺少 E3024：{err}");
}

// ⑩ 实例内类型错误：add1<string> 必须报错；add1<int> 必须通过。
#[test]
fn instance_body_type_error() {
    let bad = r#"
function add1<T>(x: T): T
    return x + 1
end

function main(): int
    print(add1("s"));
    return 0
end
"#;
    let err = mono_program(bad).unwrap_err();
    assert!(err.contains("E3003"), "缺少 E3003：{err}");
    assert!(err.contains("string"), "缺少实参类型 string：{err}");

    let ok = r#"
function add1<T>(x: T): T
    return x + 1
end

function main(): int
    print(add1(1));
    return 0
end
"#;
    three_modes_agree(ok).unwrap();
}

// ⑪ 实例化深度超限：类型逐层套数组的递归泛型，深度 64 编译期报错。
#[test]
fn instantiation_depth_limit() {
    let src = r#"
function f<T>(x: T): int
    return f([x])
end

function main(): int
    return f(1)
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3023"), "缺少 E3023：{err}");
    assert!(err.contains("深度超过上限"), "缺少深度超限文案：{err}");
}

// ⑫ 回归：泛型结构体当类型用仍报 E3022（G3 才做结构体实例化）。
#[test]
fn generic_struct_still_e3022() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
    local b: Box = Box { value = 1 };
    return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3022"), "缺少 E3022：{err}");
}

// ⑬ 两个实参要求同一类型参数却传了不一致类型：编译期 E3023 冲突。
#[test]
fn inconsistent_type_args_rejected() {
    let src = r#"
function pair2<T>(a: T, b: T): T
    return a
end

function main(): int
    print(pair2(1, "s"));
    return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3023"), "缺少 E3023：{err}");
}
