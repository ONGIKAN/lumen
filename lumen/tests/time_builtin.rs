//! `time_ms` 墙钟内建与解释档 `clock` extern 的四档对拍。
//!
//! 覆盖：
//! ① 纯解释档 `time_ms()` 落在 Rust 侧 before/after 墙钟区间；
//! ② 两次调用单调不减（`t2 >= t1`）；
//! ③ 默认 C 后端（`generate_fast`）与 `--legacy` 单 TU 后端（`generate`）产物输出也落在同一区间；
//! ④ 纯解释档 `extern fn clock(): int64` 可调用且返回非负；
//! ⑤ `std/time` 的 `wall_elapsed_str` 输出匹配 `^[0-9]+\.[0-9]{3}s$`。
//!
//! 时间值不确定，不锁死具体毫秒；只断言区间、单调性与格式。没有 C 编译器时原生两档跳过
//! （与 `fs_ok.rs` 同一约定）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

const PROBE: &str = r#"
extern fn clock(): int64

function main(): int
  local a = time_ms();
  local b = time_ms();
  print("t1: " .. to_string(a));
  print("t2: " .. to_string(b));
  print("mono: " .. to_string(b >= a));
  local c = clock();
  print("clock: " .. to_string(c));
  return 0
end
"#;

/// `wall_elapsed_str` 探针（写到临时文件后经 loader 展开 import）。
const WALL_PROBE: &str = r#"
import "__TIME_LM__"

function main(): int
  local t0 = wall_now();
  print("wall: " .. wall_elapsed_str(t0));
  return 0
end
"#;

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

fn run_interp(prog: &lumen::ast::Program) -> Result<String, String> {
    lumen::interp::run_capture(prog, Vec::new())
        .map(|(_code, out)| out)
        .map_err(|e| e.to_string())
}

/// 编译并运行一个 C 后端产物。`fast = true` 走默认 C 后端（多段），`false` 走 `--legacy` 单 TU。
fn run_native(
    prog: &lumen::ast::Program,
    tmp: &Path,
    name: &str,
    fast: bool,
) -> Result<String, String> {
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
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 从输出行里取 `key: <整数>` 的整数；找不到返回 Err。
fn parse_int_line<'a>(out: &'a str, key: &str) -> Result<i64, String> {
    let prefix = format!("{}: ", key);
    let line = out
        .lines()
        .find(|l| l.starts_with(&prefix))
        .ok_or_else(|| format!("输出缺少行 `{}`", prefix))?;
    line[prefix.len()..]
        .trim()
        .parse::<i64>()
        .map_err(|e| format!("`{}` 不是整数：{}", line.trim(), e))
}

/// 校验 `^[0-9]+\.[0-9]{3}s$`：整数部分至少一位数字，小数点后恰好三位数字，后缀 `s`。
fn valid_elapsed(s: &str) -> bool {
    let s = s.trim();
    let Some(rest) = s.strip_suffix('s') else {
        return false;
    };
    let mut parts = rest.split('.');
    let int_part = match parts.next() {
        Some(x) => x,
        None => return false,
    };
    let frac_part = match parts.next() {
        Some(x) => x,
        None => return false,
    };
    if parts.next().is_some() {
        return false;
    }
    if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    frac_part.len() == 3 && frac_part.bytes().all(|b| b.is_ascii_digit())
}

#[test]
fn time_ms_and_clock_four_modes() {
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_time_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let mut fails: Vec<String> = Vec::new();

    // ---- ①②④ 解释档 ----
    let prog = match lumen::parse_program(PROBE) {
        Ok(p) => p,
        Err(e) => panic!("探针语法本应通过：{}", e.msg),
    };
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        fails.push(format!("探针类型检查失败:\n{}", msgs.join("\n")));
    }

    let before = epoch_ms();
    let interp = match run_interp(&prog) {
        Ok(o) => o,
        Err(e) => {
            fails.push(format!("解释档失败: {}", e));
            String::new()
        }
    };
    let after = epoch_ms();

    let t1 = parse_int_line(&interp, "t1");
    let t2 = parse_int_line(&interp, "t2");
    if let (Ok(t1), Ok(t2)) = (t1, t2) {
        if !(before <= t1 && t1 <= after) {
            fails.push(format!("解释档 t1={} 不在 [{}, {}] 区间", t1, before, after));
        }
        if !(before <= t2 && t2 <= after) {
            fails.push(format!("解释档 t2={} 不在 [{}, {}] 区间", t2, before, after));
        }
        // ② 单调不减
        if t2 < t1 {
            fails.push(format!("解释档单调性不成立：t2={} < t1={}", t2, t1));
        }
    } else {
        fails.push(format!("解释档时间解析失败：\n{}", interp));
    }
    // ④ 解释档 clock 可调用且非负
    match parse_int_line(&interp, "clock") {
        Ok(c) => {
            if c < 0 {
                fails.push(format!("解释档 clock() 返回负值: {}", c));
            }
        }
        Err(e) => fails.push(format!("解释档 clock 调用失败: {}", e)),
    }

    // ---- ③ 默认 C 后端 / --legacy 后端 ----
    if cc.is_some() {
        for (fast, label) in [(true, "fast"), (false, "legacy")] {
            let nb = epoch_ms();
            let native = match run_native(&prog, &tmp, "time_probe", fast) {
                Ok(o) => o,
                Err(e) => {
                    fails.push(format!("  [{}]: 编译档失败 {}", label, e));
                    continue;
                }
            };
            let na = epoch_ms();
            match (parse_int_line(&native, "t1"), parse_int_line(&native, "t2")) {
                (Ok(t1), Ok(t2)) => {
                    if !(nb <= t1 && t1 <= na) {
                        fails.push(format!("  [{}]: t1={} 不在 [{}, {}] 区间", label, t1, nb, na));
                    }
                    if !(nb <= t2 && t2 <= na) {
                        fails.push(format!("  [{}]: t2={} 不在 [{}, {}] 区间", label, t2, nb, na));
                    }
                }
                _ => fails.push(format!("  [{}]: 原生档时间解析失败：\n{}", label, native)),
            }
        }
    }

    // ---- ⑤ std/time 的 wall_elapsed_str 格式 ----
    let time_lm = root().join("std").join("time.lm");
    let wall_src = WALL_PROBE.replace("__TIME_LM__", &time_lm.to_string_lossy());
    let wall_file = tmp.join("wall_probe.lm");
    fs::write(&wall_file, &wall_src).unwrap();
    let wall_prog: Option<lumen::ast::Program> =
        match lumen::loader::load(&[wall_file.to_string_lossy().to_string()]) {
            Ok(p) => Some(p),
            Err(e) => {
                fails.push(format!("载入 wall 探针失败: {}", e));
                None
            }
        };
    if let Some(wall_prog) = wall_prog {
        let errs = lumen::checker::check(&wall_prog);
        if !errs.is_empty() {
            let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
            fails.push(format!("wall 探针类型检查失败:\n{}", msgs.join("\n")));
        } else {
            let wall_interp = match run_interp(&wall_prog) {
                Ok(o) => o,
                Err(e) => {
                    fails.push(format!("解释档 wall 探针失败: {}", e));
                    String::new()
                }
            };
            match wall_interp
                .lines()
                .find(|l| l.starts_with("wall: "))
                .ok_or("解释档缺少 wall 输出行")
            {
                Ok(line) => {
                    let value = line["wall: ".len()..].trim();
                    if !valid_elapsed(value) {
                        fails.push(format!("解释档 wall_elapsed_str 格式非法: `{}`", value));
                    }
                }
                Err(e) => fails.push(format!("解释档 wall: {}", e)),
            }
            if cc.is_some() {
                for (fast, label) in [(true, "fast"), (false, "legacy")] {
                    let native = match run_native(&wall_prog, &tmp, "wall_probe", fast) {
                        Ok(o) => o,
                        Err(e) => {
                            fails.push(format!("  [{}]: wall 编译档失败 {}", label, e));
                            continue;
                        }
                    };
                    match native
                        .lines()
                        .find(|l| l.starts_with("wall: "))
                        .ok_or("缺少 wall 输出行")
                    {
                        Ok(line) => {
                            let value = line["wall: ".len()..].trim();
                            if !valid_elapsed(value) {
                                fails.push(format!(
                                    "  [{}]: wall_elapsed_str 格式非法: `{}`",
                                    label, value
                                ));
                            }
                        }
                        Err(e) => fails.push(format!("  [{}]: {}", label, e)),
                    }
                }
            }
        }
    }

    let _ = fs::remove_dir_all(&tmp);
    assert!(fails.is_empty(), "{} 个用例不一致：\n{}", fails.len(), fails.join("\n"));
}
