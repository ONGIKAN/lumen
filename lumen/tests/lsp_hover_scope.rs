//! `textDocument/hover` 作用域与后缀链集成测试（S21）：函数调用 / 下标 / 映射取值上的
//! 字段链解析、数组 / 映射字面量元素推断、块级与闭包形参遮蔽、未知字段不编造，
//! 以及中文 + emoji 行的 UTF-16 位置换算。全部走真实 stdio JSON-RPC 会话。

mod common;

use common::Json;

fn hover_value(resp: &Json) -> Option<&str> {
    resp.get("result")?
        .get("contents")?
        .get("value")?
        .as_str()
}

fn utf16_len(c: char) -> u32 {
    if (c as u32) <= 0xFFFF { 1 } else { 2 }
}

/// 行内某个符号起始位置的 UTF-16 码元列（`rfind` 取最后一次出现，用于字段访问链）。
fn col_of(line: &str, symbol: &str, last: bool) -> u32 {
    let start = if last {
        line.rfind(symbol).expect("符号在行内")
    } else {
        line.find(symbol).expect("符号在行内")
    };
    line[..start].chars().map(utf16_len).sum()
}

/// 测试文档（行号按下面顺序对齐，列按 UTF-16 码元）：
///
/// ```text
/// 0  type Pt = struct x: int, y: int end
/// 1  type Group = struct head: Pt, name: string end
/// 2  type Wrap = struct g: Group end
/// 3  function mk(): Pt
/// 4      return Pt { x = 3, y = 4 }
/// 5  end
/// 6  function num(): int
/// 7      return 0
/// 8  end
/// 9  function main(): int
/// 10     local pts = [Pt { x = 1, y = 2 }, Pt { x = 3, y = 4 }];
/// 11     local m: map[string, Group] = { a = Group { head = Pt { x = 5, y = 6 }, name = "b" } };
/// 12     local w: Wrap = Wrap { g = Group { head = Pt { x = 7, y = 8 }, name = "c" } };
/// 13     local x: int = 1;
/// 14     if true then
/// 15         local x: float = 2.0;
/// 16         print(x);
/// 17     end;
/// 18     print(x);
/// 19     local cb = function(x: float): float
/// 20         return x;
/// 21     end;
/// 22     print(mk().x);
/// 23     print(pts[0].x);
/// 24     print(m["a"].head);
/// 25     print(w.g.head.x);
/// 26     local arr = [10, 20];
/// 27     local mp = { a = 30 };
/// 28     print(num().x);
/// 29     print(mk().z);
/// 30     print("🍎 中文行", arr[0]);
/// 31     return 0
/// 32 end
/// ```
fn sample_lines() -> Vec<String> {
    vec![
        "type Pt = struct x: int, y: int end".into(),
        "type Group = struct head: Pt, name: string end".into(),
        "type Wrap = struct g: Group end".into(),
        "function mk(): Pt".into(),
        "    return Pt { x = 3, y = 4 }".into(),
        "end".into(),
        "function num(): int".into(),
        "    return 0".into(),
        "end".into(),
        "function main(): int".into(),
        "    local pts = [Pt { x = 1, y = 2 }, Pt { x = 3, y = 4 }];".into(),
        "    local m: map[string, Group] = { a = Group { head = Pt { x = 5, y = 6 }, name = \"b\" } };".into(),
        "    local w: Wrap = Wrap { g = Group { head = Pt { x = 7, y = 8 }, name = \"c\" } };".into(),
        "    local x: int = 1;".into(),
        "    if true then".into(),
        "        local x: float = 2.0;".into(),
        "        print(x);".into(),
        "    end;".into(),
        "    print(x);".into(),
        "    local cb = function(x: float): float".into(),
        "        return x;".into(),
        "    end;".into(),
        "    print(mk().x);".into(),
        "    print(pts[0].x);".into(),
        "    print(m[\"a\"].head);".into(),
        "    print(w.g.head.x);".into(),
        "    local arr = [10, 20];".into(),
        "    local mp = { a = 30 };".into(),
        "    print(num().x);".into(),
        "    print(mk().z);".into(),
        "    print(\"🍎 中文行\", arr[0]);".into(),
        "    return 0".into(),
        "end".into(),
    ]
}

fn hover_at(lsp: &mut common::Lsp, uri: &str, line: u32, col: u32) -> Json {
    let params = Json::Obj(vec![
        ("textDocument".into(), Json::Obj(vec![("uri".into(), Json::Str(uri.into()))])),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(line as f64)),
                ("character".into(), Json::Num(col as f64)),
            ]),
        ),
    ]);
    lsp.request("textDocument/hover", &params)
}

/// ① 函数调用返回结构体：`mk().x` 给出字段类型 `int`。
#[test]
fn hover_func_call_field_returns_struct() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-func.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[22];
    let resp = hover_at(&mut lsp, uri, 22, col_of(line, "x", true));
    let value = hover_value(&resp).expect("mk().x 应有 hover 内容");
    assert_eq!(value, "x: int", "函数返回结构体的字段应给字段类型，实际：{value}");
}

/// ② 数组下标访问：`pts[0].x`，pts 由数组字面量推断元素类型 `Pt`。
#[test]
fn hover_array_index_field() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-arr.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[23];
    let resp = hover_at(&mut lsp, uri, 23, col_of(line, "x", true));
    let value = hover_value(&resp).expect("pts[0].x 应有 hover 内容");
    assert_eq!(value, "x: int", "数组元素结构体字段应给字段类型，实际：{value}");
}

/// ③ 映射下标访问：`m["a"].head` 给出 `Group.head: Pt`。
#[test]
fn hover_map_index_field() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-map.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[24];
    let resp = hover_at(&mut lsp, uri, 24, col_of(line, "head", true));
    let value = hover_value(&resp).expect("m[\"a\"].head 应有 hover 内容");
    assert_eq!(value, "head: Pt", "映射取值结构体字段应给字段类型，实际：{value}");
}

/// ④ 多段字段链：`w.g.head.x` 逐段展开到 `Pt.x: int`。
#[test]
fn hover_multi_segment_chain() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-chain.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[25];
    let resp = hover_at(&mut lsp, uri, 25, col_of(line, "x", true));
    let value = hover_value(&resp).expect("w.g.head.x 应有 hover 内容");
    assert_eq!(value, "x: int", "多段字段链应逐段展开，实际：{value}");
}

/// ⑤ 数组字面量元素推断：`arr = [10, 20]` 无注解，按首元素推断为 `int`。
#[test]
fn hover_array_literal_element_inferred() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-arrlit.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[26];
    let resp = hover_at(&mut lsp, uri, 26, col_of(line, "arr", false));
    let value = hover_value(&resp).expect("arr 应有 hover 内容");
    assert!(value.contains("arr"), "内容应带变量名，实际：{value}");
    assert!(value.contains("int"), "数组字面量应按首元素推断出 int，实际：{value}");
}

/// ⑥ 映射字面量值推断：`mp = { a = 30 }` 无注解，按首值推断为 `int`。
#[test]
fn hover_map_literal_value_inferred() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-maplit.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[27];
    let resp = hover_at(&mut lsp, uri, 27, col_of(line, "mp", false));
    let value = hover_value(&resp).expect("mp 应有 hover 内容");
    assert!(value.contains("mp"), "内容应带变量名，实际：{value}");
    assert!(value.contains("int"), "映射字面量应按首值推断出 int，实际：{value}");
}

/// ⑦ 块级遮蔽命中内层：if 体内的 `x` 是内层 `float` 绑定，不是外层 `int`。
#[test]
fn hover_block_shadow_hits_inner() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-shadow-in.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[16];
    let resp = hover_at(&mut lsp, uri, 16, col_of(line, "x", true));
    let value = hover_value(&resp).expect("内层 x 应有 hover 内容");
    assert!(value.contains("float"), "块内应命中内层 float 绑定，实际：{value}");
}

/// ⑧ 出块后回退外层：`end` 之后的 `x` 回到外层 `int` 绑定。
#[test]
fn hover_block_shadow_falls_back_outer() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-shadow-out.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[18];
    let resp = hover_at(&mut lsp, uri, 18, col_of(line, "x", true));
    let value = hover_value(&resp).expect("外层 x 应有 hover 内容");
    assert!(value.contains("int"), "出块后应回退外层 int 绑定，实际：{value}");
}

/// ⑨ 闭包形参遮蔽：闭包体内的 `x` 是闭包形参（`float`），覆盖外层同名绑定。
#[test]
fn hover_closure_param_shadows() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-closure.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[20];
    let resp = hover_at(&mut lsp, uri, 20, col_of(line, "x", true));
    let value = hover_value(&resp).expect("闭包形参 x 应有 hover 内容");
    assert!(value.contains("float"), "闭包体内应命中形参 float 绑定，实际：{value}");
}

/// ⑩ 未知字段不编造：`num()` 返回 `int`，`num().x` 不得凭空造字段类型；
/// `mk().z`（Pt 无 z 字段）同样保持「未知类型」。
#[test]
fn hover_unknown_field_stays_unknown() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-unknown.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    // num() 返回 int，int 不是结构体：x 字段拿不到类型
    let line = &lines[28];
    let resp = hover_at(&mut lsp, uri, 28, col_of(line, "x", true));
    let value = hover_value(&resp).expect("num().x 应有 hover 内容");
    assert_eq!(value, "x: 未知类型", "非结构体基类的字段不得编造类型，实际：{value}");

    // Pt 没有 z 字段
    let line = &lines[29];
    let resp = hover_at(&mut lsp, uri, 29, col_of(line, "z", true));
    let value = hover_value(&resp).expect("mk().z 应有 hover 内容");
    assert_eq!(value, "z: 未知类型", "不存在的字段不得编造类型，实际：{value}");
}

/// ⑪ 中文 + emoji 行：UTF-16 码元换算必须命中行尾的 `arr`，而不是串进字符串里。
///
/// 第 30 行：`    print("🍎 中文行", arr[0])`
/// 🍎 是补充平面字符，占 2 个 UTF-16 码元；按字节算会整体错位。
#[test]
fn hover_on_chinese_line_hits_correct_symbol() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-scope-cjk.lm";
    let lines = sample_lines();
    lsp.did_open(uri, &lines.join("\n"));

    let line = &lines[30];
    let resp = hover_at(&mut lsp, uri, 30, col_of(line, "arr", false));
    let value = hover_value(&resp).expect("中文行上 arr 应有 hover 内容");
    assert!(value.contains("arr"), "UTF-16 换算应命中行尾的 arr，实际：{value}");
}
