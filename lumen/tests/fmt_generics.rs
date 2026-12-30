//! `lumen fmt` 泛型语法回归测试（Wave-17 P2）：
//!
//! 背景：编译器刚支持泛型声明后，`fmt` 把 `<` / `>` 当二元比较运算符处理，
//! 把 `function id<T>(...)` 改写成 `function id < T > (...)`，把合法源码打碎。
//! 本套用例锁定：
//!   - 泛型函数 / 泛型结构体声明的 `<…>` 紧贴名字、内侧不留空格；
//!   - 类型位置的数组后缀 `T[]`、函数类型 `fn(T) -> T` 不被插空格；
//!   - 表达式位置的比较运算符 `< <= > >=` 仍两侧各一个空格，不许被贴成 `a<b`；
//!   - 写乱的泛型写法（`id < T >`、`id< T , U >`）归一到规范形式；
//!   - 格式化幂等；词法 / 语法坏掉的文件原样返回，`format_src_strict` 报错语义不回退。

/// 包一个可解析的 main 函数，便于把声明 / 语句片段喂给 formatter。
fn wrap(body: &str) -> String {
    format!("function main(): int\n{}\nend\n", body)
}

// ① 泛型函数声明：规范写法格式化后保持不动。
#[test]
fn generic_fn_declaration_kept() {
    let src = "function id<T>(x: T): T\n  return x\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out = lumen::fmt::format_src(src);
    assert_eq!(out, src, "规范泛型函数声明被改写：\n{out}");
    assert!(out.contains("id<T>(x: T): T"), "函数名与 `<` 之间被插空格：\n{out}");
    assert_eq!(lumen::fmt::diff_lines(src), 0, "规范样本被判为需要改动");
}

// ② 泛型结构体声明：`type Box<T> = struct` 保持不动。
#[test]
fn generic_struct_declaration_kept() {
    let src = "type Box<T> = struct\n  value: T,\n  tag: int\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out = lumen::fmt::format_src(src);
    assert_eq!(out, src, "规范泛型结构体声明被改写：\n{out}");
    assert!(out.contains("Box<T> = struct"), "类型名与 `<` 之间被插空格：\n{out}");
}

// ③ 类型位置的实例化标注 `Box<int>`（G3 已打开实例化）：`<…>` 紧贴名字、内侧不留空格；
// 解析通过，严格入口不再报错；写乱的 `Box < int >` 归一为 `Box<int>`。
#[test]
fn type_annotation_box_int_kept() {
    let src = wrap("  local b: Box<int> = 0;");
    let out = lumen::fmt::format_src(&src);
    assert_eq!(out, src, "规范实例标注被 formatter 改写：\n{out}");
    assert!(out.contains("Box<int>"), "类型名与 `<` 之间被插空格：\n{out}");
    assert!(
        lumen::fmt::format_src_strict(&src, "case.lm").is_ok(),
        "可解析的实例标注在严格入口下应当通过"
    );
    assert_eq!(lumen::fmt::diff_lines(&src), 0, "规范样本被判为需要改动");

    let lit = wrap("  local b = Box<int>{ value = 1 };");
    let out_lit = lumen::fmt::format_src(&lit);
    assert!(out_lit.contains("Box<int>{"), "结构体字面量 `<…>` 被插空格：\n{out_lit}");
}

// ④ 数组后缀 `T[]`：内侧不留空格；写乱的 `T []` 归一为 `T[]`。
#[test]
fn array_suffix_kept_and_normalized() {
    let clean = "function f(x: T[]): T[]\n  return x\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out_clean = lumen::fmt::format_src(clean);
    assert_eq!(out_clean, clean, "规范数组后缀类型被改写：\n{out_clean}");

    let dirty = "function f(x: T []): T []\n  return x\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out_dirty = lumen::fmt::format_src(dirty);
    assert!(out_dirty.contains("x: T[]"), "数组后缀内侧空格未去掉：\n{out_dirty}");
    assert!(out_dirty.contains("): T[]"), "返回值数组后缀内侧空格未去掉：\n{out_dirty}");
}

// ⑤ 比较运算符仍两侧各一个空格：`a<b` 写乱要补空格，规范写法保持不动；
// `<=` / `>` / `>=` 同理。表达式位置的 `<` 不许被当成泛型开括号贴住。
#[test]
fn comparison_operators_still_spaced() {
    let dirty = wrap(
        "  if a<b then\n    local x = 1;\n  end;\n  if a<=b and a>b and c>=d then\n    local y = 2;\n  end;",
    );
    let out = lumen::fmt::format_src(&dirty);
    assert!(out.contains("a < b"), "小于比较未补空格：\n{out}");
    assert!(out.contains("a <= b"), "小于等于未补空格：\n{out}");
    assert!(out.contains("a > b"), "大于比较未补空格：\n{out}");
    assert!(out.contains("c >= d"), "大于等于未补空格：\n{out}");

    let clean = wrap("  if a < b and c >= d then\n    local x = 1;\n  end;");
    let out_clean = lumen::fmt::format_src(&clean);
    assert_eq!(out_clean, clean, "规范比较式被改写：\n{out_clean}");

    // `=` 之后的比较式：不许把 `b < c` 贴成 `b<c`。
    let assign = wrap("  local c = a < b;");
    let out_assign = lumen::fmt::format_src(&assign);
    assert!(out_assign.contains("= a < b"), "赋值右侧的比较式被贴住：\n{out_assign}");
}

// ⑥ 写乱的泛型写法被归一：`id < T >` → `id<T>`；`id< T , U >` → `id<T, U>`。
#[test]
fn messy_generics_normalized() {
    let dirty = "function id < T > (x: T): T\n  return x\nend\n\nfunction pair < T , U > (a: T, b: U): T\n  return a\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out = lumen::fmt::format_src(dirty);
    assert!(out.contains("id<T>(x: T): T"), "单参数泛型未归一：\n{out}");
    assert!(out.contains("pair<T, U>(a: T, b: U): T"), "多参数泛型未归一：\n{out}");
    assert!(!out.contains(" < "), "泛型尖括号内侧仍残留空格：\n{out}");
}

// ⑦ 函数类型 `fn(T) -> T` / `fn(int) -> int`：规范写法不动，写乱的归一；
// `fn(` 不留空格，`->` 两侧各一个空格。
#[test]
fn fn_type_kept_canonical() {
    let clean = "function f(x: fn(int) -> int): fn(int) -> int\n  return x\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out_clean = lumen::fmt::format_src(clean);
    assert_eq!(out_clean, clean, "规范函数类型被改写：\n{out_clean}");

    let dirty = "function f(x: fn ( int ) ->int):fn(int)->int\n  return x\nend\n\nfunction main(): int\n  return 0\nend\n";
    let out_dirty = lumen::fmt::format_src(dirty);
    assert!(out_dirty.contains("fn(int) -> int"), "函数类型未归一：\n{out_dirty}");
}

// ⑧ 幂等：泛型 + 比较混合样本连跑两次字节一致，二次格式化不再被判为需要改动。
#[test]
fn idempotent_two_passes() {
    let corpus = [
        "function id<T>(x: T): T\n  return x\nend\n\nfunction main(): int\n  return 0\nend\n".to_string(),
        "type Box<T> = struct\n  value: T,\n  tag: int\nend\n\nfunction main(): int\n  return 0\nend\n".to_string(),
        wrap("  if a < b and c >= d then\n    local x = 1;\n  end;"),
        "function f(x: fn(int) -> int): T[]\n  return x\nend\n\nfunction main(): int\n  return 0\nend\n".to_string(),
    ];
    for src in &corpus {
        let once = lumen::fmt::format_src(src);
        let twice = lumen::fmt::format_src(&once);
        assert_eq!(once, twice, "二次格式化后字节不一致：\n{once}");
        assert_eq!(lumen::fmt::diff_lines(&once), 0, "已格式化样本仍被判为需要改动");
    }
}

// ⑨ 词法 / 语法坏掉的文件：宽松入口逐字节原样返回，严格入口报错；`--check` 不计差异。
#[test]
fn bad_file_verbatim_and_strict_errors() {
    // 未闭合字符串（对应 grammar-tests/invalid 的 E1001 夹具形态）
    let src = wrap("  local s = \"abc;");
    let out = lumen::fmt::format_src(&src);
    assert_eq!(out, src, "坏文件被改写：\n{out}");
    assert!(
        lumen::fmt::format_src_strict(&src, "bad.lm").is_err(),
        "坏文件在严格入口下应当报错上交"
    );
    assert_eq!(lumen::fmt::diff_lines(&src), 0, "坏文件被判为需要改动");
}
