//! S38：`textDocument/documentSymbol` 集成测试，真实 stdio JSON-RPC 会话。
//!
//! 覆盖：
//! ① 单文件多符号：2 函数 + 1 结构体，结构体字段作为 children；
//! ② 跨 import：被导入文件的符号不出现在本文档大纲里，子进程不崩；
//! ③ 空文件返回 `[]`；
//! ④ initialize 如实声明 `documentSymbolProvider`。

mod common;

use common::Json;

fn symbol_request(lsp: &mut common::Lsp, uri: &str) -> Json {
    let params = Json::Obj(vec![(
        "textDocument".into(),
        Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
    )]);
    lsp.request("textDocument/documentSymbol", &params)
}

fn symbols(resp: &Json) -> &[Json] {
    match resp.get("result") {
        Some(Json::Arr(arr)) => arr,
        other => panic!("documentSymbol 响应 result 应为数组: {:?}", other),
    }
}

fn name(s: &Json) -> String {
    s.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string()
}

fn kind(s: &Json) -> i64 {
    s.get("kind").and_then(|k| k.as_i64()).unwrap_or(-1)
}

fn children(s: &Json) -> &[Json] {
    match s.get("children") {
        Some(Json::Arr(arr)) => arr,
        other => panic!("children 应为数组: {:?}", other),
    }
}

/// ① 单文件多符号：2 函数 + 1 结构体；字段作为 children，kind 正确，range/selectionRange 齐全。
#[test]
fn outline_multi_symbols() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    let text = "function add(a: int, b: int): int\n    return a + b\nend\n\nfunction main(): void\n    print(\"hi\")\nend\n\ntype Point = struct\n    x: int\n    y: int\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let resp = symbol_request(&mut lsp, &uri);
    let top = symbols(&resp);
    assert_eq!(top.len(), 3, "顶层应为 add / main / Point 三个符号");

    let names: Vec<String> = top.iter().map(name).collect();
    assert_eq!(names, vec!["add", "main", "Point"]);

    // 函数 kind = 12（Function），结构体 kind = 23（Struct）
    assert_eq!(kind(&top[0]), 12);
    assert_eq!(kind(&top[1]), 12);
    assert_eq!(kind(&top[2]), 23);

    // 结构体字段作为 children，kind = 8（Field）
    let fields = children(&top[2]);
    let fnames: Vec<String> = fields.iter().map(name).collect();
    assert_eq!(fnames, vec!["x", "y"]);
    assert_eq!(kind(&fields[0]), 8);
    assert_eq!(kind(&fields[1]), 8);

    // 每个符号都必须同时带 range 与 selectionRange
    for s in top.iter() {
        assert!(s.get("range").is_some(), "缺 range: {:?}", s);
        assert!(s.get("selectionRange").is_some(), "缺 selectionRange: {:?}", s);
        let range = s.get("range").unwrap();
        let start = range.get("start").expect("range.start");
        assert!(start.get("line").is_some(), "range.start.line 缺失");
        assert!(start.get("character").is_some(), "range.start.character 缺失");
    }

    // add 的 selectionRange 落在名字 add 上：第 1 行（0-based 0），起始列 9。
    let sel = top[0].get("selectionRange").unwrap();
    let start = sel.get("start").unwrap();
    assert_eq!(start.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(start.get("character").and_then(|v| v.as_i64()), Some(9));
}

/// ② 跨 import：被导入文件里的函数/结构体不出现在本文档大纲；随后 hover 仍正常响应。
#[test]
fn outline_imported_symbols_excluded() {
    let dir = common::Lsp::tmp_dir();
    let b = dir.join("b.lm");
    let a = dir.join("a.lm");
    common::Lsp::write_atomic(&b, "function helper(): void\n    print(\"b\")\nend\n\ntype Box = struct\n    w: int\nend\n");
    let text_a = "import \"b.lm\"\n\nfunction main(): void\n    helper()\nend\n";
    common::Lsp::write_atomic(&a, text_a);
    let uri_a = format!("file://{}", a.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, text_a);

    let resp = symbol_request(&mut lsp, &uri_a);
    let top = symbols(&resp);
    let names: Vec<String> = top.iter().map(name).collect();
    assert_eq!(names, vec!["main"], "导入文件的 helper / Box 不应出现在大纲里");

    // 存活证据：空白位置 hover 返回 null，不断流、不报错。
    let hover_params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri_a.clone()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(0.0)),
                ("character".into(), Json::Num(0.0)),
            ]),
        ),
    ]);
    let resp2 = lsp.request("textDocument/hover", &hover_params);
    match resp2.get("result") {
        Some(Json::Null) => {}
        other => panic!("服务应继续正常响应（null），实际：{:?}", other),
    }
}

/// ③ 空文件：返回空数组 `[]`，不崩、不返回 null。
#[test]
fn outline_empty_file() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    common::Lsp::write_atomic(&main, "");
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, "");

    let resp = symbol_request(&mut lsp, &uri);
    match resp.get("result") {
        Some(Json::Arr(arr)) => assert!(arr.is_empty(), "空文件大纲应为空数组"),
        other => panic!("空文件应返回空数组，实际：{:?}", other),
    }
}

/// ④ initialize 如实声明 `documentSymbolProvider`。
#[test]
fn capabilities_advertise_document_symbol() {
    let lsp = common::Lsp::spawn();
    let caps = lsp.capabilities().expect("initialize 带 capabilities");
    assert_eq!(
        caps.get("documentSymbolProvider").and_then(|v| match v {
            Json::Bool(b) => Some(*b),
            _ => None,
        }),
        Some(true)
    );
}
