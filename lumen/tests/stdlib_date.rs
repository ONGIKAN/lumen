//! 标准库新增 `std/date.lm`（epoch 毫秒 ↔ 日历 / 星期 / 格式化）双档对拍与边界断言。
//!
//! - 测试程序在临时目录自构造固定入参（固定 epoch 毫秒与固定字符串），不读取运行环境，
//!   分别在解释档（`run_capture`）与 C 后端（`generate_fast` + `cc`）运行，
//!   断言解释档输出 == 编译档输出，逐字节一致；并对每个形状断言关键行。
//! - 覆盖形状：闰年 2000 / 1900 / 2024、月末 2 月 / 12 月、跨年秒跨、1970 前 `-1`、
//!   2026-12-29 06:00:00 往返、纪元锚点周几（1970-01-01 周四）、星期中英文名、
//!   自定义格式占位符、非法日期（2 月 30 / 月 13 / 非日期文本）解析失败返回 -1、
//!   闰年日 2000-02-29 合法、1900-02-29 非法、仅日期形态解析。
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

/// 各形状的期望关键行（制表符分隔）。
const EXPECTED_LINES: &[&str] = &[
    // 1. 闰年：2000 是、1900 否、2024 是
    "s1\ttrue",
    "s2\tfalse",
    "s3\ttrue",
    // 2. 月末天数：2000-02 29、1900-02 28、2024-12 31
    "s4\t29",
    "s5\t28",
    "s6\t31",
    // 3. 纪元锚点：1970-01-01 00:00:00，周四（序号 4）
    "s7\t1970-01-01 00:00:00",
    "s8\t4",
    "s9\tThu",
    "s10\t周四",
    // 4. 1970 之前：-1 → 1969-12-31 23:59:59.999，周三（序号 3）
    "s11\t1969-12-31 23:59:59",
    "s12\t1969",
    "s13\t12",
    "s14\t31",
    "s15\t23",
    "s16\t59",
    "s17\t59",
    "s18\t999",
    "s19\t3",
    "s20\tWed",
    // 5. 2026-12-29 06:00:00 解析往返，周二
    "s21\t2026-12-29 06:00:00",
    "s22\tTue",
    "s23\t周二",
    // 6. 仅日期形态：1969-12-31 00:00:00
    "s24\t1969-12-31 00:00:00",
    // 7. 自定义格式占位符 YYYY MM DD hh mm ss SSS
    "s25\t2026/12/29 06:00:00.000",
    // 8. 民用日历天数：1970-01-01 = 0
    "s26\t0",
    // 9. 跨年：2023-12-31 23:59:59 加 1 秒 → 2024-01-01 00:00:00
    "s27\t2023-12-31 23:59:59",
    "s28\t2024-01-01 00:00:00",
    // 10. 闰年日 2000-02-29 合法往返；1900-02-29 非法
    "s29\t2000-02-29 12:30:45",
    "s30\t-1",
    // 11. 非法解析：2 月 30 / 月 13 / 非日期文本
    "s31\t-1",
    "s32\t-1",
    "s33\t-1",
];

#[test]
fn stdlib_date_two_modes_match() {
    let cc = find_cc();
    let date_path = root().join("std").join("date.lm");
    assert!(date_path.exists(), "std/date.lm 不存在");

    let tmp = std::env::temp_dir().join(format!("lumen_stddate_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let case_path = tmp.join("date_case.lm");

    let source = format!(
        r#"
import "{date_path}"

function main(): int
  -- 闰年
  print("s1", to_string(dt_is_leap(2000)));
  print("s2", to_string(dt_is_leap(1900)));
  print("s3", to_string(dt_is_leap(2024)));
  -- 月末天数
  print("s4", to_string(dt_days_in_month(2000, 2)));
  print("s5", to_string(dt_days_in_month(1900, 2)));
  print("s6", to_string(dt_days_in_month(2024, 12)));
  -- 纪元锚点
  print("s7", dt_format_iso(0));
  print("s8", to_string(dt_weekday(0)));
  print("s9", dt_weekday_name_en(0));
  print("s10", dt_weekday_name_cn(0));
  -- 1970 前：-1
  print("s11", dt_format_iso(-1));
  print("s12", to_string(dt_year_of(-1)));
  print("s13", to_string(dt_month_of(-1)));
  print("s14", to_string(dt_day_of(-1)));
  print("s15", to_string(dt_hour_of(-1)));
  print("s16", to_string(dt_minute_of(-1)));
  print("s17", to_string(dt_second_of(-1)));
  print("s18", to_string(dt_millis_of(-1)));
  print("s19", to_string(dt_weekday(-1)));
  print("s20", dt_weekday_name_en(-1));
  -- 2026-12-29 06:00:00 往返
  local a = dt_parse_iso("2026-12-29 06:00:00");
  print("s21", dt_format_iso(a));
  print("s22", dt_weekday_name_en(a));
  print("s23", dt_weekday_name_cn(a));
  -- 仅日期形态
  local b = dt_parse_iso("1969-12-31");
  print("s24", dt_format_iso(b));
  -- 自定义格式
  print("s25", dt_format(a, "YYYY/MM/DD hh:mm:ss.SSS"));
  -- 民用日历天数
  print("s26", to_string(dt_days_from_civil(1970, 1, 1)));
  -- 跨年：2023-12-31 23:59:59 + 1000ms
  local c = dt_parse_iso("2023-12-31 23:59:59");
  print("s27", dt_format_iso(c));
  print("s28", dt_format_iso(c + 1000));
  -- 闰年日合法 / 平年 2 月 29 非法
  local d = dt_parse_iso("2000-02-29 12:30:45");
  print("s29", dt_format_iso(d));
  local e = dt_parse_iso("1900-02-29");
  print("s30", to_string(e));
  -- 非法解析
  local f1 = dt_parse_iso("2026-02-30");
  print("s31", to_string(f1));
  local f2 = dt_parse_iso("2026-13-01");
  print("s32", to_string(f2));
  local f3 = dt_parse_iso("not a date");
  print("s33", to_string(f3));
  return 0
end
"#,
        date_path = date_path.to_string_lossy()
    );
    fs::write(&case_path, source).unwrap();

    let prog = load_checked(&case_path).expect("date 测试程序载入失败");

    // 解释档
    let interp = run_interp(&prog).expect("解释档运行失败");
    for line in EXPECTED_LINES {
        assert!(
            interp.contains(line),
            "解释档 date 缺少边界行 `{}`\n实际输出：\n{}",
            line,
            interp
        );
    }

    // C 后端档：缺 C 编译器时跳过本档比对（不算失败）
    if let Some(_) = cc {
        let native = run_native(&prog, &tmp, "date_case").expect("编译档运行失败");
        assert_eq!(
            native, interp,
            "date 解释档与编译档输出不一致\n--- 解释 ---\n{}--- 编译 ---\n{}",
            interp, native
        );
        for line in EXPECTED_LINES {
            assert!(
                native.contains(line),
                "编译档 date 缺少边界行 `{}`\n实际输出：\n{}",
                line,
                native
            );
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}
