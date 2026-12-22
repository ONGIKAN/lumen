//! 标准库第四批（`std/sort.lm` / `std/test.lm`）双档对拍与边界断言。
//!
//! - `sort_demo`：固定种子生成 1000 个随机整数，与独立拷打的插入排序参照实现逐元素比对；
//!   另跑空数组 / 单元素 / 已排序 / 逆序四类边界，以及二分查找命中（首元素 / 中间元素）与未命中
//!   （含空数组）；浮点 / 字符串排序各做一次非降序自检。解释档（`run_capture`）与 C 后端
//!   （`generate_fast` + `cc`）输出逐字节一致。
//! - `test_demo`：三条通过断言 + 两条失败断言，校验失败差异（期望 vs 实际）打印与计数；
//!   汇总行为 `PASS 3 / FAIL 2`，main 返回失败数 2。`test_pass_only` 全通过，汇总
//!   `PASS 3 / FAIL 0`，输出不含 `FAIL:`。
//! - `test_exit_demo`：调用 `test_exit()` 按失败数退出；解释档内 `exit` 内建为硬退出，
//!   会直接终止测试进程，因此该用例只在 C 后端子进程里跑，断言退出码 1。
//!
//! 没有 C 编译器时原生档跳过（环境缺工具不算失败），与 `native.rs` 同一约定。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// `std/test.lm` 的计数载体是**进程环境变量**，而解释档是**进程内**调用。
/// cargo 默认并行跑同一测试二进制里的多个测试（同进程多线程），两个用例同时读写
/// `LUMEN_TEST_PASS/FAIL` 会互相串计数——v0.13.0 合并后第一次全量 `cargo test` 就撞上了
/// （单独跑 `--test stdlib4` 4/4 通过，全量跑 `stdlib4_test_demo_two_modes` 退出码不是 2）。
/// 修法：凡是要碰这两个键的用例，先拿这把进程内互斥锁，串行执行。
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 拿锁；被 poison 也照常继续（本文件里没有会让断言中途 panic 的临界区）。
fn env_guard() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn std_dir() -> PathBuf {
    root().join("std")
}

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

/// 载入示例（展开 import、解析模块私有改名），并跑类型检查；有错直接失败。
fn load_checked(path: &Path) -> Result<lumen::ast::Program, String> {
    let prog = lumen::loader::load_with_deps(&[path.to_string_lossy().to_string()], &[std_dir()])?;
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        return Err(format!("类型检查失败：\n{}", msgs.join("\n")));
    }
    Ok(prog)
}

fn run_interp(prog: &lumen::ast::Program) -> Result<(i32, String), String> {
    // 清掉测试计数环境变量，避免同一进程内跨用例串计数。
    std::env::remove_var("LUMEN_TEST_PASS");
    std::env::remove_var("LUMEN_TEST_FAIL");
    lumen::interp::run_capture(prog, Vec::new())
        .map(|(code, out)| (code, out))
        .map_err(|e| e.to_string())
}

fn run_native(
    prog: &lumen::ast::Program,
    tmp: &Path,
    name: &str,
) -> Result<(i32, String), String> {
    // 清掉测试计数环境变量：原生子进程会继承测试进程环境，避免上一档残留串计数。
    std::env::remove_var("LUMEN_TEST_PASS");
    std::env::remove_var("LUMEN_TEST_FAIL");
    let cc = find_cc().ok_or_else(|| "找不到 C 编译器（cc/gcc/clang）".to_string())?;
    let c = lumen::codegen::generate_fast(prog)?;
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
    let code = out.status.code().unwrap_or(-1);
    Ok((code, String::from_utf8_lossy(&out.stdout).to_string()))
}

const SORT_DEMO_LM: &str = r#"
import "sort.lm"
import "rand.lm"

function reference_insertion(b: int[], n: int): void
  local i = 1;
  while i < n do
    local j = i;
    while j > 0 and b[j - 1] > b[j] do
      local t = b[j - 1];
      b[j - 1] = b[j];
      b[j] = t;
      j = j - 1
    end;
    i = i + 1
  end
end

function random_match(): bool
  local a: int[] = [];
  local ref: int[] = [];
  local r = rd_seed(20261222);
  local i = 0;
  while i < 1000 do
    r = rd_next(r);
    local v = rd_below(r, 100000);
    push(a, v);
    push(ref, v);
    i = i + 1
  end;
  reference_insertion(ref, 1000);
  sort_int(a);
  local k = 0;
  local ok = true;
  while k < 1000 do
    if a[k] != ref[k] then
      ok = false
    end;
    k = k + 1
  end;
  return ok
end

function main(): int
  print("random match: " .. to_string(random_match()));

  local empty: int[] = [];
  sort_int(empty);
  print("boundary empty: " .. to_string(#empty == 0 and is_sorted_int(empty)));

  local single: int[] = [42];
  sort_int(single);
  print("boundary single: " .. to_string(#single == 1 and single[0] == 42 and is_sorted_int(single)));

  local asc: int[] = [1, 2, 3, 4, 5];
  sort_int(asc);
  print("boundary sorted: " .. to_string(is_sorted_int(asc) and asc[0] == 1 and asc[4] == 5));

  local desc: int[] = [5, 4, 3, 2, 1];
  sort_int(desc);
  print("boundary reversed: " .. to_string(desc[0] == 1 and desc[4] == 5 and is_sorted_int(desc)));

  local sorted: int[] = [1, 3, 5, 7, 9];
  print("bsearch hit mid: " .. to_string(bsearch_int(sorted, 7)));
  print("bsearch hit first: " .. to_string(bsearch_int(sorted, 1)));
  print("bsearch miss: " .. to_string(bsearch_int(sorted, 4)));
  local noone: int[] = [];
  print("bsearch empty: " .. to_string(bsearch_int(noone, 1)));

  local f: float[] = [3.1, 1.4, 2.2, 1.4, 5.0];
  sort_float(f);
  print("float sorted: " .. to_string(is_sorted_float(f)));
  local s: string[] = ["beta", "alpha", "gamma", "alpha"];
  sort_str(s);
  print("str sorted: " .. to_string(is_sorted_str(s)));
  return 0
end
"#;

const TEST_DEMO_LM: &str = r#"
import "test.lm"

function main(): int
  assert_true(1 < 2, "one less than two");
  assert_eq_int(42, 42, "same int");
  assert_eq_str("hi", "hi", "same str");
  assert_eq_int(1, 2, "int mismatch");
  assert_eq_str("foo", "bar", "str mismatch");
  return test_summary()
end
"#;

const TEST_PASS_ONLY_LM: &str = r#"
import "test.lm"

function main(): int
  assert_true(true, "always true");
  assert_eq_int(7, 7, "seven");
  assert_eq_str("ok", "ok", "ok");
  return test_summary()
end
"#;

/// 调用 `test_exit()` 的用例：解释档内 `exit` 为硬退出，只在原生子进程跑。
const TEST_EXIT_DEMO_LM: &str = r#"
import "test.lm"

function main(): int
  assert_eq_int(1, 2, "one fail");
  test_exit();
  return 0
end
"#;

/// 排序：随机 1000 比对参照实现 + 四类边界 + 二分查找，两档输出一致。
#[test]
fn stdlib4_sort_demo_two_modes() {
    let _env = env_guard();
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_std4_sort_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let entry = tmp.join("sort_demo.lm");
    fs::write(&entry, SORT_DEMO_LM).unwrap();
    let prog = load_checked(&entry).expect("sort_demo 载入失败");

    let (interp_code, interp) = run_interp(&prog).expect("解释档运行失败");
    assert_eq!(interp_code, 0, "解释档退出码应为 0\n输出：\n{}", interp);

    let checks: &[&str] = &[
        "random match: true",
        "boundary empty: true",
        "boundary single: true",
        "boundary sorted: true",
        "boundary reversed: true",
        "bsearch hit mid: 3",
        "bsearch hit first: 0",
        "bsearch miss: -1",
        "bsearch empty: -1",
        "float sorted: true",
        "str sorted: true",
    ];
    for line in checks {
        assert!(
            interp.contains(line),
            "解释档缺少排序/边界行 `{}`\n实际输出：\n{}",
            line,
            interp
        );
    }

    if let Some(_) = cc {
        let (native_code, native) = run_native(&prog, &tmp, "sort_demo").expect("编译档运行失败");
        assert_eq!(native_code, 0, "编译档退出码应为 0\n输出：\n{}", native);
        for line in checks {
            assert!(
                native.contains(line),
                "编译档缺少排序/边界行 `{}`\n实际输出：\n{}",
                line,
                native
            );
        }
        assert_eq!(
            interp, native,
            "排序用例两档输出不一致\n--- 解释档 ---\n{}--- 编译档 ---\n{}",
            interp, native
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

/// 断言家族：失败打印期望/实际差异并计数，汇总 `PASS 3 / FAIL 2`，退出码 2；两档一致。
#[test]
fn stdlib4_test_demo_two_modes() {
    let _env = env_guard();
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_std4_test_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let entry = tmp.join("test_demo.lm");
    fs::write(&entry, TEST_DEMO_LM).unwrap();
    let prog = load_checked(&entry).expect("test_demo 载入失败");

    let (interp_code, interp) = run_interp(&prog).expect("解释档运行失败");
    assert_eq!(interp_code, 2, "解释档失败数退出码应为 2\n输出：\n{}", interp);
    assert!(
        interp.contains("FAIL: int mismatch | 期望: 2 | 实际: 1"),
        "解释档缺少整数差异行\n输出：\n{}",
        interp
    );
    assert!(
        interp.contains("FAIL: str mismatch | 期望: bar | 实际: foo"),
        "解释档缺少字符串差异行\n输出：\n{}",
        interp
    );
    assert!(
        interp.contains("PASS 3 / FAIL 2"),
        "解释档缺少汇总行\n输出：\n{}",
        interp
    );

    if let Some(_) = cc {
        let (native_code, native) = run_native(&prog, &tmp, "test_demo").expect("编译档运行失败");
        assert_eq!(native_code, 2, "编译档失败数退出码应为 2\n输出：\n{}", native);
        assert!(
            native.contains("FAIL: int mismatch | 期望: 2 | 实际: 1"),
            "编译档缺少整数差异行\n输出：\n{}",
            native
        );
        assert!(
            native.contains("FAIL: str mismatch | 期望: bar | 实际: foo"),
            "编译档缺少字符串差异行\n输出：\n{}",
            native
        );
        assert!(
            native.contains("PASS 3 / FAIL 2"),
            "编译档缺少汇总行\n输出：\n{}",
            native
        );
        assert_eq!(
            interp, native,
            "断言用例两档输出不一致\n--- 解释档 ---\n{}--- 编译档 ---\n{}",
            interp, native
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

/// 全通过断言：汇总 `PASS 3 / FAIL 0`，输出不含 `FAIL:`，退出码 0；两档一致。
#[test]
fn stdlib4_test_pass_only_two_modes() {
    let _env = env_guard();
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_std4_pass_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let entry = tmp.join("test_pass_only.lm");
    fs::write(&entry, TEST_PASS_ONLY_LM).unwrap();
    let prog = load_checked(&entry).expect("test_pass_only 载入失败");

    let (interp_code, interp) = run_interp(&prog).expect("解释档运行失败");
    assert_eq!(interp_code, 0, "解释档退出码应为 0\n输出：\n{}", interp);
    assert!(
        interp.contains("PASS 3 / FAIL 0"),
        "解释档缺少汇总行\n输出：\n{}",
        interp
    );
    assert!(
        !interp.contains("FAIL:"),
        "全通过用例不应出现 FAIL 行\n输出：\n{}",
        interp
    );

    if let Some(_) = cc {
        let (native_code, native) =
            run_native(&prog, &tmp, "test_pass_only").expect("编译档运行失败");
        assert_eq!(native_code, 0, "编译档退出码应为 0\n输出：\n{}", native);
        assert!(
            native.contains("PASS 3 / FAIL 0"),
            "编译档缺少汇总行\n输出：\n{}",
            native
        );
        assert!(
            !native.contains("FAIL:"),
            "全通过用例不应出现 FAIL 行\n输出：\n{}",
            native
        );
        assert_eq!(
            interp, native,
            "全通过用例两档输出不一致\n--- 解释档 ---\n{}--- 编译档 ---\n{}",
            interp, native
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

/// `test_exit()` 按失败数退出：只在原生子进程跑（解释档 `exit` 为硬退出，会终止测试进程）。
#[test]
fn stdlib4_test_exit_native_only() {
    let _env = env_guard();
    let cc = match find_cc() {
        Some(c) => c,
        None => return, // 缺 C 编译器跳过原生档，不算失败
    };
    let _ = cc;

    let tmp = std::env::temp_dir().join(format!("lumen_std4_exit_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let entry = tmp.join("test_exit_demo.lm");
    fs::write(&entry, TEST_EXIT_DEMO_LM).unwrap();
    let prog = load_checked(&entry).expect("test_exit_demo 载入失败");

    let (native_code, native) = run_native(&prog, &tmp, "test_exit_demo")
        .expect("编译档运行失败");
    assert_eq!(
        native_code, 1,
        "test_exit 应按 1 个失败退出，实际退出码 {}\n输出：\n{}",
        native_code, native
    );
    assert!(
        native.contains("FAIL: one fail"),
        "退出用例缺少失败行\n输出：\n{}",
        native
    );

    let _ = fs::remove_dir_all(&tmp);
}
