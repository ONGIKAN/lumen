//! `std/string.lm` 码点（UTF-8 字符）API 三档对拍与边界断言。
//!
//! 覆盖 P3 / S32 新增的六个函数：
//!
//! - `utf8_len`：中文（3 字节）与 4 字节 emoji 的码点计数；
//! - `char_substr`：首 / 中 / 尾 / 整串码点区间切片，以及越界三档（负 lo / hi 超长 / lo > hi）；
//! - `truncate_chars`：中文串与「ASCII + 4 字节 emoji」串截断后不切出半个字符，
//!   断言字节长度正确且 `utf8_valid` 为真；超长 n 原样返回；负 n 走错误槽；
//! - `utf8_valid`：截断多字节序列、超长编码（2/3 字节）、代理区（U+D800 / U+DFFF）、
//!   码点 > U+10FFFF、裸续字节全部判 false；合法串判 true；
//! - `split_lines`：`\r\n` 归一、空串、末尾换行（含 `\r\n` 末尾）三种形状；
//! - `replace_all`：非重叠从左到右替换、找不到原样返回、空 `from` 走错误槽并原样返回。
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

/// 测试程序：覆盖六个码点 API 的正常路径与全部错误边界。
const PROGRAM: &str = r#"
import "string.lm"

function main(): int
  -- ===== utf8_len：空串 / 中文 3 字节 / 4 字节 emoji / 混合串 =====
  print("len empty", utf8_len(""));
  print("len zh", utf8_len("中文abc"));
  local emo = chr(0xF0) .. chr(0x9F) .. chr(0x98) .. chr(0x80);
  local s_emo = "a" .. emo .. "b";
  print("len emoji", utf8_len(s_emo));
  print("len zh emoji", utf8_len("你好，世界" .. emo));

  -- ===== char_substr：首 / 中 / 尾 / 整串 / emoji 边界 =====
  print("sub 0..1", char_substr("中文abc", 0, 1));
  print("sub 1..3", char_substr("中文abc", 1, 3));
  print("sub 3..5", char_substr("中文abc", 3, 5));
  print("sub 0..5", char_substr("中文abc", 0, 5));
  print("sub emoji", char_substr(s_emo, 1, 2));
  print("sub emoji len", utf8_len(char_substr(s_emo, 1, 2)));

  -- char_substr 错误边界：负 lo / hi 超长 / lo > hi
  local e1 = char_substr("中文abc", -1, 2);
  print("sub neg lo", "[" .. e1 .. "]");
  if has_error() == 1 then
    print("sub neg lo err", last_error());
    clear_error()
  end;
  local e2 = char_substr("中文abc", 0, 99);
  print("sub hi big", "[" .. e2 .. "]");
  if has_error() == 1 then
    print("sub hi big err", last_error());
    clear_error()
  end;
  local e3 = char_substr("中文abc", 3, 1);
  print("sub lo hi", "[" .. e3 .. "]");
  if has_error() == 1 then
    print("sub lo hi err", last_error());
    clear_error()
  end;

  -- ===== truncate_chars：中文 / emoji 截断不切半字符；超长原样；负 n 报错 =====
  local t1 = truncate_chars("中文abc", 2);
  print("tr zh 2", t1);
  print("tr zh 2 bytes", len(t1));
  print("tr zh 2 valid", utf8_valid(t1));
  local t2 = truncate_chars(s_emo, 2);
  print("tr emoji 2", t2);
  print("tr emoji 2 bytes", len(t2));
  print("tr emoji 2 valid", utf8_valid(t2));
  local t3 = truncate_chars("中文abc", 99);
  print("tr big", t3);
  local t4 = truncate_chars("中文abc", -1);
  print("tr neg", "[" .. t4 .. "]");
  if has_error() == 1 then
    print("tr neg err", last_error());
    clear_error()
  end;

  -- ===== utf8_valid：合法串 =====
  print("valid empty", utf8_valid(""));
  print("valid zh", utf8_valid("中文abc"));
  print("valid emoji", utf8_valid(s_emo));

  -- 非法序列全部用 chr() 拼字节（源码本身必须是合法 UTF-8）
  local bad_trunc2 = chr(0xC3);
  local bad_trunc3 = chr(0xE4) .. chr(0xB8);
  local bad_overlong2 = chr(0xC0) .. chr(0x80);
  local bad_overlong3 = chr(0xE0) .. chr(0x80) .. chr(0x80);
  local bad_surrogate1 = chr(0xED) .. chr(0xA0) .. chr(0x80);
  local bad_surrogate2 = chr(0xED) .. chr(0xBF) .. chr(0xBF);
  local bad_too_big = chr(0xF4) .. chr(0x90) .. chr(0x80) .. chr(0x80);
  local bad_bare_cont = chr(0x80);
  print("valid trunc2", utf8_valid(bad_trunc2));
  print("valid trunc3", utf8_valid(bad_trunc3));
  print("valid overlong2", utf8_valid(bad_overlong2));
  print("valid overlong3", utf8_valid(bad_overlong3));
  print("valid surrogate1", utf8_valid(bad_surrogate1));
  print("valid surrogate2", utf8_valid(bad_surrogate2));
  print("valid too big", utf8_valid(bad_too_big));
  print("valid bare cont", utf8_valid(bad_bare_cont));

  -- ===== split_lines：\r\n 归一 / 空串 / 末尾换行 =====
  local l1 = split_lines("a\nb\nc");
  print("lines plain", #l1);
  local j1 = 0;
  while j1 < #l1 do
    print("[plain]", j1, "[" .. l1[j1] .. "]");
    j1 = j1 + 1
  end;
  local l2 = split_lines("a\r\nb\r\nc");
  print("lines crlf", #l2);
  local j2 = 0;
  while j2 < #l2 do
    print("[crlf]", j2, "[" .. l2[j2] .. "]");
    j2 = j2 + 1
  end;
  local l3 = split_lines("");
  print("lines empty", #l3);
  local j3 = 0;
  while j3 < #l3 do
    print("[empty]", j3, "[" .. l3[j3] .. "]");
    j3 = j3 + 1
  end;
  local l4 = split_lines("line\n");
  print("lines trailing", #l4);
  local j4 = 0;
  while j4 < #l4 do
    print("[trailing]", j4, "[" .. l4[j4] .. "]");
    j4 = j4 + 1
  end;
  local l5 = split_lines("a\r\n");
  print("lines crlf trailing", #l5);
  local j5 = 0;
  while j5 < #l5 do
    print("[crlf-tail]", j5, "[" .. l5[j5] .. "]");
    j5 = j5 + 1
  end;

  -- ===== replace_all：非重叠左到右 / 找不到原样 / 空 from 报错 =====
  print("rep aaa", replace_all("aaa", "a", "x"));
  print("rep aa", replace_all("aaa", "aa", "x"));
  print("rep abab", replace_all("ababab", "ab", "-"));
  print("rep miss", replace_all("hello world", "xyz", "!"));
  print("rep zh", replace_all("中文中文", "中文", "X"));
  local r0 = replace_all("abc", "", "X");
  print("rep empty from", r0);
  if has_error() == 1 then
    print("rep empty from err", last_error());
    clear_error()
  end;
  return 0
end
"#;

/// 关键断言行：标签 + 期望片段，三档都必须出现。
const CHECKS: &[&str] = &[
    "len empty\t0",
    "len zh\t5",
    "len emoji\t3",
    "len zh emoji\t6",
    "sub 0..1\t中",
    "sub 1..3\t文a",
    "sub 3..5\tbc",
    "sub 0..5\t中文abc",
    "sub emoji len\t1",
    "sub neg lo\t[]",
    "sub neg lo err\tchar_substr: 码点区间越界",
    "sub hi big\t[]",
    "sub hi big err\tchar_substr: 码点区间越界",
    "sub lo hi\t[]",
    "sub lo hi err\tchar_substr: 码点区间越界",
    "tr zh 2\t中文",
    "tr zh 2 bytes\t6",
    "tr zh 2 valid\ttrue",
    "tr emoji 2 bytes\t5",
    "tr emoji 2 valid\ttrue",
    "tr big\t中文abc",
    "tr neg\t[]",
    "tr neg err\ttruncate_chars: 长度不能为负",
    "valid empty\ttrue",
    "valid zh\ttrue",
    "valid emoji\ttrue",
    "valid trunc2\tfalse",
    "valid trunc3\tfalse",
    "valid overlong2\tfalse",
    "valid overlong3\tfalse",
    "valid surrogate1\tfalse",
    "valid surrogate2\tfalse",
    "valid too big\tfalse",
    "valid bare cont\tfalse",
    "lines plain\t3",
    "[plain]\t0\t[a]",
    "[plain]\t1\t[b]",
    "[plain]\t2\t[c]",
    "lines crlf\t3",
    "[crlf]\t0\t[a]",
    "[crlf]\t1\t[b]",
    "[crlf]\t2\t[c]",
    "lines empty\t1",
    "[empty]\t0\t[]",
    "lines trailing\t2",
    "[trailing]\t0\t[line]",
    "[trailing]\t1\t[]",
    "lines crlf trailing\t2",
    "[crlf-tail]\t0\t[a]",
    "[crlf-tail]\t1\t[]",
    "rep aaa\txxx",
    "rep aa\txa",
    "rep abab\t---",
    "rep miss\thello world",
    "rep zh\tXX",
    "rep empty from\tabc",
    "rep empty from err\treplace_all: 查找串不能为空",
];

#[test]
fn stdlib_string_utf8_three_modes_agree() {
    let cc = find_cc();
    let tmp = std::env::temp_dir().join(format!("lumen_str_utf8_{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();

    let prog = match load_checked(PROGRAM, &tmp, "string_utf8") {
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
        let (code, out) = run_native(&prog, &tmp, "string_utf8", fast)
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
