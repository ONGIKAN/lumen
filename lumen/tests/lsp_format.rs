//! `textDocument/rangeFormatting` 集成测试：起真实 `lumen lsp` 子进程，按 Content-Length
//! 帧喂 JSON-RPC，断言 TextEdit 整行范围、range 外字节逐字节不变、解析失败返回 null。

mod common;

use common::Json;
use lumen::lsp_index::LineMap;

fn format_request(lsp: &mut common::Lsp, uri: &str, sl: u32, sc: u32, el: u32, ec: u32) -> Json {
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "range".into(),
            Json::Obj(vec![
                ("start".into(), pos(sl, sc)),
                ("end".into(), pos(el, ec)),
            ]),
        ),
    ]);
    lsp.request("textDocument/rangeFormatting", &params)
}

/// 构造 LSP 位置对象。
fn pos(line: u32, character: u32) -> Json {
    Json::Obj(vec![
        ("line".into(), Json::Num(line as f64)),
        ("character".into(), Json::Num(character as f64)),
    ])
}

/// 把响应里的 TextEdit 应用到原文副本上，返回新全文。
fn apply_edit(src: &str, edit: &Json) -> String {
    let map = LineMap::new(src);
    let start = edit.get("range").unwrap().get("start").unwrap();
    let end = edit.get("range").unwrap().get("end").unwrap();
    let sl = start.get("line").unwrap().as_i64().unwrap() as u32;
    let sc = start.get("character").unwrap().as_i64().unwrap() as u32;
    let el = end.get("line").unwrap().as_i64().unwrap() as u32;
    let ec = end.get("character").unwrap().as_i64().unwrap() as u32;
    let s = map.offset_at(sl, sc).unwrap();
    let e = map.offset_at(el, ec).unwrap();
    let nt = edit.get("newText").unwrap().as_str().unwrap();
    format!("{}{}{}", &src[..s], nt, &src[e..])
}

fn first_edit(resp: &Json) -> &Json {
    let edits = resp.get("result").expect("result 不是 null");
    match edits {
        Json::Arr(a) => a.first().expect("至少一条 TextEdit"),
        other => panic!("result 应为 TextEdit 数组：{:?}", other),
    }
}

fn edit_range(edit: &Json) -> (u32, u32, u32, u32) {
    let start = edit.get("range").unwrap().get("start").unwrap();
    let end = edit.get("range").unwrap().get("end").unwrap();
    (
        start.get("line").unwrap().as_i64().unwrap() as u32,
        start.get("character").unwrap().as_i64().unwrap() as u32,
        end.get("line").unwrap().as_i64().unwrap() as u32,
        end.get("character").unwrap().as_i64().unwrap() as u32,
    )
}

/// 只格式化 range 覆盖的整行：range 外字节与原文逐字节一致；范围内行等于全量格式化结果。
#[test]
fn format_range_replaces_whole_lines() {
    let mut lsp = common::Lsp::spawn();
    let text = "function add(a: int,b: int):int\nreturn a+b\nend\n\nfunction main(): void\n    local x: int = 1;\n    print(x)\nend\n";
    let uri = "file:///lumen-test-format-range.lm";
    lsp.did_open(uri, text);

    // 覆盖第 1..2 行（0-based 0..1）
    let resp = format_request(&mut lsp, uri, 0, 0, 1, 0);
    let edit = first_edit(&resp);
    let out = apply_edit(text, edit);

    let orig_lines: Vec<&str> = text.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = out.split_inclusive('\n').collect();

    // range 外：第 3 行起（0-based 2）逐字节一致
    for i in 2..orig_lines.len() {
        assert_eq!(new_lines[i], orig_lines[i], "range 外第 {} 行被改动", i);
    }

    // 范围内：与全量 format_src 的对应行一致
    let fmt = lumen::fmt::format_src(text);
    let fmt_lines: Vec<&str> = fmt.split_inclusive('\n').collect();
    for i in 0..=1 {
        assert_eq!(new_lines[i], fmt_lines[i], "range 内第 {} 行与全量格式化不一致", i);
    }
}

/// 起止行列落在行中间：按包含该行的整行处理，响应 range 从行首到行尾。
#[test]
fn format_range_mid_line_clamps_to_whole_line() {
    let mut lsp = common::Lsp::spawn();
    let text = "function add(a: int,b: int):int\nreturn a+b\nend\n";
    let uri = "file:///lumen-test-format-mid.lm";
    lsp.did_open(uri, text);

    // 起点列 4、终点列 10，都在第 1 行中间
    let resp = format_request(&mut lsp, uri, 0, 4, 0, 10);
    let edit = first_edit(&resp);
    let (sl, sc, el, ec) = edit_range(edit);
    // 整行范围：行首列 0 → 下一行行首（含末行换行）
    assert_eq!((sl, sc), (0, 0));
    assert_eq!((el, ec), (1, 0));
}

/// 语法过不了的文件：返回 null，不许 panic。
#[test]
fn format_unparseable_returns_null() {
    let mut lsp = common::Lsp::spawn();
    // 缺 `end`，函数块未闭合
    let text = "function main(): void\n    print(1)\n";
    let uri = "file:///lumen-test-format-bad.lm";
    lsp.did_open(uri, text);

    let resp = format_request(&mut lsp, uri, 0, 0, 1, 0);
    match resp.get("result") {
        Some(Json::Null) | None => {}
        other => panic!("解析失败应返回 null，实际：{:?}", other),
    }
}

/// 未打开的文档：返回 null。
#[test]
fn format_null_for_unknown_doc() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-format-never.lm";
    let resp = format_request(&mut lsp, uri, 0, 0, 0, 0);
    match resp.get("result") {
        Some(Json::Null) | None => {}
        other => panic!("未打开文档应返回 null，实际：{:?}", other),
    }
}

/// initialize 如实声明 documentRangeFormattingProvider；不声称全文档格式化。
#[test]
fn capabilities_advertise_range_format() {
    let lsp = common::Lsp::spawn();
    let caps = lsp.capabilities().expect("initialize 带 capabilities");
    assert_eq!(
        caps.get("documentRangeFormattingProvider").and_then(|v| match v {
            Json::Bool(b) => Some(*b),
            _ => None,
        }),
        Some(true)
    );
    // 未做全文档格式化：不应出现 documentFormattingProvider
    assert!(caps.get("documentFormattingProvider").is_none());
}
