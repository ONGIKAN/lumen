//! `T_SARR`（结构体数组）槽位写回归对拍（S14）。
//!
//! 覆盖六种形状：
//! 1. 元素字段赋值 `a[0].x = v`；
//! 2. 元素整体重赋值 `a[i] = Point{...}`；
//! 3. 函数内改实参数组元素字段（数组传参共享缓冲）；
//! 4. 结构体字段里嵌套结构体数组 `q.ps[i].f = v`；
//! 5. `for..in` 遍历结构体数组累加；
//! 6. `push` 扩容后写回原元素。
//!
//! 解释档 / 默认 C 后端（多段）/ `--legacy` 单 TU 三档输出逐字节一致；没有 C 编译器时
//! 原生两档跳过（与 `fs_ok.rs` 同一约定）。

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const PROBE: &str = r#"
type Point = struct x: int, y: int end
type Bundle = struct tag: int, ps: Point[] end

function bump(ps: Point[], idx: int, dx: int): void
  ps[idx].x = ps[idx].x + dx
end

function main(): int
  -- ① 元素字段赋值 a[0].x = v
  local a: Point[] = [Point { x = 1, y = 2 }, Point { x = 3, y = 4 }];
  a[0].x = 7;
  print("f1:", a[0].x, a[0].y, a[1].x, a[1].y);

  -- ② 元素整体重赋值 a[i] = Point{...}
  a[1] = Point { x = 9, y = 8 };
  print("f2:", a[0].x, a[1].x, a[1].y);

  -- ③ 函数内改实参数组元素字段
  bump(a, 0, 100);
  print("f3:", a[0].x, a[1].x);

  -- ④ 结构体字段里嵌套结构体数组 q.ps[i].f = v
  local q: Bundle = Bundle { tag = 5, ps = [Point { x = 11, y = 12 }, Point { x = 13, y = 14 }] };
  q.ps[0].y = 77;
  print("f4:", q.ps[0].x, q.ps[0].y, q.ps[1].y);

  -- ⑤ for..in 遍历结构体数组累加
  local s = 0;
  for p in a do s = s + p.x end;
  print("f5:", s);

  -- ⑥ push 扩容后写回原元素
  push(a, Point { x = 21, y = 22 });
  a[0].x = 30;
  a[2].y = 40;
  print("f6:", #a, a[0].x, a[2].x, a[2].y);
  return 0
end
"#;

const WANT: &str = "f1:\t7\t2\t3\t4\nf2:\t7\t9\t8\nf3:\t107\t9\nf4:\t11\t77\t14\nf5:\t116\nf6:\t3\t30\t21\t40\n";

/// 空字面量起步的收获用例（见下方 `sarr_empty_literal_then_push_three_modes_agree`）。
const PROBE_EMPTY: &str = r#"
type Point = struct x: int, y: int end
type Bundle = struct tag: int, ps: Point[] end

function main(): int
  local a: Point[] = [];
  push(a, Point { x = 1, y = 2 });
  print("e1:", #a, a[0].x, a[0].y);

  push(a, Point { x = 3, y = 4 });
  print("e2:", #a, a[1].x, a[1].y);

  a[0].y = 9;
  print("e3:", a[0].x, a[0].y, a[1].x);

  local b: Point[] = [];
  push(b, Point { x = 5, y = 6 });
  print("e4:", #b, b[0].x);

  local q: Bundle = Bundle { tag = 7, ps = [] };
  push(q.ps, Point { x = 8, y = 9 });
  print("e5:", q.tag, #q.ps, q.ps[0].x, q.ps[0].y);
  return 0
end
"#;

const WANT_EMPTY: &str = "e1:\t1\t1\t2\ne2:\t2\t3\t4\ne3:\t1\t9\t3\ne4:\t1\t5\ne5:\t7\t1\t8\t9\n";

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

/// 编译并运行一个 C 后端产物。`fast = true` 走默认 C 后端（多段），`false` 走 `--legacy` 单 TU。
/// 返回 (stdout, stderr, 退出码)。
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
fn struct_array_writeback_three_modes_agree() {
    let fails = run_case(PROBE, WANT, "sarr");
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}

/// 空字面量 `[]` 起步、靠 `push` 长出结构体数组——v0.8.0 之前 `--legacy` 在这里段错误
/// （legacy 把 `P[]` 声明成通用装箱 `T_ARR`，push 却路由到紧凑 SARR 槽位路径，
/// 在 `T_ARR` 上错解 `u.sa`）。本用例把该形状钉死：`#a`、元素字段、扩容后再写、
/// 以及结构体字段里的空结构体数组都要三档一致。
#[test]
fn sarr_empty_literal_then_push_three_modes_agree() {
    let fails = run_case(PROBE_EMPTY, WANT_EMPTY, "sarr_empty");
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}

/// 三档对拍通用逻辑：解释档 / fast（默认多段）/ legacy（单 TU）。
/// 没有 C 编译器时只跑解释档（与 `fs_ok.rs` 同一约定）。
fn run_case(probe: &str, want: &str, name: &str) -> Vec<String> {
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_sarr_{}_{}", name, std::process::id()));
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
