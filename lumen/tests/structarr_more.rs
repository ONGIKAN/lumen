//! 结构体数组回归网补形状（BACKLOG S22，任务 B）。
//!
//! `tests/struct_array.rs` 已锁 8 个形状：元素字段赋值、元素整体重赋值、函数内改
//! 非空实参数组字段、结构体字段里的一层嵌套结构体数组、`for..in` 遍历、push
//! 扩容写回、空字面量起步靠 push 长出（本地变量，不走传参）、Bundle 字段里的
//! 空结构体数组 push 后回读。本文件补旧网没覆盖的剩余形状：
//!
//! ① 传参共享缓冲的**空**结构体数组：空表传给函数，函数内 push，调用方回读
//!    长度与字段（旧网 f3 改的是非空表；e1–e4 只在本地起步，都没走传参路径）；
//! ② 多层嵌套空结构体数组：`Outer[]` 的每个元素自带一个 `Inner[]`，两层都从
//!    空表起步，经外层元素下标推内层 push 后回读（旧网 q.ps / Bundle.ps 只有
//!    一层嵌套）；
//! ③ `--legacy` 关闭紧凑布局后的正确性（不是性能）：legacy 单 TU 不登记 SARR
//!    紧凑槽位、全部退回通用装箱 `T_ARR`（见 `codegen.rs` 中 legacy 分支注释），
//!    这里用 int/string/float 混排字段的结构体数组钉死该装箱路径的往返值正确。
//!
//! 解释档 / 默认 C 后端（多段 fast）/ `--legacy` 单 TU 三档输出逐字节一致；
//! 没有 C 编译器时原生两档跳过（与 `struct_array.rs` 同一约定）。

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

/// ① 传参共享缓冲的空结构体数组。
const PROBE_PARAM_EMPTY: &str = r#"
type Point = struct x: int, y: int end

function seed(ps: Point[]): void
  push(ps, Point { x = 11, y = 22 });
  push(ps, Point { x = 33, y = 44 });
  ps[0].y = 100
end

function main(): int
  local a: Point[] = [];
  seed(a);
  print("m1:", #a, a[0].x, a[0].y, a[1].x, a[1].y);
  push(a, Point { x = 55, y = 66 });
  print("m2:", #a, a[2].x, a[2].y);
  return 0
end
"#;

const WANT_PARAM_EMPTY: &str = "m1:\t2\t11\t100\t33\t44\nm2:\t3\t55\t66\n";

/// ② 多层嵌套空结构体数组：Outer[] 元素各自持有 Inner[]，两层都从空表起步。
const PROBE_NESTED_EMPTY: &str = r#"
type Inner = struct v: int end
type Outer = struct tag: int, inners: Inner[] end

function main(): int
  local o: Outer = Outer { tag = 7, inners = [] };
  push(o.inners, Inner { v = 1 });
  push(o.inners, Inner { v = 2 });
  o.inners[0].v = 10;
  print("n1:", o.tag, #o.inners, o.inners[0].v, o.inners[1].v);

  local os: Outer[] = [];
  push(os, Outer { tag = 1, inners = [] });
  push(os, Outer { tag = 2, inners = [] });
  push(os[0].inners, Inner { v = 21 });
  push(os[1].inners, Inner { v = 22 });
  print("n2:", #os, os[0].tag, os[0].inners[0].v, os[1].tag, os[1].inners[0].v);
  return 0
end
"#;

const WANT_NESTED_EMPTY: &str = "n1:\t7\t2\t10\t2\nn2:\t2\t1\t21\t2\t22\n";

/// ③ legacy 装箱路径：int/string/float 混排字段的结构体数组往返。
const PROBE_LEGACY_BOXED: &str = r#"
type Mix = struct tag: int, name: string, score: float end

function main(): int
  local ms: Mix[] = [];
  push(ms, Mix { tag = 1, name = "a", score = 3.5 });
  push(ms, Mix { tag = 2, name = "b", score = 4.5 });
  ms[0].score = 9.9;
  print("k1:", #ms, ms[0].tag, ms[0].name, ms[0].score, ms[1].name);
  return 0
end
"#;

const WANT_LEGACY_BOXED: &str = "k1:\t2\t1\ta\t9.9\tb\n";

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

fn run_interp(src: &str) -> Result<String, String> {
    let prog = lumen::parse_program(src).map_err(|e| format!("解析失败：{}", e))?;
    lumen::interp::run_capture(&prog, Vec::new())
        .map(|(_code, out)| out)
        .map_err(|e| e.to_string())
}

/// 编译并运行一个 C 后端产物。`fast = true` 走默认 C 后端（多段），`false` 走
/// `--legacy` 单 TU（装箱路径，紧凑 SARR 布局关闭）。返回 (stdout, stderr, 退出码)。
fn run_native(
    src: &str,
    tmp: &Path,
    name: &str,
    fast: bool,
) -> Result<(String, String, i32), String> {
    let cc = find_cc().ok_or_else(|| "找不到 C 编译器（cc/gcc/clang）".to_string())?;
    let prog = lumen::parse_program(src).map_err(|e| format!("解析失败：{}", e))?;
    let c = if fast {
        lumen::codegen::generate_fast(&prog)?
    } else {
        lumen::codegen::generate(&prog)?
    };
    let split = lumen::rt::split_rt();
    fs::write(tmp.join("lm_rt.h"), &split.header).unwrap();
    fs::write(tmp.join("lm_rt.c"), &split.body).unwrap();

    let cfile = tmp.join(format!("{}.c", name));
    let efile = tmp.join(name);
    fs::write(&cfile, &c).unwrap();

    let st = Command::new(&cc)
        .args(["-std=c11", "-O1", "-w", "-pthread"])
        .arg(&cfile)
        .arg(tmp.join("lm_rt.c"))
        .arg("-o")
        .arg(&efile)
        .arg("-lm")
        .arg("-ldl")
        .output()
        .map_err(|e| format!("调用 {} 失败: {}", cc, e))?;
    if !st.status.success() {
        return Err(format!(
            "C 编译失败：\n{}",
            String::from_utf8_lossy(&st.stderr)
        ));
    }
    let out = Command::new(&efile).output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let code = out.status.code().unwrap_or(-1);
    Ok((stdout, stderr, code))
}

#[test]
fn param_empty_sarr_three_modes_agree() {
    let fails = run_case(PROBE_PARAM_EMPTY, WANT_PARAM_EMPTY, "sarr_param_empty");
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}

#[test]
fn nested_empty_sarr_three_modes_agree() {
    let fails = run_case(PROBE_NESTED_EMPTY, WANT_NESTED_EMPTY, "sarr_nested_empty");
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}

#[test]
fn legacy_boxed_mixed_three_modes_agree() {
    let fails = run_case(PROBE_LEGACY_BOXED, WANT_LEGACY_BOXED, "sarr_legacy_boxed");
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}

/// 三档对拍通用逻辑：解释档 / fast（默认多段）/ legacy（单 TU 装箱）。
/// 没有 C 编译器时只跑解释档（与 `struct_array.rs` 同一约定）。
fn run_case(probe: &str, want: &str, name: &str) -> Vec<String> {
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_sarr_more_{}_{}", name, std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let mut fails: Vec<String> = Vec::new();

    let interp = match run_interp(probe) {
        Ok(o) => o,
        Err(e) => {
            fails.push(format!("解释档失败: {}", e));
            String::new()
        }
    };
    if interp != want {
        fails.push(format!(
            "解释档输出不符\n  期望:\n{}\n  实际:\n{}",
            want, interp
        ));
    }

    if cc.is_none() {
        let _ = fs::remove_dir_all(&tmp);
        return fails;
    }

    for (fast, label) in [(true, "fast"), (false, "legacy")] {
        let native = match run_native(probe, &tmp, name, fast) {
            Ok(o) => o,
            Err(e) => {
                fails.push(format!("  [{}]: 编译档失败 {}", label, e));
                continue;
            }
        };
        let (n_stdout, n_stderr, n_code) = native;
        if n_stdout != want {
            fails.push(format!(
                "  [{}]: 输出不符\n  期望:\n{}\n  实际:\n{}",
                label, want, n_stdout
            ));
        }
        if n_code != 0 {
            fails.push(format!(
                "  [{}]: 退出码应为 0，实际 {}（stderr: {}）",
                label, n_code, n_stderr
            ));
        }
        if !n_stderr.is_empty() {
            fails.push(format!("  [{}]: stderr 应为空，实际: {}", label, n_stderr));
        }
    }

    let _ = fs::remove_dir_all(&tmp);
    fails
}
