//! `textDocument/hover` 集成测试：局部 / 形参 / 函数 / 内建 / 结构体 / 结构体字段，
//! 以及中文 + emoji 行上的 UTF-16 位置换算，全部走真实 stdio JSON-RPC 会话。

mod common;

use common::Json;

fn hover_value(resp: &Json) -> Option<&str> {
    resp.get("result")?
        .get("contents")?
        .get("value")?
        .as_str()
}

/// 测试文档（行号 / 列号按下面注释对齐，列按 UTF-16 码元）：
///
/// ```text
/// 0  type Point = struct x: int, y: int end
/// 1  （空行）
/// 2  function add(a: int, b: int): int
/// 3      return a + b
/// 4  end
/// 5  function main(): int
/// 6      local x: int = 1;
/// 7      local p: Point = Point { x = 7, y = 2 };
/// 8      print("🍎 中文行", x);
/// 9      add(x, p.x);
/// 10     return 0
/// 11 end
/// ```
fn sample_text() -> String {
    "type Point = struct x: int, y: int end\n"
        .to_string()
        + "\n"
        + "function add(a: int, b: int): int\n"
        + "    return a + b\n"
        + "end\n"
        + "function main(): int\n"
        + "    local x: int = 1;\n"
        + "    local p: Point = Point { x = 7, y = 2 };\n"
        + "    print(\"🍎 中文行\", x);\n"
        + "    add(x, p.x);\n"
        + "    return 0\n"
        + "end\n"
}

/// ① initialize 必须声明 hoverProvider。
#[test]
fn hover_capability_declared() {
    let lsp = common::Lsp::spawn();
    let caps = lsp.capabilities().expect("capabilities 存在");
    match caps.get("hoverProvider") {
        Some(Json::Bool(true)) => {}
        other => panic!("hoverProvider 应为 true，实际：{:?}", other),
    }
}

/// ② 局部变量 hover：显式注解类型，内容里含类型名 `int`。
#[test]
fn hover_local_variable_shows_type() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-local.lm";
    lsp.did_open(uri, &sample_text());

    // 第 6 行 `local x: int = 1`：x 起始列 10
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(6.0)),
                ("character".into(), Json::Num(10.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    let value = hover_value(&resp).expect("局部变量 hover 应有内容");
    assert!(value.contains("x"), "内容应带变量名，实际：{value}");
    assert!(value.contains("int"), "内容应含类型名 int，实际：{value}");
}

/// ③ 用户函数 hover：签名含参数与 `-> 返回类型`。
#[test]
fn hover_function_shows_signature() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-func.lm";
    lsp.did_open(uri, &sample_text());

    // 第 2 行 `function add(...)`：add 起始列 9
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(2.0)),
                ("character".into(), Json::Num(9.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    let value = hover_value(&resp).expect("函数 hover 应有内容");
    assert!(value.contains("add"), "内容应带函数名，实际：{value}");
    assert!(value.contains("->"), "签名应含 `->` 返回类型，实际：{value}");
    assert!(value.contains("a: int"), "参数应带类型，实际：{value}");
}

/// ④ 内建名 hover：签名 + builtins.rs 的 doc 文案（含 doc 关键字「子串」）。
#[test]
fn hover_builtin_shows_doc() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    local t = substr(\"abc\", 0, 1)\nend\n";
    let uri = "file:///lumen-test-hover-builtin.lm";
    lsp.did_open(uri, text);

    // 第 2 行 `local t = substr(...)`：substr 起始列 14
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(1.0)),
                ("character".into(), Json::Num(14.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    let value = hover_value(&resp).expect("内建 hover 应有内容");
    assert!(value.contains("substr"), "内容应带内建名，实际：{value}");
    assert!(value.contains("->"), "签名应含 `->`，实际：{value}");
    assert!(value.contains("子串"), "doc 应含关键字「子串」，实际：{value}");
}

/// ⑤ 空白位置：返回 `result: null`，不是错误；服务随后仍能响应后续请求。
#[test]
fn hover_null_on_blank_and_server_still_alive() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-null.lm";
    lsp.did_open(uri, &sample_text());

    // 第 1 行是空行
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(1.0)),
                ("character".into(), Json::Num(0.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    match resp.get("result") {
        Some(Json::Null) => {}
        other => panic!("空白处应返回 null，实际：{:?}", other),
    }

    // 空 token 位置再试一次（行首空格间隙），仍应 null，且不 panic / 不退出
    let params2 = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(8.0)),
                ("character".into(), Json::Num(3.0)),
            ]),
        ),
    ]);
    let resp2 = lsp.request("textDocument/hover", &params2);
    match resp2.get("result") {
        Some(Json::Null) => {}
        other => panic!("行首间隙应返回 null，实际：{:?}", other),
    }

    // 服务存活证据：后续 definition 请求仍正常响应
    let params3 = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(9.0)),
                ("character".into(), Json::Num(4.0)),
            ]),
        ),
    ]);
    let resp3 = lsp.request("textDocument/definition", &params3);
    assert!(resp3.get("result").is_some(), "null 之后服务应仍能响应");
}

/// ⑥ 结构体字段访问 `p.x`：hover 字段给出字段类型（能定位到定义结构体）。
#[test]
fn hover_struct_field_shows_field_type() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-field.lm";
    lsp.did_open(uri, &sample_text());

    // 第 9 行 `add(x, p.x)`：p.x 的 x 起始列 13
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(9.0)),
                ("character".into(), Json::Num(13.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    let value = hover_value(&resp).expect("结构体字段 hover 应有内容");
    assert!(value.starts_with("x:"), "内容应是字段 x，实际：{value}");
    assert!(value.contains("int"), "字段类型应含 int，实际：{value}");
}

/// ⑦ 结构体类型名 hover：类型名 + 字段摘要（字段名 + 类型）。
#[test]
fn hover_struct_type_shows_fields() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-type.lm";
    lsp.did_open(uri, &sample_text());

    // 第 0 行 `type Point = struct ...`：Point 起始列 5
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(0.0)),
                ("character".into(), Json::Num(5.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    let value = hover_value(&resp).expect("结构体类型 hover 应有内容");
    assert!(value.contains("Point"), "内容应带类型名，实际：{value}");
    assert!(value.contains("x: int"), "字段摘要应含 x: int，实际：{value}");
    assert!(value.contains("y: int"), "字段摘要应含 y: int，实际：{value}");
}

/// ⑧ 中文 + emoji 行：UTF-16 码元换算必须命中正确符号 `x`，而不是串到字符串里。
///
/// 第 8 行：`    print("🍎 中文行", x)`
/// 🍎 是补充平面字符，占 2 个 UTF-16 码元；按字节算会整体错位。
#[test]
fn hover_on_emoji_and_chinese_line_hits_correct_symbol() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-hover-cjk.lm";
    lsp.did_open(uri, &sample_text());

    // x 在末尾：列 20（4 空格 + print( + "🍎(2) + 空格 + 中文行(3) + ", + 空格）
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(8.0)),
                ("character".into(), Json::Num(20.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    let value = hover_value(&resp).expect("emoji/中文行 hover 应有内容");
    assert_eq!(
        value, "x: int",
        "UTF-16 换算应命中末尾的局部变量 x，实际：{value}"
    );
}
