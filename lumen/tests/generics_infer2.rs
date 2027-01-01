//! G2 泛型实参推断二期回归测试（Wave-20 · P1 / G2-infer-2）。
//!
//! 口径（docs/design/generics.md §4.1 / §6 G2 记录）：
//!   - 字段访问表达式（`b.value`）在 mono 推断阶段能按结构体字段表取回静态类型，
//!     穿过「字段 → 字段」「字段 → 数组下标」混合形状后再传给泛型函数，σ 照样填得出；
//!   - 零参泛型构造器（类型参数只出现在返回位置）：标注局部的注解类型作为期望类型
//!     回填 σ；没有期望类型时仍必须报 E3023，不许把 unknown 猜成 int；
//!   - 四档（解释 / JIT / 快后端 fast / legacy 装箱后端）输出与退出码逐档一致，
//!     `lumen check` 与 build / run 口径一致，不再 check 过而 build 炸；
//!   - 负向用例断言错误码（E3023）与文案（类型参数名 T），不只看非零退出。
//!
//! 管线说明与 generics_infer.rs 一致：正向用例走 解析 → mono → 实例层补查
//! （`lumen run` 兜底口径）；负向用例走完整 解析 → 原型层检查 → mono → 实例层补查。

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
    let dir = std::env::temp_dir().join(format!("lumen-infer2-{}-{tag}", std::process::id()));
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
    // main 的返回值经 ExitCode 透出（如返回字段值 5 / 0），不是编译 / 运行失败；
    // 只有 stderr 带错误码或退出码为 1（类型错误 / panic 兜底）才算失败。
    let fatal = code == 1 || stderr.contains("error[E30") || stderr.contains("runtime error");
    if fatal {
        return Err(format!("CLI run 失败（rc={code}）：{stderr}"));
    }
    Ok((code, String::from_utf8_lossy(&out.stdout).to_string()))
}

/// 子进程跑 `lumen check`，断言类型检查通过；返回 stderr 供失败文案比对。
fn cli_check(src: &str, tag: &str) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("lumen-infer2-check-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.lm");
    fs::write(&file, src).unwrap();
    let out = Command::new(lumen_bin())
        .arg("check")
        .arg(&file)
        .output()
        .expect("启动 lumen 失败");
    let code = out.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    if code != 0 || stderr.contains("error[E30") {
        return Err(format!("CLI check 失败（rc={code}）：{stderr}{stdout}"));
    }
    Ok(())
}

/// 只跑原型层 `lumen check`（解析 → 检查器，不进 mono），返回错误列表；
/// 用于断言 check 档的退出口径（错误码 + 文案）与 run/build 一致。
fn check_src(src: &str) -> Vec<lumen::checker::CkError> {
    let prog = lumen::parse_program(src).expect("夹具应能解析");
    lumen::checker::check(&prog)
}

/// 四档一致性：解释 / JIT(CLI run) / fast / legacy 的退出码与 stdout 必须逐档相同。
fn four_modes_agree(src: &str) -> Result<(i32, String), String> {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp = std::env::temp_dir().join(format!("lumen-infer2-c-{}-{n}", std::process::id()));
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

// ① 探针 A：结构体局部取出字段再传给泛型恒等函数，四路（run / fast / legacy / check）
//    一致输出 5。基线 v0.22.0 这里 mono 把 `b.value` 推断成 unknown，报 E3023，
//    而 `lumen check` 误报 ok（check 与 build 分裂）。
#[test]
fn probe_a_field_arg_four_modes() {
    let src = r#"
type Box<T> = struct value: T end

function get<T>(x: T): T
  return x
end

function main(): int
  local b = Box<int>{value = 5};
  print(get(b.value));
  return 0
end
"#;
    cli_check(src, "probe-a").expect("lumen check 应通过");
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("5"), "缺少字段值 5：{out:?}");
}

// ② 混合形状一：`Box<Box<int>>` 取内层结构体字段，再把内层字段传给泛型函数，四档一致。
#[test]
fn nested_box_inner_field() {
    let src = r#"
type Box<T> = struct value: T end

function id<T>(x: T): T
  return x
end

function main(): int
  local b = Box<Box<int>>{value = Box<int>{value = 9}};
  local inner = b.value;
  local z = id(inner.value);
  print(to_string(z));
  return 0
end
"#;
    cli_check(src, "nested-box").expect("lumen check 应通过");
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("9"), "缺少内层字段值 9：{out:?}");
}

// ③ 混合形状二：结构体字段里的数组元素下标取出后传给泛型函数，四档一致。
#[test]
fn struct_field_array_element() {
    let src = r#"
type Bag<T> = struct items: T[] end

function id<T>(x: T): T
  return x
end

function main(): int
  local bag = Bag<int>{items = [4, 6, 8]};
  local v = id(bag.items[1]);
  print(to_string(v));
  return 0
end
"#;
    cli_check(src, "field-array").expect("lumen check 应通过");
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("6"), "缺少数组元素 6：{out:?}");
}

// ④ 探针 B：零参泛型构造器，标注局部 `Stack<int>` 作为期望类型回填 σ，四路一致输出 0。
#[test]
fn probe_b_zero_param_ctor_annotated() {
    let src = r#"
type Stack<T> = struct items: T[], top: int end

function st_new<T>(): Stack<T>
  local items: T[] = [];
  return Stack<T>{items = items, top = 0}
end

function main(): int
  local s: Stack<int> = st_new();
  print(to_string(s.top));
  return 0
end
"#;
    cli_check(src, "probe-b").expect("lumen check 应通过");
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("0"), "缺少栈顶 0：{out:?}");
}

// ⑤ 负向：没有期望类型时 `local s = st_new()` 仍必须报 E3023（类型参数 T 只出现在返回
//    位置，实参给不出、期望类型也给不出）；断言错误码与类型参数名文案，不只看非零退出。
#[test]
fn negative_zero_param_ctor_no_annotation_e3023() {
    let src = r#"
type Stack<T> = struct items: T[], top: int end

function st_new<T>(): Stack<T>
  local items: T[] = [];
  return Stack<T>{items = items, top = 0}
end

function main(): int
  local s = st_new();
  print(to_string(s.top));
  return 0
end
"#;
    let err = mono_program_full(src).unwrap_err();
    assert!(err.contains("E3023"), "缺少 E3023 错误码：{err}");
    assert!(err.contains("T"), "文案缺少类型参数名 T：{err}");
    assert!(
        err.contains("无法从实参推断"),
        "文案缺少「无法从实参推断」：{err}"
    );
}

// ⑤-a 情形 (a)：返回位置类型参数的原型**从未被调用**——check 声明层拦 E3023，
//    错误码 + 类型参数名 + 文案片段都断言。
#[test]
fn case_a_unused_return_only_proto_rejected() {
    let src = r#"
function make<T>(): T
  return 1
end

function main(): int
  return 0
end
"#;
    let errs = check_src(src);
    let e3023: Vec<_> = errs.iter().filter(|e| e.code == "E3023").collect();
    assert!(!e3023.is_empty(), "缺少 E3023：{errs:?}");
    let msg = e3023[0].msg.as_str();
    assert!(msg.contains("T"), "文案缺少类型参数名 T：{msg}");
    assert!(msg.contains("无法从实参推断"), "文案缺少「无法从实参推断」：{msg}");
}

// ⑤-b 情形 (b)：被调用且有期望类型（标注局部 `Stack<int>`）——check 必须放行，零错误。
#[test]
fn case_b_called_with_expected_ok() {
    let src = r#"
type Stack<T> = struct items: T[], top: int end

function st_new<T>(): Stack<T>
  local items: T[] = [];
  return Stack<T>{items = items, top = 0}
end

function main(): int
  local s: Stack<int> = st_new();
  return s.top
end
"#;
    let errs = check_src(src);
    assert!(errs.is_empty(), "带期望类型应 check 通过：{errs:?}");
}

// ⑤-c 情形 (c)：被调用了，但**没有期望类型**且实参也推不出——check 档必须与
//    run/build 同口径报 E3023（不许 check 绿 / build 红分裂）；断言退出口径由
//    check_src 非空 + 错误码 + 文案片段锁定。
#[test]
fn case_c_called_no_expected_rejected() {
    let src = r#"
type Stack<T> = struct items: T[], top: int end

function st_new<T>(): Stack<T>
  local items: T[] = [];
  return Stack<T>{items = items, top = 0}
end

function main(): int
  local s = st_new();
  return s.top
end
"#;
    let errs = check_src(src);
    let e3023: Vec<_> = errs.iter().filter(|e| e.code == "E3023").collect();
    assert!(!e3023.is_empty(), "情形 (c) check 应报 E3023：{errs:?}");
    let msg = e3023[0].msg.as_str();
    assert!(msg.contains("T"), "文案缺少类型参数名 T：{msg}");
    assert!(msg.contains("无法从实参推断"), "文案缺少「无法从实参推断」：{msg}");
}

// ⑥ 期望类型回填正确性：标成 `Stack<string>` 时期望类型把 T 回填成 string，
//    实例名必须带 string，不得被猜成 int。
#[test]
fn expected_type_backfills_string_instance() {
    let src = r#"
type Stack<T> = struct items: T[], top: int end

function st_new<T>(): Stack<T>
  local items: T[] = [];
  return Stack<T>{items = items, top = 0}
end

function main(): int
  local s: Stack<string> = st_new();
  print(to_string(s.top));
  return 0
end
"#;
    // 期望类型 Stack<string> 回填 σ T=string 后，实例体内 `local items: T[] = []`
    // 与 string 元素不冲突（空数组），本形状通过；断言实例签名按 string 实例化，
    // 不得把 T 猜成 int。
    let prog = mono_program_full(src).expect("Stack<string> 期望类型应对齐成功");
    let inst: Vec<&String> = prog
        .items
        .iter()
        .filter_map(|it| match it {
            lumen::ast::Item::Func(f) if f.name.starts_with("st_new__") => Some(&f.name),
            _ => None,
        })
        .collect();
    assert_eq!(inst.len(), 1, "应只落一个 st_new 实例：{inst:?}");
    assert!(
        inst[0].contains("string"),
        "实例签名应按期望类型 string 实例化，实际：{}",
        inst[0]
    );
}

// ⑦ 复核 P1-D1（Wave-20 合并态补丁）：**普通（非泛型）结构体**的字段访问也必须能推断出静态
//    类型。基线补丁把 `struct_fields` 表填了却在构造器里传了空表，只有 `Box<T>` 这类泛型实例
//    走 `struct_instances` 分支能通，普通结构体的字段推断恒为 unknown（`check` 绿 / `run` 红）。
#[test]
fn probe_c_ordinary_struct_field_arg() {
    let src = r#"
type Outer = struct inner: int end

function id<T>(x: T): T
  return x
end

function main(): int
  local o = Outer{ inner = 3 };
  print(to_string(id(o.inner)));
  return 0
end
"#;
    cli_check(src, "ordinary-field").expect("lumen check 应通过");
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("3"), "缺少普通结构体字段值 3：{out:?}");
}

// ⑧ 复核 P1-D2（Wave-20 合并态补丁）：`return` 表达式也带期望类型（= 本函数返回类型），
//    `function f(): Stack<int> return mk() end` 不再 check 绿 / run 红的残留分裂。
#[test]
fn probe_d_return_position_expected() {
    let src = r#"
type Stack<T> = struct items: T[], top: int end

function mk<T>(): Stack<T>
  local items: T[] = [];
  return Stack<T>{items = items, top = 7}
end

function f(): Stack<int>
  return mk()
end

function main(): int
  local s = f();
  print(to_string(s.top));
  return 0
end
"#;
    cli_check(src, "return-want").expect("lumen check 应通过");
    let (code, out) = four_modes_agree(src).unwrap();
    assert_eq!(code, 0);
    assert!(out.contains("7"), "缺少栈顶 7：{out:?}");
}
