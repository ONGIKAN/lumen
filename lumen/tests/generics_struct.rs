//! G3 泛型结构体实例化回归测试。
//!
//! 口径（docs/design/generics.md §4.1 / §6 G3 记录）：
//!   - `type Box<T> = struct value: T end` 按实例（`Box<int>` / `Box<string>`）生成结构体
//!     描述符并登记 owned_structs；字面量、标注、字段读写、`T[]` 字段、嵌套实例都可用；
//!   - 解释档（run_capture）、原生快后端（generate_fast）、legacy 装箱后端（generate）
//!     三档输出逐字节一致；
//!   - 未支持的形状编译期明确报错：裸用泛型结构体 E3022、实参个数不符 / 普通结构体带实参
//!     E3025、未知类型实参 E3008、未知字段 E3006、字段类型不符 E3003；
//!   - 实例层报错里的内部 mangle 名（`Box__int` / `add1__string`）替换回用户可见写法。

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn find_cc() -> Option<String> {
    if let Ok(c) = std::env::var("LUMEN_CC") {
        if !c.is_empty() {
            return Some(c);
        }
    }
    for c in ["cc", "gcc", "clang"] {
        if Command::new(c)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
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
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 三档一致性：解释档 / 快后端 / legacy 装箱后端输出必须逐字节相同。
fn three_modes_agree(src: &str) -> Result<(), String> {
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let tmp = std::env::temp_dir().join(format!("lumen-struct-{}-{n}", std::process::id()));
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

// ① int / string 两个实例：字面量构造、标注、字段读写三档一致。
#[test]
fn box_int_string_instances_agree() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b: Box<int> = Box<int>{ value = 7 };
  print("int:", b.value);
  b.value = 9;
  print("upd:", b.value);
  local s: Box<string> = Box<string>{ value = "hi" };
  print("str:", s.value);
  return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ② 嵌套实例 `Box<Box<int>>`：构造并按字段读出内层结构体。
#[test]
fn nested_box_instance() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local n: Box<Box<int>> = Box<Box<int>>{ value = Box<int>{ value = 3 } };
  print("nest:", n.value.value);
  return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ③ `T[]` 字段：Bag<int> / Bag<string> 的 items 可 push、取长度、按下标读写。
#[test]
fn bag_array_field_agree() {
    let src = r#"
type Bag<T> = struct items: T[] end

function main(): int
  local bag: Bag<int> = Bag<int>{ items = [] };
  push(bag.items, 1);
  push(bag.items, 2);
  push(bag.items, 42);
  print("bag:", #bag.items, bag.items[0], bag.items[1], bag.items[2]);
  bag.items[1] = 7;
  print("upd:", bag.items[1]);
  local w: Bag<string> = Bag<string>{ items = [] };
  push(w.items, "aa");
  push(w.items, "bb");
  print("w:", #w.items, w.items[0], w.items[1]);
  return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ④ 结构体实例数组：`Box<int>[]` 字面量 + 下标取字段。
#[test]
fn array_of_instances() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local arr: Box<int>[] = [Box<int>{ value = 1 }, Box<int>{ value = 2 }];
  print("arr:", #arr, arr[0].value, arr[1].value);
  return 0
end
"#;
    three_modes_agree(src).unwrap();
}

// ⑤ 泛型函数穿过泛型结构体：形参 `Box<T>`、返回 `Box<T>`，实例化后字段可读。
#[test]
fn generic_fn_over_struct() {
    let src = r#"
type Box<T> = struct value: T end

function get<T>(b: Box<T>): T
  return b.value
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
    three_modes_agree(src).unwrap();
}

// ⑥ 单态化后：`Box__int` / `Box__string` 描述符登记进实例表，字段类型按实参替换；
// 泛型原型只保留为空字段占位（供实例层把裸用诊断成 E3022），不带类型变量字段。
#[test]
fn instances_registered_and_prototype_dropped() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b: Box<int> = Box<int>{ value = 7 };
  local s: Box<string> = Box<string>{ value = "hi" };
  return 0
end
"#;
    let prog = mono_program(src).unwrap();
    let structs: Vec<(&String, &Vec<lumen::ast::Field>)> = prog
        .items
        .iter()
        .filter_map(|it| match it {
            lumen::ast::Item::Struct(s) => Some((&s.name, &s.fields)),
            _ => None,
        })
        .collect();

    let names: Vec<&String> = structs.iter().map(|(n, _)| *n).collect();
    assert!(names.contains(&&"Box__int".to_string()), "缺少 int 实例：{names:?}");
    assert!(names.contains(&&"Box__string".to_string()), "缺少 string 实例：{names:?}");
    if let Some((_, proto_fields)) = structs.iter().find(|(n, _)| *n == "Box") {
        assert!(proto_fields.is_empty(), "原型占位不得带类型变量字段：{proto_fields:?}");
    }

    let int_fields = structs
        .iter()
        .find(|(n, _)| *n == "Box__int")
        .map(|(_, f)| *f)
        .unwrap();
    assert_eq!(int_fields.len(), 1);
    assert_eq!(int_fields[0].name, "value");
    assert_eq!(int_fields[0].ty, lumen::ast::Type::Int);
}

// ⑦ 裸用泛型结构体（标注不带实参）：E3022。
#[test]
fn bare_struct_annotation_rejected() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b: Box = Box{ value = 1 };
  return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3022"), "缺少 E3022：{err}");
    assert!(err.contains("Box"), "缺少结构体名 Box：{err}");
}

// ⑧ 裸字面量（不带类型实参）：E3022，不掉进字段类型比较文案。
#[test]
fn bare_struct_literal_rejected() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b = Box{ value = 1 };
  return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3022"), "缺少 E3022：{err}");
    assert!(
        !err.contains("字段 value 类型 T"),
        "落到了字段类型比较文案里：{err}"
    );
}

// ⑨ 类型实参个数不符：E3025。
#[test]
fn arity_mismatch_rejected() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b = Box<int, string>{ value = 1 };
  return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3025"), "缺少 E3025：{err}");
}

// ⑩ 普通结构体带类型实参：E3025。
#[test]
fn plain_struct_with_args_rejected() {
    let src = r#"
type Point = struct x: int end

function main(): int
  local p = Point<int>{ x = 1 };
  return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3025"), "缺少 E3025：{err}");
}

// ⑪ 未知类型实参：E3008（不新造码）。
#[test]
fn unknown_arg_type_rejected() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b = Box<Nope>{ value = 1 };
  return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3008"), "缺少 E3008：{err}");
    assert!(err.contains("Nope"), "缺少未知类型名 Nope：{err}");
}

// ⑫ 实例上取未知字段：E3006。
#[test]
fn unknown_field_rejected() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b = Box<int>{ nosuch = 1 };
  return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3006"), "缺少 E3006：{err}");
}

// ⑬ 字段类型不符：E3003。
#[test]
fn field_type_mismatch_rejected() {
    let src = r#"
type Box<T> = struct value: T end

function main(): int
  local b = Box<int>{ value = "x" };
  return 0
end
"#;
    let err = mono_program(src).unwrap_err();
    assert!(err.contains("E3003"), "缺少 E3003：{err}");
}

// ⑭ 实例层报错里的内部 mangle 名替换回用户可见写法（CLI 档）。
// `add1<string>` 算术后继错误，文案不许出现 `add1__string`。
#[test]
fn instance_error_name_human_readable() {
    let dir = std::env::temp_dir().join(format!("lumen-struct-friendly-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let src = r#"
function add1<T>(x: T): int
  return x + 1
end

function main(): int
  local y = add1("a");
  return 0
end
"#;
    let path = dir.join("case.lm");
    fs::write(&path, src).unwrap();
    let out = Command::new(lumen_bin())
        .arg("build")
        .arg(&path)
        .output()
        .expect("拉起 lumen 二进制失败");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!out.status.success(), "类型错误应当非零退出：{stderr}");
    assert!(stderr.contains("add1<string>"), "缺少用户可见写法 add1<string>：{stderr}");
    assert!(
        !stderr.contains("add1__string"),
        "报错里泄漏了内部 mangle 名 add1__string：{stderr}"
    );
}
