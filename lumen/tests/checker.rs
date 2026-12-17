//! 类型检查器用例：每条反例必须被拦下且错误码对得上。
//!
//! 注意 Lumen 的语法约束：顶层 `end` 后不写 `;`，函数体内语句之间必须 `;`。

use lumen::checker::check;

fn codes(src: &str) -> Vec<&'static str> {
    let prog = match lumen::parse_program(src) {
        Ok(p) => p,
        Err(e) => panic!("语法本应通过，实际 {} {}: {}", e.code, e.msg, src),
    };
    check(&prog).iter().map(|e| e.code).collect()
}

fn ok(src: &str) {
    let cs = codes(src);
    assert!(cs.is_empty(), "本应通过，实际报错 {:?}\n{}", cs, src);
}

fn bad(src: &str, want: &str) {
    let cs = codes(src);
    assert!(
        cs.contains(&want),
        "本应报 {}，实际 {:?}\n{}",
        want,
        cs,
        src
    );
}

#[test]
fn 正例() {
    ok("function main(): int\n  local x: int = 1;\n  local y: float = x;\n  return 0\nend");
    ok("function main(): int\n  local a: int[] = [];\n  push(a, 1);\n  return #a\nend");
    ok("function main(): int\n  local m: map[string,int] = {};\n  m[\"a\"] = 1;\n  return m[\"a\"]\nend");
    ok("function main(): int\n  local xs = [1, 2, 3];\n  local s = 0;\n  for i = 0, #xs - 1 do\n    s = s + xs[i]\n  end;\n  return s\nend");
    ok("type P = struct\n  x: int,\n  y: int\nend\n\nfunction main(): int\n  local p = P{x = 1, y = 2};\n  p.x = 3;\n  return p.x\nend");
    ok("function w(): void\n  return\nend\n\nfunction main(): int\n  w();\n  return 0\nend");
}

#[test]
fn 未定义名字() {
    bad("function main(): int\n  return nosuch\nend", "E3002");
    bad("function main(): int\n  nosuch();\n  return 0\nend", "E3002");
}

#[test]
fn 类型不匹配() {
    bad("function main(): int\n  local x: int = 1.5;\n  return 0\nend", "E3003");
    bad("function main(): int\n  local x: int = 1;\n  x = \"s\";\n  return 0\nend", "E3003");
    bad(
        "function f(a: int): int\n  return a\nend\n\nfunction main(): int\n  return f(\"s\")\nend",
        "E3003",
    );
    bad("function main(): int\n  local x = 1 + \"s\";\n  return 0\nend", "E3003");
}

#[test]
fn 实参个数() {
    bad(
        "function f(a: int, b: int): int\n  return a + b\nend\n\nfunction main(): int\n  return f(1)\nend",
        "E3004",
    );
}

#[test]
fn 结构体字段() {
    bad(
        "type P = struct\n  x: int\nend\n\nfunction main(): int\n  local p = P{x = 1};\n  return p.nope\nend",
        "E3006",
    );
    bad(
        "type P = struct\n  x: int\nend\n\nfunction main(): int\n  local p = P{nope = 1};\n  return 0\nend",
        "E3006",
    );
}

#[test]
fn 未知类型() {
    bad("type Q = struct\n  a: Nope\nend\n\nfunction main(): int\n  return 0\nend", "E3008");
}

#[test]
fn 条件必须是布尔() {
    bad("function main(): int\n  if 1 then\n    return 1\n  end;\n  return 0\nend", "E3009");
    bad("function main(): int\n  while \"s\" do\n    break\n  end;\n  return 0\nend", "E3009");
}

#[test]
fn 循环外跳转() {
    bad("function main(): int\n  break;\n  return 0\nend", "E3010");
    bad("function main(): int\n  continue;\n  return 0\nend", "E3010");
}

#[test]
fn 返回类型() {
    bad(
        "function f(): int\n  return \"s\"\nend\n\nfunction main(): int\n  return 0\nend",
        "E3011",
    );
    bad(
        "function f(): int\n  return\nend\n\nfunction main(): int\n  return 0\nend",
        "E3011",
    );
    bad(
        "function f(): void\n  return 1\nend\n\nfunction main(): int\n  return 0\nend",
        "E3011",
    );
}

#[test]
fn 并发原语() {
    bad(
        "function main(): int\n  local f: future[int] = spawn nope(1);\n  return 0\nend",
        "E3013",
    );
    bad(
        "function main(): int\n  local s = shared[float](0.0);\n  return 0\nend",
        "E3003",
    );
    bad(
        "function main(): int\n  local s = shared[bool](true);\n  s.fetch_add(1);\n  return 0\nend",
        "E3014",
    );
    bad(
        "function main(): int\n  local ch = chan[int](0);\n  ch.send(\"s\");\n  return 0\nend",
        "E3003",
    );
    bad(
        "function main(): int\n  local ch = chan[int](0);\n  ch.push(1);\n  return 0\nend",
        "E3014",
    );
}

#[test]
fn extern_签名只允许_abi_类型() {
    // int[] 过不了 FFI 边界
    let src = "extern \"m\" fn bad(a: int[]): int\nfunction main(): int\n  return 0\nend";
    let prog = lumen::parse_program(src).unwrap();
    let errs = check(&prog);
    assert_eq!(errs.len(), 1, "{:?}", errs);
    assert_eq!(errs[0].code, "E3018");

    // 合法签名不该报错（含边界宽度标注）
    let ok = r#"extern "m" fn sqrt(x: float): float
extern fn strlen(s: string): int64
extern fn strcmp(a: string, b: string): int32
function main(): int
  local c: int = strcmp("a", "b");
  return c
end"#;
    let prog = lumen::parse_program(ok).unwrap();
    assert!(check(&prog).is_empty(), "{:?}", check(&prog));
}

#[test]
fn int32_只能出现在_extern_签名里() {
    let src = "type S = struct\n  v: int32\nend\nfunction main(): int\n  local x: int64 = 1;\n  return 0\nend";
    let prog = lumen::parse_program(src).unwrap();
    let codes: Vec<&str> = check(&prog).iter().map(|e| e.code).collect();
    assert_eq!(codes.iter().filter(|c| **c == "E3019").count(), 2, "{:?}", codes);
}

#[test]
fn 错误带行列号() {
    let src = "function main(): int\n  local x = 1;\n  local y = x + \"s\";\n  return 0\nend";
    let prog = lumen::parse_program(src).unwrap();
    let errs = check(&prog);
    assert_eq!(errs.len(), 1, "应只有一个错误：{:?}", errs);
    let p = errs[0].pos.expect("语句级错误应带位置");
    assert_eq!((p.line, p.col), (3, 3), "应指向第 3 行第 3 列");
    assert!(errs[0].to_string().starts_with("3:3: error[E3003]"));
}

#[test]
fn parfor_不能改外层变量() {
    bad(
        "function main(): int\n  local s = 0;\n  parfor i = 1, 10 do\n    s = s + i\n  end;\n  return s\nend",
        "E3017",
    );
    // 体内自己声明的变量可以随便改
    ok("function main(): int\n  local acc = shared[int](0);\n  parfor i = 1, 10 do\n    local t = i * 2;\n    acc.fetch_add(t)\n  end;\n  return acc.load()\nend");
}

#[test]
fn 空字面量需要上下文() {
    bad("function main(): int\n  local a = [];\n  return 0\nend", "E3015");
    bad("function main(): int\n  local m = {};\n  return 0\nend", "E3015");
}

#[test]
fn 重名() {
    bad(
        "function main(): int\n  return 0\nend\n\nfunction main(): int\n  return 1\nend",
        "E3001",
    );
    bad(
        "function main(): int\n  local x: int = 1;\n  local x: int = 2;\n  return x\nend",
        "E3016",
    );
}

#[test]
fn 下标类型() {
    bad("function main(): int\n  local a = [1, 2];\n  return a[\"s\"]\nend", "E3007");
    bad(
        "function main(): int\n  local m: map[string,int] = {};\n  return m[1]\nend",
        "E3007",
    );
}

#[test]
fn 不是函数() {
    bad("function main(): int\n  local x = 1;\n  x();\n  return 0\nend", "E3005");
    bad(
        "function f(): int\n  return 1\nend\n\nfunction main(): int\n  local y = f;\n  return 0\nend",
        "E3005",
    );
}