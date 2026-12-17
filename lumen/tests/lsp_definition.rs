//! `textDocument/definition` 集成测试：函数 / 局部变量跳转、未定义名字返回 null、
//! import 进来的跨文件跳转，全部走真实 stdio JSON-RPC 会话。

mod common;

use common::Json;

/// 跳转到同文件函数定义：main 里调用 greet，应落到 greet 的定义行。
#[test]
fn definition_jumps_to_function() {
    let mut lsp = common::Lsp::spawn();
    let text = "function greet(): void\n    print(\"你好，世界\")\nend\n\nfunction main(): void\n    greet()\nend\n";
    let uri = "file:///lumen-test-def.lm";
    lsp.did_open(uri, text);

    // main 内 `greet()`：第 6 行（0-based 5），greet 起始列 4
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(5.0)),
                ("character".into(), Json::Num(4.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/definition", &params);
    let loc = resp.get("result").expect("result 不是 null");

    assert_eq!(loc.get("uri").and_then(|u| u.as_str()), Some(uri));
    let start = loc.get("range").and_then(|r| r.get("start")).expect("range.start");
    // greet 定义在第 1 行（0-based 0），`function ` 占 9 列，greet 从列 9 开始
    assert_eq!(start.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(start.get("character").and_then(|v| v.as_i64()), Some(9));
    let end = loc.get("range").and_then(|r| r.get("end")).expect("range.end");
    assert_eq!(end.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(end.get("character").and_then(|v| v.as_i64()), Some(14));
}

/// 局部变量：跳转到同函数内最近的 `local` 绑定。
#[test]
fn definition_jumps_to_local() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    local x: int = 1\n    print(x)\nend\n";
    let uri = "file:///lumen-test-local.lm";
    lsp.did_open(uri, text);

    // `print(x)` 里的 x：第 3 行（0-based 2），x 起始列 10
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(2.0)),
                ("character".into(), Json::Num(10.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/definition", &params);
    let loc = resp.get("result").expect("result 不是 null");
    assert_eq!(loc.get("uri").and_then(|u| u.as_str()), Some(uri));
    let start = loc.get("range").and_then(|r| r.get("start")).expect("range.start");
    // `local x`：x 在第 2 行（0-based 1），列 10
    assert_eq!(start.get("line").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(start.get("character").and_then(|v| v.as_i64()), Some(10));
}

/// 不存在的名字：返回 null，不许瞎指位置。
#[test]
fn definition_null_for_unknown_name() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    nosuchfn()\nend\n";
    let uri = "file:///lumen-test-null.lm";
    lsp.did_open(uri, text);

    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(1.0)),
                ("character".into(), Json::Num(4.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/definition", &params);
    match resp.get("result") {
        Some(Json::Null) | None => {}
        other => panic!("未定义名字应返回 null，实际：{:?}", other),
    }
}

/// 跨文件：import 进来的模块里的函数，跳转落到那个 .lm 文件。
#[test]
fn definition_jumps_across_imported_file() {
    let dir = common::Lsp::tmp_dir();
    let b = dir.join("b.lm");
    std::fs::write(
        &b,
        "function helper(): void\n    print(\"b 文件\")\nend\n",
    )
    .unwrap();
    let a = dir.join("a.lm");
    std::fs::write(&a, "import \"b.lm\"\nfunction main(): void\n    helper()\nend\n").unwrap();

    let abs_b = std::fs::canonicalize(&b).unwrap();
    let expect_uri = format!("file://{}", abs_b.display());
    let uri_a = format!("file://{}", a.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(&a).unwrap());

    // main 内 `helper()`：第 3 行（0-based 2），helper 起始列 4
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri_a.clone()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(2.0)),
                ("character".into(), Json::Num(4.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/definition", &params);
    let loc = resp.get("result").expect("跨文件跳转 result 不是 null");
    assert_eq!(loc.get("uri").and_then(|u| u.as_str()), Some(expect_uri.as_str()));
    let start = loc.get("range").and_then(|r| r.get("start")).expect("range.start");
    assert_eq!(start.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(start.get("character").and_then(|v| v.as_i64()), Some(9));
}
