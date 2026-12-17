//! `textDocument/completion` 集成测试：起真实 `lumen lsp` 子进程，按 Content-Length
//! 帧喂 JSON-RPC，断言响应里的 CompletionItem 名单与 kind。

mod common;

use common::Json;
use lumen::lsp_index::LineMap;

/// 关键字 / 内建函数 / 当前文档函数名都应出现在候选里。
#[test]
fn completion_contains_keywords_builtins_and_funcs() {
    let mut lsp = common::Lsp::spawn();
    let text = "function greet(): void\n    print(\"你好，世界\")\nend\n\nfunction main(): void\n    greet()\nend\n";
    let uri = "file:///lumen-test-completion.lm";
    lsp.did_open(uri, text);

    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(4.0)),
                ("character".into(), Json::Num(0.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/completion", &params);
    let items = match resp.get("result") {
        Some(Json::Arr(a)) => a,
        other => panic!("result 应为数组，实际：{:?}", other),
    };

    let labels: Vec<&str> = items
        .iter()
        .filter_map(|i| i.get("label").and_then(|l| l.as_str()))
        .collect();
    assert!(labels.contains(&"function"), "缺关键字 function：{:?}", labels);
    assert!(labels.contains(&"print"), "缺内建函数 print：{:?}", labels);
    assert!(labels.contains(&"greet"), "缺函数 greet：{:?}", labels);
    assert!(labels.contains(&"main"), "缺函数 main：{:?}", labels);

    // 关键字 kind=14（Keyword），函数/内建 kind=3（Function）
    let kw = items
        .iter()
        .find(|i| i.get("label").and_then(|l| l.as_str()) == Some("function"))
        .expect("function 候选");
    assert_eq!(kw.get("kind").and_then(|k| k.as_i64()), Some(14));
    let f = items
        .iter()
        .find(|i| i.get("label").and_then(|l| l.as_str()) == Some("greet"))
        .expect("greet 候选");
    assert_eq!(f.get("kind").and_then(|k| k.as_i64()), Some(3));
}

/// 文档从未打开时，补全返回空数组，不能报错。
#[test]
fn completion_empty_array_for_unknown_doc() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-never-opened.lm";
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(0.0)),
                ("character".into(), Json::Num(0.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/completion", &params);
    match resp.get("result") {
        Some(Json::Arr(a)) => assert!(a.is_empty(), "未打开文档应返回空数组：{:?}", a),
        other => panic!("result 应为空数组，实际：{:?}", other),
    }
}

/// 多字节位置换算：LSP 列是 UTF-16 码元，编译器内部是字节列。
/// 中文 1 字符 = 1 码元 / 3 字节；emoji（补充平面）= 2 码元 / 4 字节。
#[test]
fn utf16_position_roundtrip_with_chinese_and_emoji() {
    // 你好 = 6 字节 2 码元；😀 = 4 字节 2 码元；abc = 3 字节 3 码元
    let src = "你好😀abc";
    let map = LineMap::new(src);

    // UTF-16 列 → 字节偏移
    assert_eq!(map.offset_at(0, 2), Some(6), "“你好”之后的字节偏移");
    assert_eq!(map.offset_at(0, 4), Some(10), "😀 之后的字节偏移");
    assert_eq!(map.offset_at(0, 7), Some(13), "行尾字节偏移");
    // 字节偏移 → UTF-16 列（往返一致）
    assert_eq!(map.lsp_pos(6), (0, 2));
    assert_eq!(map.lsp_pos(10), (0, 4));
    assert_eq!(map.lsp_pos(13), (0, 7));

    // 含中文注释的行：标识符在 ASCII 段，列换算不应被前面的中文带偏
    let src2 = "-- 这是一行中文注释\nfunction main(): void\nend\n";
    let map2 = LineMap::new(src2);
    // `main` 起始于第 2 行（0-based 1），`function ` 占 9 列
    let off = map2.offset_at(1, 9).expect("行内偏移");
    assert_eq!(&src2[off..off + 4], "main");
    assert_eq!(map2.lsp_pos(off), (1, 9));
}
