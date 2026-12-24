//! `std/json.lm` 解析侧 API（S35）三档对拍与边界断言。
//!
//! 覆盖 P3 / S35 新增的解析侧函数：
//!
//! - `json_valid`：合法文档（对象 / 数组 / 字符串 / 整数 / 浮点 / 布尔 / null /
//!   嵌套 / 首尾空白 / 负号 / 指数）与全部非法边界（空串、纯空白、未闭合对象 /
//!   数组 / 字符串、尾随逗号、前导零、尾随小数点、指数缺数字、`+1`、`.5`、
//!   孤立代理、尾随垃圾、字符串内控制字符等）；
//! - `json_error`：合法返回空串，非法返回「字节偏移 + 原因」；
//! - `json_type`：六种类型判定，路径不存在返回 ""；
//! - `json_get_raw`：字符串保留引号、对象保留花括号、数组保留方括号；
//! - `json_get_string`：普通串 / 转义 / `\uXXXX` / 代理对解码；类型不符返回 ""；
//! - `json_get_int` / `json_get_float` / `json_get_bool`：取值与类型不符兜底；
//! - `json_len`：数组 / 对象成员数，非容器返回 0；
//! - `json_keys`：键按首次出现顺序返回，重复键去重；非对象返回空表；
//! - 路径导航：根 "" / "$"、`a.b[2].c` 下钻、下标越界、对象用下标、数组用键、
//!   叶子继续下钻；重复键后者覆盖。
//! - 嵌套上限：200 层合法，250 层优雅判非法（不崩）。
//!
//! 同一 Lumen 程序分别在解释档（`run_capture`）、默认 C 后端（`generate_fast`）、
//! `--legacy` 单 TU 后端（`generate`）运行，三档 stdout 逐字节一致；关键行逐行断言。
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

/// 载入示例（展开 import、解析模块私有改名），并跑类型检查；有错直接失败。
fn load_checked(src: &str, tmp: &Path, name: &str) -> Result<lumen::ast::Program, String> {
    let entry = tmp.join(format!("{}.lm", name));
    fs::write(&entry, src).unwrap();
    let prog = lumen::loader::load_with_deps(
        &[entry.to_string_lossy().to_string()],
        &[std_dir()],
    )?;
    let errs = lumen::checker::check(&prog);
    if !errs.is_empty() {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        return Err(format!("类型检查失败：\n{}", msgs.join("\n")));
    }
    Ok(prog)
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

/// 测试程序：覆盖解析侧全部函数的合法路径、类型不符与语法边界。
const PROGRAM: &str = r#"
import "json.lm"

function main(): int
  -- ===== json_valid：合法文档 =====
  local obj = "{\"name\":\"wei chen\",\"age\":25,\"score\":9.5,\"ok\":true,\"tags\":[\"x\",\"y\"],\"meta\":{\"n\":3},\"emo\":\"\\uD83D\\uDE00\"}";
  print("valid obj", json_valid(obj));
  print("valid arr", json_valid("[1, 2, 3]"));
  print("valid str", json_valid("\"hello\""));
  print("valid int", json_valid("42"));
  print("valid neg num", json_valid("-17"));
  print("valid float", json_valid("9.5"));
  print("valid exp", json_valid("1.5e3"));
  print("valid true", json_valid("true"));
  print("valid false", json_valid("false"));
  print("valid null", json_valid("null"));
  print("valid nested", json_valid("[[1, {\"a\": [true, null]}]]"));
  print("valid pad", json_valid("  {\"a\": [1, 2]}  "));
  print("valid empty str", json_valid("\"\""));

  -- ===== json_valid：非法边界 =====
  print("invalid empty", json_valid(""));
  print("invalid ws", json_valid("   "));
  print("invalid brace", json_valid("{"));
  print("invalid brace close", json_valid("}"));
  print("invalid arr", json_valid("[1,"));
  print("invalid str", json_valid("\"abc"));
  print("invalid obj", json_valid("{\"a\":}"));
  print("invalid trail arr", json_valid("[1,2,]"));
  print("invalid trail obj", json_valid("{\"a\":1,}"));
  print("invalid lead zero", json_valid("01"));
  print("invalid dot end", json_valid("1."));
  print("invalid exp end", json_valid("1e"));
  print("invalid plus", json_valid("+1"));
  print("invalid dot lead", json_valid(".5"));
  print("invalid neg only", json_valid("-"));
  print("invalid exp plus", json_valid("1e+"));
  print("invalid tru", json_valid("tru"));
  print("invalid truex", json_valid("truex"));
  print("invalid num key", json_valid("{1:2}"));
  print("invalid no comma", json_valid("[1 2]"));
  print("invalid u short", json_valid("\"\\u\""));
  print("invalid lone hi", json_valid("\"\\uD83D\""));
  print("invalid lone lo", json_valid("\"\\uDE00\""));
  print("invalid garbage", json_valid("1 2"));
  local ctrl_str = "\"a" .. chr(9) .. "b\"";
  print("invalid ctrl", json_valid(ctrl_str));
  print("invalid dup elem", json_valid("[1,,2]"));

  -- ===== json_error：偏移 + 原因 =====
  print("err empty", json_error(""));
  print("err brace", json_error("{"));
  print("err str", json_error("\"abc"));
  print("err lead zero", json_error("01"));
  print("err dot end", json_error("1."));
  print("err exp end", json_error("1e"));
  print("err garbage", json_error("1 2"));
  print("err valid", "[" .. json_error("null") .. "]");

  -- ===== json_type =====
  print("type obj", json_type(obj, ""));
  print("type arr", json_type(obj, "tags"));
  print("type str", json_type(obj, "name"));
  print("type num", json_type(obj, "age"));
  print("type bool", json_type(obj, "ok"));
  print("type null", json_type("{\"x\":null}", "x"));
  print("type missing", "[" .. json_type(obj, "nope") .. "]");

  -- ===== json_get_raw =====
  print("raw str", json_get_raw(obj, "name"));
  print("raw obj", json_get_raw(obj, "meta"));
  print("raw arr", json_get_raw(obj, "tags"));

  -- ===== json_get_string：解码 =====
  print("get str", json_get_string(obj, "name"));
  local esc = "\"a\\b\\f\\/\\\\\\n\\r\\t\"";
  print("get esc raw", json_get_raw(esc, ""));
  local esc_dec = json_get_string(esc, "");
  local eq = 0;
  local es = "";
  while eq < #esc_dec do
    es = es .. " " .. to_string(char_at(esc_dec, eq));
    eq = eq + 1
  end;
  print("get esc bytes", es);
  local u_dec = json_get_string("\"\\u4e2d\\u6587\"", "");
  local uq = 0;
  local us = "";
  while uq < #u_dec do
    us = us .. " " .. to_string(char_at(u_dec, uq));
    uq = uq + 1
  end;
  print("get u bytes", us);
  print("get u", u_dec);
  print("get emo", json_get_string(obj, "emo"));
  print("get str mismatch", "[" .. json_get_string(obj, "age") .. "]");
  if has_error() == 1 then print("e-str", last_error()); clear_error() end;

  -- ===== json_get_int =====
  print("get age", json_get_int(obj, "age"));
  print("get neg", json_get_int("-17", ""));
  print("get int mismatch", json_get_int(obj, "name"));
  if has_error() == 1 then print("e-int-str", last_error()); clear_error() end;
  print("get int float", json_get_int(obj, "score"));
  if has_error() == 1 then print("e-int-float", last_error()); clear_error() end;
  print("get int missing", json_get_int(obj, "nope"));
  if has_error() == 1 then print("e-int-miss", last_error()); clear_error() end;

  -- ===== json_get_float =====
  print("get score", json_get_float(obj, "score"));
  print("get fint", json_get_float("42", ""));
  print("get float mismatch", json_get_float(obj, "name"));
  if has_error() == 1 then print("e-float", last_error()); clear_error() end;

  -- ===== json_get_bool =====
  print("get ok", json_get_bool(obj, "ok"));
  print("get no", json_get_bool("{\"x\":false}", "x"));
  print("get bool mismatch", json_get_bool(obj, "age"));
  if has_error() == 1 then print("e-bool", last_error()); clear_error() end;

  -- ===== json_len =====
  print("len arr", json_len(obj, "tags"));
  print("len obj", json_len(obj, ""));
  print("len nonobj", json_len(obj, "name"));
  if has_error() == 1 then print("e-len", last_error()); clear_error() end;

  -- ===== json_keys =====
  local ks = json_keys(obj, "");
  print("keys count", #ks);
  local ki = 0;
  while ki < #ks do
    print("keys item", ki, ks[ki]);
    ki = ki + 1
  end;
  local empty_keys = json_keys("[1,2]", "");
  print("keys nonobj", #empty_keys);
  if has_error() == 1 then print("e-keys", last_error()); clear_error() end;

  -- ===== 路径导航 =====
  print("path root $", json_type(obj, "$"));
  print("path nested", json_get_int("{\"a\":{\"b\":[true,{\"c\":7}]}}", "a.b[1].c"));
  print("path oob", json_get_int(obj, "tags[9]"));
  if has_error() == 1 then print("e-oob", last_error()); clear_error() end;
  print("path idx obj", json_get_int(obj, "name[0]"));
  if has_error() == 1 then print("e-idx-obj", last_error()); clear_error() end;
  print("path name arr", json_get_int(obj, "tags.x"));
  if has_error() == 1 then print("e-name-arr", last_error()); clear_error() end;
  print("path leaf", json_get_int(obj, "age.x"));
  if has_error() == 1 then print("e-leaf", last_error()); clear_error() end;

  -- ===== 重复键：后者覆盖，键去重 =====
  local dup = "{\"a\":1,\"a\":2}";
  print("dup latter", json_get_int(dup, "a"));
  local dk = json_keys(dup, "");
  print("dup keys count", #dk);
  local di = 0;
  while di < #dk do
    print("dup keys item", dk[di]);
    di = di + 1
  end;

  -- ===== 深嵌套：200 层合法，250 层优雅判非法 =====
  local deep = "";
  local k = 0;
  while k < 200 do
    deep = deep .. "[";
    k = k + 1
  end;
  k = 0;
  while k < 200 do
    deep = deep .. "]";
    k = k + 1
  end;
  print("deep 200", json_valid(deep));
  local deep2 = "";
  k = 0;
  while k < 250 do
    deep2 = deep2 .. "[";
    k = k + 1
  end;
  k = 0;
  while k < 250 do
    deep2 = deep2 .. "]";
    k = k + 1
  end;
  print("deep 250", json_valid(deep2));
  print("deep 250 msg", json_error(deep2));
  return 0
end
"#;

/// 关键断言行：标签 + 期望片段，三档都必须出现。
const CHECKS: &[&str] = &[
    "valid obj\ttrue",
    "valid arr\ttrue",
    "valid str\ttrue",
    "valid int\ttrue",
    "valid neg num\ttrue",
    "valid float\ttrue",
    "valid exp\ttrue",
    "valid true\ttrue",
    "valid false\ttrue",
    "valid null\ttrue",
    "valid nested\ttrue",
    "valid pad\ttrue",
    "valid empty str\ttrue",
    "invalid empty\tfalse",
    "invalid ws\tfalse",
    "invalid brace\tfalse",
    "invalid brace close\tfalse",
    "invalid arr\tfalse",
    "invalid str\tfalse",
    "invalid obj\tfalse",
    "invalid trail arr\tfalse",
    "invalid trail obj\tfalse",
    "invalid lead zero\tfalse",
    "invalid dot end\tfalse",
    "invalid exp end\tfalse",
    "invalid plus\tfalse",
    "invalid dot lead\tfalse",
    "invalid neg only\tfalse",
    "invalid exp plus\tfalse",
    "invalid tru\tfalse",
    "invalid truex\tfalse",
    "invalid num key\tfalse",
    "invalid no comma\tfalse",
    "invalid u short\tfalse",
    "invalid lone hi\tfalse",
    "invalid lone lo\tfalse",
    "invalid garbage\tfalse",
    "invalid ctrl\tfalse",
    "invalid dup elem\tfalse",
    "err empty\t字节偏移 0：缺 JSON 值",
    "err brace\t字节偏移 0：对象未闭合",
    "err str\t字节偏移 0：字符串未闭合",
    "err lead zero\t字节偏移 1：非法数字：前导零",
    "err dot end\t字节偏移 1：非法数字：小数点后缺数字",
    "err exp end\t字节偏移 1：非法数字：指数缺数字",
    "err garbage\t字节偏移 2：尾随垃圾（JSON 值之后还有内容）",
    "err valid\t[]",
    "type obj\tobject",
    "type arr\tarray",
    "type str\tstring",
    "type num\tnumber",
    "type bool\tbool",
    "type null\tnull",
    "type missing\t[]",
    "raw str\t\"wei chen\"",
    "raw obj\t{\"n\":3}",
    "raw arr\t[\"x\",\"y\"]",
    "get str\twei chen",
    "get esc bytes\t 97 8 12 47 92 10 13 9",
    "get u bytes\t 228 184 173 230 150 135",
    "get u\t中文",
    "get emo\t😀",
    "get str mismatch\t[]",
    "get age\t25",
    "get neg\t-17",
    "get int mismatch\t0",
    "get int float\t0",
    "get int missing\t0",
    "get score\t9.5",
    "get fint\t42",
    "get float mismatch\t0",
    "get ok\ttrue",
    "get no\tfalse",
    "get bool mismatch\tfalse",
    "len arr\t2",
    "len obj\t7",
    "len nonobj\t0",
    "keys count\t7",
    "keys item\t0\tname",
    "keys item\t1\tage",
    "keys item\t2\tscore",
    "keys item\t3\tok",
    "keys item\t4\ttags",
    "keys item\t5\tmeta",
    "keys item\t6\temo",
    "keys nonobj\t0",
    "path root $\tobject",
    "path nested\t7",
    "path oob\t0",
    "path idx obj\t0",
    "path name arr\t0",
    "path leaf\t0",
    "dup latter\t2",
    "dup keys count\t1",
    "dup keys item\ta",
    "deep 200\ttrue",
    "deep 250\tfalse",
];

#[test]
fn stdlib_json_parse_three_modes_agree() {
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_json_parse_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let prog = match load_checked(PROGRAM, &tmp, "json_parse") {
        Ok(p) => p,
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp);
            panic!("载入 / 类型检查失败：\n{}", e);
        }
    };

    let (interp_code, interp) = run_interp(&prog).expect("解释档运行失败");
    assert_eq!(interp_code, 0, "解释档退出码应为 0\n输出：\n{}", interp);

    for line in CHECKS {
        assert!(
            interp.contains(line),
            "解释档缺少行 `{}`\n实际输出：\n{}",
            line, interp
        );
    }

    if cc.is_none() {
        let _ = fs::remove_dir_all(&tmp);
        return; // 缺 C 编译器跳过原生两档，不算失败
    }

    for (fast, label) in [(true, "fast"), (false, "legacy")] {
        let (code, out) = run_native(&prog, &tmp, "json_parse", fast)
            .unwrap_or_else(|e| panic!("编译档 [{}] 运行失败：{}", label, e));
        assert_eq!(
            code, 0,
            "编译档 [{}] 退出码应为 0\n输出：\n{}",
            label, out
        );
        for line in CHECKS {
            assert!(
                out.contains(line),
                "编译档 [{}] 缺少行 `{}`\n实际输出：\n{}",
                label, line, out
            );
        }
        assert_eq!(
            interp, out,
            "编译档 [{}] 与解释档输出不一致\n--- 解释档 ---\n{}--- {} ---\n{}",
            label, interp, label, out
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}
