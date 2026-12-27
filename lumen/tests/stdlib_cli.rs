//! 标准库新增 `std/cli.lm`（命令行参数解析）双档对拍与边界断言。
//!
//! - 测试程序在临时目录自构造固定 `string[]` 入参（不读取运行环境 argv），
//!   分别在解释档（`run_capture`）与 C 后端（`generate_fast` + `cc`）运行，
//!   断言解释档输出 == 编译档输出，逐字节一致；并对每个解析形状断言关键行。
//! - 覆盖形状：空数组 / 纯位置 / 长短混合 / `--key=value` / `--key value` /
//!   `-abc` 短旗簇 / `--` 终止 / `--key=` 空值 / 重复键后者覆盖 / 未知裸 `-x`，
//!   另含 `-o=x` 归位置参数、裸 `-` 位置参数两条边界。
//!
//! 没有 C 编译器时原生档跳过（环境缺工具不算失败），与 `native.rs` 同一约定。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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
    let prog = lumen::loader::load(&[path.to_string_lossy().to_string()])?;
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        return Err(format!("类型检查失败：\n{}", msgs.join("\n")));
    }
    Ok(prog)
}

fn run_interp(prog: &lumen::ast::Program) -> Result<String, String> {
    lumen::interp::run_capture(prog, Vec::new())
        .map(|(_code, out)| out)
        .map_err(|e| e.to_string())
}

fn run_native(
    prog: &lumen::ast::Program,
    tmp: &Path,
    name: &str,
) -> Result<String, String> {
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
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 各形状的期望关键行（制表符分隔，空值用 `[]` 包裹）。
const EXPECTED_LINES: &[&str] = &[
    // 1. 空数组：无位置、无旗
    "s1\tP\t[]",
    // 2. 纯位置参数
    "s2\tP\t[alpha,beta,gamma]",
    // 3. 长短混合：--out 接下一个非旗 token；-x 拆短旗；--mode=fast 等号取值
    "s3\tP\t[build]",
    "s3\tF\tout\t[file]",
    "s3\tF\tx\t[1]",
    "s3\tF\tmode\t[fast]",
    // 4. --key=value
    "s4\tP\t[]",
    "s4\tF\tmode\t[fast]",
    // 5. --key value（空格取值）
    "s5\tP\t[]",
    "s5\tF\tout\t[foo]",
    // 6. -abc 拆成 a/b/c 三个布尔短旗，值 "1"
    "s6\tP\t[]",
    "s6\tF\ta\t[1]",
    "s6\tF\tb\t[1]",
    "s6\tF\tc\t[1]",
    // 7. -- 之后全部是位置参数
    "s7\tP\t[x,-y]",
    // 8. --key= 有此旗、值为空串
    "s8\tP\t[]",
    "s8\tF\tk\t[]",
    // 9. 重复键后者覆盖
    "s9\tP\t[]",
    "s9\tF\tk\t[2]",
    // 10. 未知裸 -x 记为短旗 x=1
    "s10\tP\t[]",
    "s10\tF\tx\t[1]",
    // 11. 短旗簇含 '='（-o=x）整体归位置参数；-q 仍拆旗
    "s11\tP\t[-o=x]",
    "s11\tF\tq\t[1]",
    // 12. 裸 '-' 是位置参数
    "s12\tP\t[-,val]",
];

#[test]
fn stdlib_cli_two_modes_match() {
    let cc = find_cc();
    let cli_path = root().join("std").join("cli.lm");
    assert!(cli_path.exists(), "std/cli.lm 不存在");

    let tmp = std::env::temp_dir().join(format!("lumen_stdcli_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let case_path = tmp.join("cli_case.lm");

    let source = format!(
        r#"
import "{cli_path}"

function show(tag: string, args: string[])
  local c = parse(args);
  local p = positionals(c);
  local ps = "";
  local i = 0;
  while i < #p do
    if i > 0 then ps = ps .. "," end;
    ps = ps .. p[i];
    i = i + 1
  end;
  print(tag, "P", "[" .. ps .. "]");
  for k, v in c.flags do
    print(tag, "F", k, "[" .. v .. "]");
  end
end

function main(): int
  show("s1", []);
  show("s2", ["alpha", "beta", "gamma"]);
  show("s3", ["build", "--out", "file", "-x", "--mode=fast"]);
  show("s4", ["--mode=fast"]);
  show("s5", ["--out", "foo"]);
  show("s6", ["-abc"]);
  show("s7", ["--", "x", "-y"]);
  show("s8", ["--k="]);
  show("s9", ["--k=1", "--k=2"]);
  show("s10", ["-x"]);
  show("s11", ["-o=x", "-q"]);
  show("s12", ["-", "val"]);
  return 0
end
"#,
        cli_path = cli_path.to_string_lossy()
    );
    fs::write(&case_path, source).unwrap();

    let prog = load_checked(&case_path).expect("cli 测试程序载入失败");

    // 解释档
    let interp = run_interp(&prog).expect("解释档运行失败");
    for line in EXPECTED_LINES {
        assert!(
            interp.contains(line),
            "解释档 cli 缺少边界行 `{}`\n实际输出：\n{}",
            line,
            interp
        );
    }

    // C 后端档：缺 C 编译器时跳过本档比对（不算失败）
    if let Some(_) = cc {
        let native = run_native(&prog, &tmp, "cli_case").expect("编译档运行失败");
        assert_eq!(
            native, interp,
            "cli 解释档与编译档输出不一致\n--- 解释 ---\n{}--- 编译 ---\n{}",
            interp, native
        );
        for line in EXPECTED_LINES {
            assert!(
                native.contains(line),
                "编译档 cli 缺少边界行 `{}`\n实际输出：\n{}",
                line,
                native
            );
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}
