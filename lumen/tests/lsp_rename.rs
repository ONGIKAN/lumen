//! `textDocument/rename` 集成测试：起真实 `lumen lsp` 子进程，按 Content-Length
//! 帧喂 JSON-RPC，断言 WorkspaceEdit 的范围、newText 与拒绝 / 冲突错误。

mod common;

use common::Json;
use lumen::lsp_index::LineMap;

fn rename_request(
    lsp: &mut common::Lsp,
    uri: &str,
    line: u32,
    character: u32,
    new_name: &str,
) -> Json {
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(line as f64)),
                ("character".into(), Json::Num(character as f64)),
            ]),
        ),
        ("newName".into(), Json::Str(new_name.into())),
    ]);
    lsp.request("textDocument/rename", &params)
}

/// 从 WorkspaceEdit.changes 里取出指定 uri 的 TextEdit 数组。
fn edits_for<'a>(resp: &'a Json, uri: &str) -> &'a [Json] {
    let changes = resp
        .get("result")
        .expect("result 不是 null")
        .get("changes")
        .expect("缺少 changes");
    match changes {
        Json::Obj(m) => m
            .iter()
            .find(|(u, _)| u == uri)
            .map(|(_, e)| match e {
                Json::Arr(a) => a.as_slice(),
                _ => panic!("edits 应为数组"),
            })
            .expect("uri 没有 edits"),
        other => panic!("changes 应为对象，实际：{:?}", other),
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

/// 重命名当前文档内的函数：定义处 + 调用处都改，newText 为新名字。
#[test]
fn rename_function_single_document() {
    let mut lsp = common::Lsp::spawn();
    let text = "function greet(): void\n    print(\"hi\")\nend\n\nfunction main(): void\n    greet()\nend\n";
    let uri = "file:///lumen-test-rename-fn.lm";
    lsp.did_open(uri, text);

    // main 内 `greet()`：第 6 行（0-based 5），greet 起始列 4
    let resp = rename_request(&mut lsp, uri, 5, 4, "hello");
    let edits = edits_for(&resp, uri);
    assert_eq!(edits.len(), 2, "定义 + 调用两处：{:?}", edits);

    for e in edits {
        assert_eq!(e.get("newText").and_then(|n| n.as_str()), Some("hello"));
    }
    // 定义处：第 1 行（0-based 0），列 9..14
    let (sl, sc, el, ec) = edit_range(&edits[0]);
    assert_eq!((sl, sc, el, ec), (0, 9, 0, 14));
    // 调用处：第 6 行（0-based 5），列 4..9
    let (sl, sc, el, ec) = edit_range(&edits[1]);
    assert_eq!((sl, sc, el, ec), (5, 4, 5, 9));
}

/// 重命名局部变量：声明处 + 使用处都改，且编辑不出当前函数作用域。
#[test]
fn rename_local_variable() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    local x: int = 1\n    print(x)\nend\n";
    let uri = "file:///lumen-test-rename-local.lm";
    lsp.did_open(uri, text);

    // `print(x)` 里的 x：第 3 行（0-based 2），x 起始列 10
    let resp = rename_request(&mut lsp, uri, 2, 10, "y");
    let edits = edits_for(&resp, uri);
    assert_eq!(edits.len(), 2, "声明 + 使用两处：{:?}", edits);
    for e in edits {
        assert_eq!(e.get("newText").and_then(|n| n.as_str()), Some("y"));
        // 局部改名不出 main 函数体（第 1..3 行，0-based）
        let (sl, _, el, _) = edit_range(e);
        assert!(sl >= 1 && el <= 2, "编辑越出作用域：{:?}", e);
    }
}

/// 重命名形参：签名处 + 函数体内使用处都改。
#[test]
fn rename_parameter() {
    let mut lsp = common::Lsp::spawn();
    let text = "function add(a: int, b: int): int\n    return a + b\nend\n\nfunction main(): void\n    print(add(1, 2))\nend\n";
    let uri = "file:///lumen-test-rename-param.lm";
    lsp.did_open(uri, text);

    // 形参 a：第 1 行（0-based 0），列 11
    let resp = rename_request(&mut lsp, uri, 0, 11, "x");
    let edits = edits_for(&resp, uri);
    assert_eq!(edits.len(), 2, "形参 + 体内一处使用：{:?}", edits);
    for e in edits {
        assert_eq!(e.get("newText").and_then(|n| n.as_str()), Some("x"));
    }
}

/// 关键字不可重命名：返回 JSON-RPC error，不给出空 edits。
#[test]
fn reject_keyword() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    if true then\n    end\nend\n";
    let uri = "file:///lumen-test-rename-kw.lm";
    lsp.did_open(uri, text);

    // `if`：第 2 行（0-based 1），列 4
    let resp = rename_request(&mut lsp, uri, 1, 4, "x");
    let err = resp.get("error").expect("关键字应回 error");
    assert_eq!(err.get("code").and_then(|c| c.as_i64()), Some(-32602));
    assert!(
        err.get("message").and_then(|m| m.as_str()).unwrap_or("").contains("关键字"),
        "错误信息：{:?}",
        err
    );
    assert!(resp.get("result").is_none(), "不应同时给 result");
}

/// 内建函数名不可重命名。
#[test]
fn reject_builtin() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    print(1)\nend\n";
    let uri = "file:///lumen-test-rename-builtin.lm";
    lsp.did_open(uri, text);

    // `print`：第 2 行（0-based 1），列 4
    let resp = rename_request(&mut lsp, uri, 1, 4, "x");
    let err = resp.get("error").expect("内建函数应回 error");
    assert_eq!(err.get("code").and_then(|c| c.as_i64()), Some(-32602));
    assert!(
        err.get("message").and_then(|m| m.as_str()).unwrap_or("").contains("内建"),
        "错误信息：{:?}",
        err
    );
}

/// 入口函数 `main` 不可重命名。
#[test]
fn reject_main() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    print(1)\nend\n";
    let uri = "file:///lumen-test-rename-main.lm";
    lsp.did_open(uri, text);

    // `main`：第 1 行（0-based 0），列 9
    let resp = rename_request(&mut lsp, uri, 0, 9, "entry");
    let err = resp.get("error").expect("main 应回 error");
    assert_eq!(err.get("code").and_then(|c| c.as_i64()), Some(-32602));
    assert!(
        err.get("message").and_then(|m| m.as_str()).unwrap_or("").contains("main"),
        "错误信息：{:?}",
        err
    );
}

/// 非法 newName：数字开头、含连字符、是关键字，都拒绝。
#[test]
fn reject_invalid_new_name() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    local x: int = 1\n    print(x)\nend\n";
    let uri = "file:///lumen-test-rename-invalid.lm";
    lsp.did_open(uri, text);

    for bad in ["123x", "a-b", "end"] {
        let resp = rename_request(&mut lsp, uri, 2, 10, bad);
        let err = resp.get("error").expect("非法名字应回 error");
        assert_eq!(err.get("code").and_then(|c| c.as_i64()), Some(-32602));
        assert!(
            err.get("message").and_then(|m| m.as_str()).unwrap_or("").contains("合法标识符"),
            "错误信息：{:?}",
            err
        );
    }
}

/// 冲突：局部变量改名为当前作用域已有的名字 → error。
#[test]
fn reject_conflict_local() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    local x: int = 1\n    local y: int = 2\n    print(x)\nend\n";
    let uri = "file:///lumen-test-rename-conflict.lm";
    lsp.did_open(uri, text);

    // `print(x)`：第 4 行（0-based 3），x 起始列 10
    let resp = rename_request(&mut lsp, uri, 3, 10, "y");
    let err = resp.get("error").expect("冲突应回 error");
    assert_eq!(err.get("code").and_then(|c| c.as_i64()), Some(-32602));
    assert!(
        err.get("message").and_then(|m| m.as_str()).unwrap_or("").contains("已存在"),
        "错误信息：{:?}",
        err
    );
}

/// 冲突：顶层函数改名为同文档已有的函数名 → error。
#[test]
fn reject_conflict_top_level() {
    let mut lsp = common::Lsp::spawn();
    let text = "function greet(): void\nend\n\nfunction other(): void\nend\n\nfunction main(): void\n    greet()\nend\n";
    let uri = "file:///lumen-test-rename-conflict2.lm";
    lsp.did_open(uri, text);

    let resp = rename_request(&mut lsp, uri, 7, 4, "other");
    let err = resp.get("error").expect("冲突应回 error");
    assert_eq!(err.get("code").and_then(|c| c.as_i64()), Some(-32602));
    assert!(
        err.get("message").and_then(|m| m.as_str()).unwrap_or("").contains("已存在"),
        "错误信息：{:?}",
        err
    );
}

/// 光标不在标识符上：返回 error，不许静默给空 edits。
#[test]
fn reject_not_on_identifier() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    print(1)\nend\n";
    let uri = "file:///lumen-test-rename-none.lm";
    lsp.did_open(uri, text);

    // 缩空白处：第 2 行（0-based 1），列 0
    let resp = rename_request(&mut lsp, uri, 1, 0, "x");
    let err = resp.get("error").expect("非标识符应回 error");
    assert_eq!(err.get("code").and_then(|c| c.as_i64()), Some(-32602));
}

/// 重命名结构体（type）名：定义处、类型标注处、字面量处都改。
#[test]
fn rename_struct_type() {
    let mut lsp = common::Lsp::spawn();
    let text = "type Point = struct x: int, y: int end\n\nfunction main(): void\n    local p: Point = Point { x = 1, y = 2 };\nend\n";
    let uri = "file:///lumen-test-rename-type.lm";
    lsp.did_open(uri, text);

    // 标注处的 Point：第 4 行（0-based 3），4 格缩进后 `local p: ` 列 12，Point 列 13
    let resp = rename_request(&mut lsp, uri, 3, 13, "Pt");
    let edits = edits_for(&resp, uri);
    assert_eq!(edits.len(), 3, "定义 + 标注 + 字面量：{:?}", edits);
    for e in edits {
        assert_eq!(e.get("newText").and_then(|n| n.as_str()), Some("Pt"));
    }
    // 定义处：第 1 行（0-based 0），列 5..10
    let (sl, sc, el, ec) = edit_range(&edits[0]);
    assert_eq!((sl, sc, el, ec), (0, 5, 0, 10));
}

/// 未定义名字：不是可重命名的符号 → error。
#[test]
fn reject_unknown_symbol() {
    let mut lsp = common::Lsp::spawn();
    let text = "function main(): void\n    nosuch()\nend\n";
    let uri = "file:///lumen-test-rename-unknown.lm";
    lsp.did_open(uri, text);

    let resp = rename_request(&mut lsp, uri, 1, 4, "x");
    let err = resp.get("error").expect("未知符号应回 error");
    assert_eq!(err.get("code").and_then(|c| c.as_i64()), Some(-32602));
}

/// 跨文件：import 模块里的导出函数，WorkspaceEdit 同时包含当前文档引用与模块定义两处 uri。
#[test]
fn rename_cross_file_exported() {
    let dir = common::Lsp::tmp_dir();
    let b = dir.join("b.lm");
    std::fs::write(&b, "export function helper(): void\n    print(\"b\")\nend\n").unwrap();
    let a = dir.join("a.lm");
    std::fs::write(&a, "import \"b.lm\"\nfunction main(): void\n    helper()\nend\n").unwrap();

    let abs_b = std::fs::canonicalize(&b).unwrap();
    let expect_b = format!("file://{}", abs_b.display());
    let uri_a = format!("file://{}", a.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(&a).unwrap());

    // main 内 `helper()`：第 3 行（0-based 2），helper 起始列 4
    let resp = rename_request(&mut lsp, &uri_a, 2, 4, "helper2");
    let changes = resp.get("result").expect("跨文件 result 不是 null").get("changes").expect("缺少 changes");
    let m = match changes {
        Json::Obj(m) => m,
        other => panic!("changes 应为对象：{:?}", other),
    };
    // 两个 uri：当前文档 + 模块文件
    assert!(m.iter().any(|(u, _)| u == &uri_a), "缺当前文档 uri：{:?}", m);
    assert!(m.iter().any(|(u, _)| u == &expect_b), "缺模块 uri：{:?}", m);

    let edits_a = edits_for(&resp, &uri_a);
    let edits_b = edits_for(&resp, &expect_b);
    assert_eq!(edits_a.len(), 1, "当前文档一处引用：{:?}", edits_a);
    assert_eq!(edits_b.len(), 1, "模块一处定义：{:?}", edits_b);
    for e in edits_a.iter().chain(edits_b.iter()) {
        assert_eq!(e.get("newText").and_then(|n| n.as_str()), Some("helper2"));
    }
}

/// 未打开的文档：返回 null，不报错。
#[test]
fn rename_null_for_unknown_doc() {
    let mut lsp = common::Lsp::spawn();
    let uri = "file:///lumen-test-rename-never.lm";
    let resp = rename_request(&mut lsp, uri, 0, 0, "x");
    match resp.get("result") {
        Some(Json::Null) | None => {}
        other => panic!("未打开文档应返回 null，实际：{:?}", other),
    }
}

/// initialize 如实声明 renameProvider（不谎称支持没做的能力）。
#[test]
fn capabilities_advertise_rename() {
    let lsp = common::Lsp::spawn();
    let caps = lsp.capabilities().expect("initialize 带 capabilities");
    assert_eq!(caps.get("renameProvider").and_then(|v| match v {
        Json::Bool(b) => Some(*b),
        _ => None,
    }), Some(true));
}

/// 位置换算冒烟：LineMap 往返（0-based UTF-16 列 ↔ 字节偏移）。
#[test]
fn rename_position_roundtrip() {
    let src = "function greet(): void\nend\n";
    let map = LineMap::new(src);
    let off = map.offset_at(0, 9).expect("greet 起始偏移");
    assert_eq!(&src[off..off + 5], "greet");
    assert_eq!(map.lsp_pos(off), (0, 9));
}
