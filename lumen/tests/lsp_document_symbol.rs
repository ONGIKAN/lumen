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

// ---------------- S40：结构体字段 range 不得越界 ----------------

/// 读符号 `range` 起止行（0-based）。
fn range_line(s: &Json, end: bool) -> i64 {
    let r = s.get("range").expect("range 存在");
    let p = if end { r.get("end").unwrap() } else { r.get("start").unwrap() };
    p.get("line").and_then(|v| v.as_i64()).unwrap_or(-1)
}

/// 读符号 `selectionRange` 起始行（0-based）。
fn sel_start_line(s: &Json) -> i64 {
    s.get("selectionRange")
        .expect("selectionRange 存在")
        .get("start")
        .unwrap()
        .get("line")
        .and_then(|v| v.as_i64())
        .unwrap_or(-1)
}

/// 按名字在结构体 children 里找字段。
fn field<'a>(st: &'a Json, want: &str) -> &'a Json {
    children(st)
        .iter()
        .find(|f| name(f) == want)
        .unwrap_or_else(|| panic!("结构体缺字段 `{}`", want))
}

/// ⑤ 单行字段紧邻：相邻两个单行字段，各自 range 只覆盖自己声明行，
/// 不得扫到下一个兄弟字段所在行。
#[test]
fn outline_field_single_line_adjacent() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    // 0-based 行号：
    // 1:     x: int,
    // 2:     y: int
    let text = "type Point = struct\n    x: int,\n    y: int\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let resp = symbol_request(&mut lsp, &uri);
    let top = symbols(&resp);
    assert_eq!(top.len(), 1, "顶层只有 Point");
    let point = &top[0];
    assert_eq!(name(point), "Point");

    let x = field(point, "x");
    let y = field(point, "y");
    // x：单行字段，range 起止行都在第 1 行，与 selectionRange 同行。
    assert_eq!(range_line(x, false), 1, "x range.start.line");
    assert_eq!(range_line(x, true), 1, "x range.end.line 不得越界到 y 所在行");
    assert_eq!(sel_start_line(x), 1, "x selectionRange.start.line");
    // y：末字段，range 起止行都在第 2 行。
    assert_eq!(range_line(y, false), 2, "y range.start.line");
    assert_eq!(range_line(y, true), 2, "y range.end.line");
    assert_eq!(sel_start_line(y), 2, "y selectionRange.start.line");
}

/// ⑥ 多行字段（类型跨行）：range 只覆盖该字段声明本身，末行严格小于下一字段起始行。
#[test]
fn outline_field_multiline_type() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    // 0-based 行号：
    // 1:     f: map[string,
    // 2:         int],
    // 3:     g: int
    let text = "type Box = struct\n    f: map[string,\n        int],\n    g: int\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let resp = symbol_request(&mut lsp, &uri);
    let top = symbols(&resp);
    assert_eq!(top.len(), 1, "顶层只有 Box");
    let box_ = &top[0];
    assert_eq!(name(box_), "Box");

    let f = field(box_, "f");
    let g = field(box_, "g");
    // f：类型跨行（第 1、2 行），range 从第 1 行起、停在第 2 行。
    assert_eq!(range_line(f, false), 1, "f range.start.line");
    assert_eq!(range_line(f, true), 2, "f range.end.line 停在字段声明末行");
    assert_eq!(sel_start_line(f), 1, "f selectionRange.start.line");
    // g：单行字段，range 起止行都在第 3 行；f 末行严格小于 g 起始行。
    assert_eq!(range_line(g, false), 3, "g range.start.line");
    assert_eq!(range_line(g, true), 3, "g range.end.line");
    assert!(
        range_line(f, true) < range_line(g, false),
        "f 末行不得 ≥ 下一字段 g 的起始行"
    );
}

/// ⑦ 字段后紧跟函数：结构体末字段不得把后续函数行吞进自己的 range。
#[test]
fn outline_field_then_function() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    // 0-based 行号：
    // 3:     g: int
    // 4: end
    // 6: function main(): void
    let text = "type Box = struct\n    f: map[string,\n        int],\n    g: int\nend\n\nfunction main(): void\n    print(\"hi\")\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let resp = symbol_request(&mut lsp, &uri);
    let top = symbols(&resp);
    let names: Vec<String> = top.iter().map(name).collect();
    assert_eq!(names, vec!["Box", "main"]);

    let box_ = top.iter().find(|s| name(s) == "Box").expect("Box");
    let main = top.iter().find(|s| name(s) == "main").expect("main");

    let g = field(box_, "g");
    // g 在第 3 行；main 在第 6 行，字段 range 不得越界到函数行。
    assert_eq!(range_line(g, false), 3, "g range.start.line");
    assert_eq!(range_line(g, true), 3, "g range.end.line 不得越界到后续函数");
    assert!(range_line(g, true) < range_line(main, false), "g 末行 < main 起始行");
    assert_eq!(range_line(main, false), 6, "main range.start.line");
}

/// ⑧ 结构体只有一个字段：末字段不得越界到 EOF 或父结构体末行。
#[test]
fn outline_single_field_struct() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    // 0-based 行号：
    // 1:     only: int
    // 2: end
    let text = "type Solo = struct\n    only: int\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let resp = symbol_request(&mut lsp, &uri);
    let top = symbols(&resp);
    assert_eq!(top.len(), 1, "顶层只有 Solo");
    let solo = &top[0];
    assert_eq!(name(solo), "Solo");

    let only = field(solo, "only");
    assert_eq!(range_line(only, false), 1, "only range.start.line");
    assert_eq!(range_line(only, true), 1, "only range.end.line 不得越界到结构体 end 行");
    assert_eq!(sel_start_line(only), 1, "only selectionRange.start.line");
    // 结构体自身 end 在第 2 行；字段末行严格小于父节点末行。
    assert!(range_line(only, true) < range_line(solo, true), "only 末行 < Solo end 行");
    assert_eq!(range_line(solo, true), 2, "Solo 结构体 end 行");
}
