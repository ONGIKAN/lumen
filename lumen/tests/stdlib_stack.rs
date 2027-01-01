//! 标准库新增 `std/stack.lm`（G3 泛型容器：后进先出栈）三档对拍与边界断言。
//!
//! 覆盖函数：`st_new` / `st_push` / `st_pop` / `st_peek` / `st_len` / `st_empty`；
//! 实例化类型：`Stack<int>` / `Stack<string>`（同一程序共存、互不踩）。
//!
//! - 测试程序直接复用 `std/examples/stack_demo.lm`（固定入参、不读运行环境），分别在
//!   解释档（`run_capture`）、默认 C 后端（`generate_fast`）、`--legacy` 单 TU 后端
//!   （`generate`）运行，三档 stdout 逐字节一致，并与黄金输出
//!   `std/examples/expected/stack_demo.out` 逐字节比对。
//! - 边界形状：空 int 栈 peek / pop 写错误槽（读槽后 clear）、后进先出弹出顺序、
//!   string 栈含中文与空串、长度与空栈判定、两栈共存互不影响、空 string 栈 peek 返回空串。
//!
//! 没有 C 编译器时原生两档跳过（环境缺工具不算失败），与 `native.rs` 同一约定。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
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

/// 载入示例（展开 import），跑原型层检查 → 单态化 → 实例层补查；有错直接失败。
fn load_stack_case(path: &Path) -> Result<lumen::ast::Program, String> {
    let prog = lumen::loader::load(&[path.to_string_lossy().to_string()])?;
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        return Err(format!("原型层类型检查失败：\n{}", msgs.join("\n")));
    }
    let (mono, n_inst) = lumen::mono::monomorphize(&prog).map_err(|es| {
        es.iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    if n_inst > 0 {
        let errs = lumen::checker::check(&mono);
        if !errs.is_empty() {
            let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
            return Err(format!("实例层类型检查失败：\n{}", msgs.join("\n")));
        }
    }
    Ok(mono)
}

fn run_interp(prog: &lumen::ast::Program) -> Result<(i32, String), String> {
    lumen::interp::run_capture(prog, Vec::new())
        .map(|(code, out)| (code, out))
        .map_err(|e| e.to_string())
}

/// 编译并运行一个 C 后端产物。`fast = true` 走默认 C 后端，`false` 走 `--legacy` 单 TU。
fn run_native(
    prog: &lumen::ast::Program,
    tmp: &Path,
    name: &str,
    fast: bool,
) -> Result<(i32, String), String> {
    let cc = find_cc().ok_or_else(|| "找不到 C 编译器（cc/gcc/clang）".to_string())?;
    let c = if fast {
        lumen::codegen::generate_fast(prog)?
    } else {
        lumen::codegen::generate(prog)?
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
    let code = out.status.code().unwrap_or(-1);
    Ok((code, String::from_utf8_lossy(&out.stdout).to_string()))
}

/// 各形状的期望关键行（制表符分隔；空串取值的行尾保留制表符）。
const CHECKS: &[&str] = &[
    // int 栈：后进先出
    "int peek\t30",
    "int len\t3",
    "int pop peek\t20",
    "int len after pop\t2",
    "int pop peek\t10",
    "int len after pop\t1",
    "int empty\ttrue",
    "int len after all pop\t0",
    // 空 int 栈：peek / pop 写错误槽
    "empty int peek\t0",
    "empty int peek err: st_peek: 空栈",
    "empty int pop len\t0",
    "empty int pop err: st_pop: 空栈",
    // string 栈：中文与空串
    "str peek\talpha",
    "str len\t3",
    "str pop peek\t",
    "str len after pop\t2",
    "str pop peek\t中文",
    "str len after pop\t1",
    // 两栈共存：int 已空，string 栈不受影响
    "coexist int len\t0",
    "coexist str len\t1",
    "str empty\tfalse",
    // 空 string 栈：peek 写错误槽返回空串
    "empty str peek\t",
    "empty str peek err: st_peek: 空栈",
];

#[test]
fn stdlib_stack_three_modes_match_golden() {
    let demo = root().join("std").join("examples").join("stack_demo.lm");
    let golden = root()
        .join("std")
        .join("examples")
        .join("expected")
        .join("stack_demo.out");
    assert!(demo.exists(), "std/examples/stack_demo.lm 不存在");
    assert!(golden.exists(), "std/examples/expected/stack_demo.out 不存在");

    let prog = match load_stack_case(&demo) {
        Ok(p) => p,
        Err(e) => panic!("载入 / 单态化失败：\n{}", e),
    };

    let (interp_code, interp) = run_interp(&prog).expect("解释档运行失败");
    assert_eq!(interp_code, 0, "解释档退出码应为 0\n输出：\n{}", interp);

    let golden_text = fs::read_to_string(&golden).expect("读取黄金输出失败");
    assert_eq!(
        interp, golden_text,
        "解释档输出与黄金输出不一致\n--- 解释档 ---\n{}--- 黄金 ---\n{}",
        interp, golden_text
    );
    for line in CHECKS {
        assert!(
            interp.contains(line),
            "解释档缺少边界行 `{}`\n实际输出：\n{}",
            line, interp
        );
    }

    let cc = find_cc();
    if cc.is_none() {
        return; // 缺 C 编译器跳过原生两档，不算失败
    }

    let tmp = std::env::temp_dir().join(format!("lumen_stdstack_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    for (fast, label) in [(true, "fast"), (false, "legacy")] {
        let (code, out) = run_native(&prog, &tmp, "stack_case", fast)
            .unwrap_or_else(|e| panic!("编译档 [{}] 运行失败：{}", label, e));
        assert_eq!(code, 0, "编译档 [{}] 退出码应为 0\n输出：\n{}", label, out);
        for line in CHECKS {
            assert!(
                out.contains(line),
                "编译档 [{}] 缺少边界行 `{}`\n实际输出：\n{}",
                label, line, out
            );
        }
        assert_eq!(
            interp, out,
            "编译档 [{}] 与解释档输出不一致\n--- 解释档 ---\n{}--- {} ---\n{}",
            label, interp, label, out
        );
        assert_eq!(
            out, golden_text,
            "编译档 [{}] 输出与黄金输出不一致\n--- {} ---\n{}--- 黄金 ---\n{}",
            label, label, out, golden_text
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

/// 嵌套 `Stack<Stack<int>>` 回归用例：外栈装内栈，压入后
/// `st_peek(st_peek(outer))` 应取回内栈元素 42。
///
/// 基线 v0.22.0 实测三档（解释 / fast / legacy）可用，但此前没有固化进回归网；
/// 本用例把该形状钉住，防止后续单态化 / 装箱 / 值拷贝改造把它打回。
#[test]
fn stdlib_stack_nested_stack_of_stack() {
    let stack_lm = root().join("std").join("stack.lm");
    assert!(stack_lm.exists(), "std/stack.lm 不存在");

    let tmp = std::env::temp_dir().join(format!("lumen_stdstack_nested_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let src = format!(
        "import \"{}\"\n\nfunction main(): int\n  local inner = st_new(0);\n  inner = st_push(inner, 42);\n  local outer = st_new(st_new(0));\n  outer = st_push(outer, inner);\n  print(\"nested peek\", to_string(st_peek(st_peek(outer))));\n  return 0\nend\n",
        stack_lm.display()
    );
    let entry = tmp.join("nested.lm");
    fs::write(&entry, &src).unwrap();

    let prog = match load_stack_case(&entry) {
        Ok(p) => p,
        Err(e) => panic!("载入 / 单态化失败：\n{}", e),
    };

    let (interp_code, interp) = run_interp(&prog).expect("解释档运行失败");
    assert_eq!(interp_code, 0, "解释档退出码应为 0\n输出：\n{}", interp);
    assert!(
        interp.contains("nested peek\t42"),
        "解释档嵌套栈未取回 42\n实际输出：\n{}",
        interp
    );

    let cc = find_cc();
    if cc.is_none() {
        return; // 缺 C 编译器跳过原生两档，不算失败
    }

    let native_tmp = std::env::temp_dir().join(format!("lumen_stdstack_native_{}", std::process::id()));
    fs::create_dir_all(&native_tmp).unwrap();

    for (fast, label) in [(true, "fast"), (false, "legacy")] {
        let (code, out) = run_native(&prog, &native_tmp, "stack_nested", fast)
            .unwrap_or_else(|e| panic!("编译档 [{}] 运行失败：{}", label, e));
        assert_eq!(code, 0, "编译档 [{}] 退出码应为 0\n输出：\n{}", label, out);
        assert!(
            out.contains("nested peek\t42"),
            "编译档 [{}] 嵌套栈未取回 42\n实际输出：\n{}",
            label, out
        );
        assert_eq!(
            interp, out,
            "编译档 [{}] 与解释档输出不一致\n--- 解释档 ---\n{}--- {} ---\n{}",
            label, interp, label, out
        );
    }

    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_dir_all(&native_tmp);
}
