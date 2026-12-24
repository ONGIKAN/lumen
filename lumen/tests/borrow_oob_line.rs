//! 借用读（`local p = ps[i]`，p 只读）越界位置三档统一回归网（S29）。
//!
//! 背景：fast 后端的借用读快捷路径只把 `(数组槽位, 下标, 结构体名)` 记进 `strefs`，
//! 不记绑定语句行号；真正的越界检查在解引用处（`p.x`）才发射，于是用了"当前使用语句"
//! 的行号，与 legacy / 解释档（报绑定点）差一行。本测试把口径锁成：**三档都报绑定语句行号**。
//!
//! 覆盖三个形状：
//! （a）空结构体数组的借用读；
//! （b）两层嵌套结构体数组的借用读；
//! （c）借用读发生在 helper 函数体内（跨函数仍报绑定行，而非 main 的调用行）。
//!
//! 每个形状在 fast（默认 `--safe`）、`--safe --legacy`、解释档 `lumen run` 三档跑一遍：
//! 退出码同属一类失败（非 0 且三档相同），stderr 里的 `[文件:行]` 后缀逐字节相同，
//! 且等于绑定语句所在行。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().expect("crate root");
    for cand in [root.join("target/release/lumen"), root.join("target/debug/lumen")] {
        if cand.exists() {
            return cand;
        }
    }
    root.join("target/debug/lumen")
}

fn scratch(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-borrow-oob-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&t);
    fs::create_dir_all(&t).unwrap();
    t
}

struct Case {
    name: &'static str,
    src: &'static str,
    /// 绑定语句（`local p = ps[i]`）所在行（1 起），三档都必须报这一行
    line: u32,
}

const CASES: &[Case] = &[
    Case {
        // （a）空结构体数组借用读：第 8 行绑定，第 9 行使用
        name: "empty_sarr_borrow_read",
        src: "type P = struct\n  x: int,\n  y: int\nend\n\nfunction main(): int\n  local ps: P[] = [];\n  local p = ps[0];\n  print(\"x:\", p.x);\n  return 0\nend\n",
        line: 8,
    },
    Case {
        // （b）两层嵌套结构体数组借用读：第 11 行绑定，第 12 行使用
        name: "nested_struct_borrow_read",
        src: "type B = struct\n  w: int\nend\ntype A = struct\n  b: B,\n  z: int\nend\n\nfunction main(): int\n  local as: A[] = [];\n  local a = as[0];\n  print(a.b.w);\n  return 0\nend\n",
        line: 11,
    },
    Case {
        // （c）helper 函数体内借用读：第 7 行绑定（head 内），第 8 行使用；
        // main 第 13 行才是调用点，三档都不得报 main 的调用行。
        name: "borrow_read_in_helper",
        src: "type A = struct\n  b: int,\n  z: int\nend\n\nfunction head(as: A[]): int\n  local p = as[0];\n  return p.z\nend\n\nfunction main(): int\n  local as: A[] = [];\n  print(head(as));\n  return 0\nend\n",
        line: 7,
    },
];

/// 跑解释档（`lumen run`）。JIT 关闭：位置跟踪挂在解释器语句边界上。
fn run_interp(proj: &PathBuf, file: &PathBuf) -> (i32, String) {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .env("LUMEN_NO_JIT", "1")
        .output()
        .expect("启动 lumen run 失败");
    let code = out.status.code().unwrap_or(-1);
    (code, String::from_utf8_lossy(&out.stderr).into_owned())
}

/// 编译并跑原生后端。`legacy` 为 true 走 `--legacy` 单 TU；否则默认 fast 多段。
/// 越界检查默认被 `-DLM_NO_BOUNDS` 编掉，所以原生档一律带 `--safe`。
fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool) -> (i32, String) {
    let exe = proj.join("prog");
    let file_s = file.to_string_lossy().into_owned();
    let exe_s = exe.to_string_lossy().into_owned();
    let mut args: Vec<String> = vec!["build".into(), "--safe".into()];
    if legacy {
        args.push("--legacy".into());
    }
    args.push(file_s);
    args.push("-o".to_string());
    args.push(exe_s);
    let built = Command::new(lumen_bin())
        .args(&args)
        .current_dir(proj)
        .output()
        .expect("启动 lumen build 失败");
    if !built.status.success() {
        return (
            built.status.code().unwrap_or(-1),
            format!("[build 失败]\n{}", String::from_utf8_lossy(&built.stderr)),
        );
    }
    let out = Command::new(&exe)
        .current_dir(proj)
        .output()
        .expect("运行产物失败");
    let code = out.status.code().unwrap_or(-1);
    (code, String::from_utf8_lossy(&out.stderr).into_owned())
}

/// 从 stderr 里抠最后一个 `[文件:行]` 后缀，形如 `[main.lm:8]`。
fn loc_suffix(stderr: &str) -> Option<String> {
    let open = stderr.rfind('[')?;
    let close = stderr[open..].find(']')? + open;
    Some(stderr[open..=close].to_string())
}

#[test]
fn borrow_oob_line_three_modes_agree() {
    let cc = std::env::var("LUMEN_CC")
        .is_ok()
        || std::process::Command::new("cc")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if !cc {
        eprintln!("跳过：找不到 C 编译器");
        return;
    }

    let mut fails: Vec<String> = Vec::new();
    for case in CASES {
        let proj = scratch(case.name);
        let file = proj.join("main.lm");
        fs::write(&file, case.src).unwrap();
        let file_name = file.file_name().unwrap().to_string_lossy().into_owned();
        let want_loc = format!("[{}:{}]", file_name, case.line);

        let interp = run_interp(&proj, &file);
        let fast = run_native(&proj, &file, false);
        let legacy = run_native(&proj, &file, true);

        let runs = [("interp", interp), ("fast", fast), ("legacy", legacy)];
        for (label, (code, stderr)) in &runs {
            if let Err(e) = std::panic::catch_unwind(|| {
                assert!(
                    *code != 0,
                    "[{}/{}] 期望非 0 退出码（越界失败），实际 {}；stderr: {}",
                    label, case.name, code, stderr
                );
                let loc = loc_suffix(stderr).unwrap_or_else(|| {
                    panic!("[{}/{}] stderr 里找不到 [文件:行] 后缀：\n{}", label, case.name, stderr)
                });
                assert_eq!(
                    loc, want_loc,
                    "[{}/{}] 位置后缀不符：期望 {}，实际 {}；stderr: {}",
                    label, case.name, want_loc, loc, stderr
                );
                assert!(
                    stderr.contains("数组越界：下标 0，长度 0"),
                    "[{}/{}] 越界文案不符：\n{}", label, case.name, stderr
                );
            }) {
                fails.push(format!("[{}/{}] {:?}", label, case.name, e));
            }
        }

        // 三档退出码必须同属一类失败（相等且非 0）。
        let codes: Vec<i32> = runs.iter().map(|(_, (c, _))| *c).collect();
        if codes.iter().any(|c| *c != codes[0] || *c == 0) {
            fails.push(format!(
                "[{}/exit-code] 三档退出码不一致或为 0：interp={} fast={} legacy={}",
                case.name, codes[0], codes[1], codes[2]
            ));
        }
        // 三档位置后缀逐字节相同。
        let locs: Vec<String> = runs
            .iter()
            .map(|(_, (_, s))| loc_suffix(s).unwrap_or_default())
            .collect();
        if locs.iter().any(|l| l != &locs[0]) {
            fails.push(format!(
                "[{}/loc] 三档位置后缀不一致：interp={:?} fast={:?} legacy={:?}",
                case.name, locs[0], locs[1], locs[2]
            ));
        }
    }
    assert!(fails.is_empty(), "借用读越界位置三档一致性失败：\n{}", fails.join("\n"));
}
