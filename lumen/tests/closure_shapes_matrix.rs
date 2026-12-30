//! Wave-18 P2 · S3c2 闭包跨边界封送：剩余形状矩阵（只读探测包，基线 fbe5042 / v0.20.0）。
//!
//! 四档口径（`lumen --help` 与 `src/main.rs` 核实；本语言没有独立的 `--interpret`
//! 子命令，解释档就是 `run` 关 JIT，JIT 档是 `run` 默认开 cranelift）：
//!
//! - `interp`：`LUMEN_NO_JIT=1 lumen run`（树遍历解释执行，JIT 关闭）
//! - `jit`：`lumen run`（热函数进机器码；逃逸形状按既有口径退回解释执行）
//! - `fast`：`lumen build`（默认 fast 多段 C 后端）
//! - `legacy`：`lumen build --legacy`（旧单 TU C 后端）
//!
//! 本包红线：不改 `lumen/src/**`、`selfhost/**`、`std/**`，只探测建档。
//! 全档一致的形状固化为回归用例（`closure_shapes_matrix_four_modes_agree`）；
//! 档间不一致 / 被拒形状写成 `#[ignore]`，源码与实测结论都留在本文件里可复现，
//! 不参与默认全量测试的红绿判定。
//!
//! 已有 10 个形状的结论见 `docs/design/closure-marshalling.md` §3，本文件不重复。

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

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_interp(proj: &PathBuf, file: &PathBuf) -> Outcome {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .env("LUMEN_NO_JIT", "1")
        .output()
        .expect("启动 lumen run（解释档）失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn run_jit(proj: &PathBuf, file: &PathBuf) -> Outcome {
    let out = Command::new(lumen_bin())
        .arg("run")
        .arg(file)
        .current_dir(proj)
        .output()
        .expect("启动 lumen run（JIT 档）失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn run_native(proj: &PathBuf, file: &PathBuf, legacy: bool) -> Outcome {
    let exe = proj.join(if legacy { "progL" } else { "prog" });
    let file_s = file.to_string_lossy().into_owned();
    let exe_s = exe.to_string_lossy().into_owned();
    let mut args: Vec<String> = vec!["build".into()];
    if legacy {
        args.push("--legacy".into());
    }
    args.push(file_s);
    args.push("-o".into());
    args.push(exe_s);
    let built = Command::new(lumen_bin())
        .args(&args)
        .current_dir(proj)
        .output()
        .expect("启动 lumen build 失败");
    if !built.status.success() {
        return Outcome {
            code: built.status.code().unwrap_or(-1),
            stdout: String::new(),
            stderr: format!(
                "[build 失败]\n{}",
                String::from_utf8_lossy(&built.stderr)
            ),
        };
    }
    let out = Command::new(&exe)
        .current_dir(proj)
        .output()
        .expect("运行原生产物失败");
    Outcome {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn four_tiers(proj: &PathBuf, file: &PathBuf) -> [(&'static str, Outcome); 4] {
    [
        ("interp", run_interp(proj, file)),
        ("jit", run_jit(proj, file)),
        ("fast", run_native(proj, file, false)),
        ("legacy", run_native(proj, file, true)),
    ]
}

struct Case {
    name: &'static str,
    src: &'static str,
    want: &'static str,
}

// ---------- 全档一致的形状（回归锁死） ----------

/// S1：闭包存结构体字段，结构体作为实参跨函数传入，在被调函数里调字段闭包。
const S1_CROSS_FN_FIELD: &str = r#"
type Box = struct f: fn(int) -> int end

function call_it(b: Box): int
  return b.f(10);
end

function main(): int
  local b = Box { f = function (x: int): int
    return x + 32;
  end };
  print(call_it(b));
  return 0
end
"#;

/// S2：闭包从函数返回，先绑名字再调用；另探立即调用 `make_adder(100)(5)`。
/// 捕获外层函数形参 `n`（逃逸到返回闭包的 env）。
const S2_RETURN_BOUND: &str = r#"
function make_adder(n: int): fn(int) -> int
  return function (x: int): int
    return x + n;
  end;
end

function main(): int
  local add3 = make_adder(3);
  print(add3(10));
  print(make_adder(100)(5));
  return 0
end
"#;

/// S4：闭包捕获结构体字段 `p.x`。
const S4_CAPTURE_STRUCT_FIELD: &str = r#"
type P = struct x: int end

function main(): int
  local p = P { x = 10 };
  local f = function (): int
    return p.x + 1;
  end;
  print(f());
  return 0
end
"#;

/// S6：闭包捕获另一个闭包（外层局部 `g` 是闭包值，内层闭包调用它）。
const S6_CAPTURE_CLOSURE: &str = r#"
function main(): int
  local g = function (x: int): int
    return x + 1;
  end;
  local f = function (x: int): int
    return g(x) * 2;
  end;
  print(f(20));
  return 0
end
"#;

/// S8：`for` 循环里逐个创建闭包存数组，循环结束后再调用。
/// 实测四档都是 1 / 2 / 3：env 按创建当轮快照，不是共享终值。
const S8_LOOP_CLOSURE: &str = r#"
function main(): int
  local fs: (fn() -> int)[] = [];
  for i = 1, 3 do
    local g = function (): int
      return i;
    end;
    push(fs, g);
  end;
  print(fs[0]());
  print(fs[1]());
  print(fs[2]());
  return 0
end
"#;

/// S10：闭包体内对调用结果加 `?` 后缀（与错误传播 / 早退混用）。
/// 探针调 `read_file_ok`（文件不存在时写 errbuf、返回空串）；`?` 短路返回零值
/// （string 零值即空串），四档行为一致。注意：本轮没有用户层可区分的探针触发
/// 「errbuf 非空 → 短路返回」分支，该分支一致性留待下一轮核对。
const S10_QUESTION: &str = r#"
function main(): int
  local f = function (p: string): string
    return read_file_ok(p)?;
  end;
  local v = f("/nonexistent/xyz-file");
  print("[", v, "]");
  return 0
end
"#;

/// S12：闭包捕获 map 元素 `m["k"]`。
const S12_CAPTURE_MAP_ELEM: &str = r#"
function main(): int
  local m: map[string, int] = {};
  m["k"] = 40;
  local f = function (): int
    return m["k"] + 2;
  end;
  print(f());
  return 0
end
"#;

/// S13：数组元素是结构体，结构体字段持闭包；取出元素结构体后调字段闭包。
const S13_ARRAY_STRUCT_CLOSURE: &str = r#"
type Box = struct f: fn(int) -> int end

function main(): int
  local bs: Box[] = [Box { f = function (x: int): int
    return x + 20;
  end }];
  print(bs[0].f(22));
  return 0
end
"#;

/// S14：闭包作实参传给普通函数，在其内部被链式调用两次（标量捕获跨函数）。
const S14_ARG_CALLED_TWICE: &str = r#"
function twice(f: fn(int) -> int, x: int): int
  return f(f(x));
end

function main(): int
  local n = 10;
  local g = function (y: int): int
    return y + n;
  end;
  print(twice(g, 5));
  return 0
end
"#;

const AGREED: &[Case] = &[
    Case { name: "s1_cross_fn_field", src: S1_CROSS_FN_FIELD, want: "42\n" },
    Case { name: "s2_return_bound", src: S2_RETURN_BOUND, want: "13\n105\n" },
    Case { name: "s4_capture_struct_field", src: S4_CAPTURE_STRUCT_FIELD, want: "11\n" },
    Case { name: "s6_capture_closure", src: S6_CAPTURE_CLOSURE, want: "42\n" },
    Case { name: "s8_loop_closure", src: S8_LOOP_CLOSURE, want: "1\n2\n3\n" },
    Case { name: "s10_question", src: S10_QUESTION, want: "[\t\t]\n" },
    Case { name: "s12_capture_map_elem", src: S12_CAPTURE_MAP_ELEM, want: "42\n" },
    Case { name: "s13_array_struct_closure", src: S13_ARRAY_STRUCT_CLOSURE, want: "42\n" },
    Case { name: "s14_arg_called_twice", src: S14_ARG_CALLED_TWICE, want: "25\n" },
];

#[test]
fn closure_shapes_matrix_four_modes_agree() {
    let mut fails: Vec<String> = Vec::new();

    for case in AGREED {
        let proj = std::env::temp_dir().join(format!(
            "lumen-csm-{}-{}",
            case.name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&proj);
        fs::create_dir_all(&proj).unwrap();
        let file = proj.join("main.lm");
        fs::write(&file, case.src).unwrap();

        let outcomes = four_tiers(&proj, &file);
        for (label, o) in &outcomes {
            if o.code != 0 {
                fails.push(format!(
                    "[{} / {}]: 退出码应为 0，实际 {}（stderr: {}）",
                    case.name, label, o.code, o.stderr
                ));
            }
            if o.stdout != case.want {
                fails.push(format!(
                    "[{} / {}]: stdout 不符\n  期望: {:?}\n  实际: {:?}",
                    case.name, label, case.want, o.stdout
                ));
            }
            if !o.stderr.is_empty() {
                fails.push(format!(
                    "[{} / {}]: stderr 应为空，实际: {}",
                    case.name, label, o.stderr
                ));
            }
        }
        // 四档逐字节一致（以解释档为黄金输出）
        let golden = &outcomes[0].1.stdout;
        for (label, o) in outcomes.iter().skip(1) {
            if &o.stdout != golden {
                fails.push(format!(
                    "[{} / {}]: stdout 与解释档不一致\n  解释档: {:?}\n  {}: {:?}",
                    case.name, label, golden, label, o.stdout
                ));
            }
        }

        let _ = fs::remove_dir_all(&proj);
    }

    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}

// ---------- 档间不一致 / 被拒形状（#[ignore]，仅留档，不参与默认红绿判定） ----------
//
// 为什么用 #[ignore]：这些形状在解释 / JIT 档可跑，原生两档在代码生成或检查期失败，
// 属于待修缺陷；写成普通用例会让 `cargo test` 整批变红，挡住既有 287 个绿色用例。
// 实测基线（worktree fbe5042）记录在各用例注释里；修好后把对应形状挪回 AGREED 即可。

/// S3：闭包作实参传给 `store`，被存进结构体字段，返回后再调字段闭包。
///
/// Wave-18 实测基线：
/// - interp / jit：rc=0，stdout `42`；
/// - fast / legacy：rc=1，C 编译失败，`lm_fn_main` 里
///   `lm_fatal("codegen: 无法识别的成员调用 f")`。
/// 根因：代码生成只为「带标注的局部 / 闭包字面量 / 结构体字面量」往 `vtypes` 记类型，
/// 由函数调用返回得到的结构体局部（`local w = store(...)`）类型查不到，字段 Fn 类型
/// 推断落空，调用落到方法分派兜底。给局部加标注 `local w: Wrap = store(...)` 可绕过。
#[test]
#[ignore = "Wave-18 实测：fast/legacy 代码生成失败（本地结构体类型未推断），见 docs/design/closure-marshalling.md Wave-18 形状矩阵"]
fn s3_arg_to_field_delay_call() {
    let src = r#"
type Wrap = struct f: fn(int) -> int end

function store(f: fn(int) -> int): Wrap
  return Wrap { f = f };
end

function main(): int
  local w = store(function (x: int): int
    return x * 2;
  end);
  print(w.f(21));
  return 0
end
"#;
    let proj = std::env::temp_dir().join(format!("lumen-csm-s3-{}", std::process::id()));
    let _ = fs::remove_dir_all(&proj);
    fs::create_dir_all(&proj).unwrap();
    let file = proj.join("main.lm");
    fs::write(&file, src).unwrap();

    for (label, o) in four_tiers(&proj, &file) {
        eprintln!("[s3 / {}] rc={} stdout={:?} stderr={:?}", label, o.code, o.stdout, o.stderr);
    }
    let _ = fs::remove_dir_all(&proj);
}

/// S5：闭包捕获数组元素。
///
/// Wave-18 实测基线：
/// - interp / jit：rc=0，stdout `42`；
/// - fast / legacy：rc=1，C 编译失败，helper 形参固定名为 `lm_val* a`，
///   捕获局部也叫 `a` 时 env 槽 `lm_val a = lm_clone(e->a);` 重定义
///   （`‘a’ redeclared as different kind of symbol`）。
/// 根因：env 槽位直接用捕获变量原名，未与 helper 形参 / 其他槽位做名字隔离。
/// 把捕获局部改名为 `arr` 可绕过。
#[test]
#[ignore = "Wave-18 实测：fast/legacy 代码生成失败（env 槽名与 helper 形参 C 标识符冲突），见矩阵表"]
fn s5_capture_array_elem() {
    let src = r#"
function main(): int
  local a: int[] = [40];
  local f = function (): int
    return a[0] + 2;
  end;
  print(f());
  return 0
end
"#;
    let proj = std::env::temp_dir().join(format!("lumen-csm-s5-{}", std::process::id()));
    let _ = fs::remove_dir_all(&proj);
    fs::create_dir_all(&proj).unwrap();
    let file = proj.join("main.lm");
    fs::write(&file, src).unwrap();

    for (label, o) in four_tiers(&proj, &file) {
        eprintln!("[s5 / {}] rc={} stdout={:?} stderr={:?}", label, o.code, o.stdout, o.stderr);
    }
    let _ = fs::remove_dir_all(&proj);
}

/// S7：两层闭包，外层返回中层闭包，中层再返回内层闭包，两层各捕获外层变量。
///
/// Wave-18 实测基线：
/// - interp / jit：rc=0，stdout `6`；
/// - fast / legacy：rc=1，C 编译失败，与 S5 同一类 env 槽名冲突
///   （捕获名 `a`/`b`/`c` 撞上 helper 形参 `a`），另报 `subscripted value is neither
///   array nor pointer nor vector`。
/// 把捕获局部改名为 `va`/`vb`/`vc` 可绕过。
#[test]
#[ignore = "Wave-18 实测：fast/legacy 代码生成失败（两层闭包 env 槽名冲突），见矩阵表"]
fn s7_two_level_closure() {
    let src = r#"
function outer(a: int): fn(int) -> fn(int) -> int
  return function (b: int): fn(int) -> int
    return function (c: int): int
      return a + b + c;
    end;
  end;
end

function main(): int
  local h = outer(1);
  local k = h(2);
  print(k(3));
  return 0
end
"#;
    let proj = std::env::temp_dir().join(format!("lumen-csm-s7-{}", std::process::id()));
    let _ = fs::remove_dir_all(&proj);
    fs::create_dir_all(&proj).unwrap();
    let file = proj.join("main.lm");
    fs::write(&file, src).unwrap();

    for (label, o) in four_tiers(&proj, &file) {
        eprintln!("[s7 / {}] rc={} stdout={:?} stderr={:?}", label, o.code, o.stdout, o.stderr);
    }
    let _ = fs::remove_dir_all(&proj);
}

/// S9：结构体在函数内构造、按值返回，回到 main 后调字段闭包。
///
/// Wave-18 实测基线：
/// - interp / jit：rc=0，stdout `42`；
/// - fast / legacy：rc=1，与 S3 同一根因：返回结构体局部类型未推断，
///   `lm_fatal("codegen: 无法识别的成员调用 f")`。
/// 给局部加标注 `local b: Box = make()` 可绕过。
#[test]
#[ignore = "Wave-18 实测：fast/legacy 代码生成失败（返回结构体局部类型未推断），见矩阵表"]
fn s9_struct_return_field() {
    let src = r#"
type Box = struct f: fn(int) -> int end

function make(): Box
  local b = Box { f = function (x: int): int
    return x + 5;
  end };
  return b;
end

function main(): int
  local b = make();
  print(b.f(37));
  return 0
end
"#;
    let proj = std::env::temp_dir().join(format!("lumen-csm-s9-{}", std::process::id()));
    let _ = fs::remove_dir_all(&proj);
    fs::create_dir_all(&proj).unwrap();
    let file = proj.join("main.lm");
    fs::write(&file, src).unwrap();

    for (label, o) in four_tiers(&proj, &file) {
        eprintln!("[s9 / {}] rc={} stdout={:?} stderr={:?}", label, o.code, o.stdout, o.stderr);
    }
    let _ = fs::remove_dir_all(&proj);
}

/// S11：闭包值进 `spawn`。
///
/// Wave-18 实测基线：
/// - interp / jit：rc=1，`lumen runtime error: spawn 的目标函数 f 不存在`（运行时按
///   顶层函数名查表，看不到局部闭包）；
/// - fast / legacy：rc=1，检查期拒绝 E3013「spawn 只能作用于顶层函数，f 不是」，
///   连带 E3002「未定义的名字 g」。
/// 语言现状：`spawn` 语法只接受具名函数调用（`Exp::Spawn(name, args)`），
/// 不接受闭包字面量 / 闭包变量；两档拒绝口径不一致（一个运行时才报错，一个编译期拦）。
#[test]
#[ignore = "Wave-18 实测：spawn 不接受闭包；interp/jit 运行时错误，fast/legacy 编译期 E3013，见矩阵表"]
fn s11_spawn_closure() {
    let src = r#"
function main(): int
  local f = function (x: int): int
    return x + 1;
  end;
  local g: future[int] = spawn f(1);
  print(g.get());
  return 0
end
"#;
    let proj = std::env::temp_dir().join(format!("lumen-csm-s11-{}", std::process::id()));
    let _ = fs::remove_dir_all(&proj);
    fs::create_dir_all(&proj).unwrap();
    let file = proj.join("main.lm");
    fs::write(&file, src).unwrap();

    for (label, o) in four_tiers(&proj, &file) {
        eprintln!("[s11 / {}] rc={} stdout={:?} stderr={:?}", label, o.code, o.stdout, o.stderr);
    }
    let _ = fs::remove_dir_all(&proj);
}
