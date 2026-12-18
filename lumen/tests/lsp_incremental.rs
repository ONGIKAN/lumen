//! `textDocument/didChange` 增量同步（textDocumentSync = 2）集成测试。
//!
//! 全部走真实 `lumen lsp` 子进程 + stdio JSON-RPC（Content-Length 帧）：
//!   - 连续多条带 range 的增量编辑之后，completion 结果必须与「一次性全量替换同一最终文本」
//!     逐字节一致；
//!   - range 定位按 UTF-16 码元，含中文行与 emoji（补充平面，2 个码元）的编辑各覆盖一条；
//!   - 越界 range（行号超界 / 列超行尾 / start > end）不许 panic，服务继续响应；
//!   - 无 range 的全量替换路径回归不破。

mod common;

use common::Json;

/// 深度比较两个迷你 JSON 值；响应帧体一致时这里必然相等。
fn json_eq(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Null, Json::Null) => true,
        (Json::Bool(x), Json::Bool(y)) => x == y,
        (Json::Num(x), Json::Num(y)) => x == y,
        (Json::Str(x), Json::Str(y)) => x == y,
        (Json::Arr(x), Json::Arr(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(u, v)| json_eq(u, v))
        }
        (Json::Obj(x), Json::Obj(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, v)| match y.iter().find(|(n, _)| n == k) {
                    Some((_, w)) => json_eq(v, w),
                    None => false,
                })
        }
        _ => false,
    }
}

/// 初始文本 A（0-based 行号见注释）。
const INITIAL: &str = "\
-- 注释行 alpha
function foo(): void
    print(\"😀hi\")
end

function stub(): void
    nop()
end

function main(): void
    foo()
end
";

/// 增量编辑序列收敛到的最终文本 T。
const FINAL: &str = "\
-- 注释行 阿尔法
function foo(): void
    print(\"😀你好\")
end

function main(): void
    foo()
    bar()
end
";

fn completion_params(uri: &str, line: u32) -> Json {
    Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(line as f64)),
                ("character".into(), Json::Num(0.0)),
            ]),
        ),
    ])
}

/// 把一条增量编辑组装成 contentChanges 元素。
fn ranged_change(line: u32, start_col: u32, end_line: u32, end_col: u32, text: &str) -> Json {
    Json::Obj(vec![
        (
            "range".into(),
            Json::Obj(vec![
                (
                    "start".into(),
                    Json::Obj(vec![
                        ("line".into(), Json::Num(line as f64)),
                        ("character".into(), Json::Num(start_col as f64)),
                    ]),
                ),
                (
                    "end".into(),
                    Json::Obj(vec![
                        ("line".into(), Json::Num(end_line as f64)),
                        ("character".into(), Json::Num(end_col as f64)),
                    ]),
                ),
            ]),
        ),
        ("text".into(), Json::Str(text.into())),
    ])
}

/// initialize 必须回报增量同步（textDocumentSync = 2）。
#[test]
fn initialize_reports_incremental_sync() {
    let lsp = common::Lsp::spawn();
    let caps = lsp.capabilities().expect("initialize 带回 capabilities");
    let sync = caps
        .get("textDocumentSync")
        .and_then(|v| v.as_i64())
        .expect("textDocumentSync 是数字");
    assert_eq!(sync, 2, "应为增量同步 2，实际：{}", sync);
}

/// 多条增量编辑（中文行替换、emoji 行替换、跨多行删除、行内插入）之后，
/// completion 与一次性全量替换最终文本逐字节一致。
#[test]
fn incremental_edits_match_full_replace() {
    let uri = "file:///lumen-test-incremental.lm";

    // 会话 1：开 A，连吃 4 条增量编辑
    let mut s1 = common::Lsp::spawn();
    s1.did_open(uri, INITIAL);

    // ① 中文行：line 0 把 `alpha`（col 7..12）换成 `阿尔法`；起始列在「注释行」
    //    三个中文字之后，按字节口径会切进中文字节中间，必须走 UTF-16 码元口径。
    // ② emoji 行：line 2 把 `hi`（col 13..15）换成 `你好`；`hi` 紧跟在 😀（2 个
    //    UTF-16 码元 / 4 字节 UTF-8）之后，起始列同样必须按 UTF-16 换算。
    // ③ 跨多行删除：line 5..9 整段 stub 函数 + 其后空行
    // ④ 行内插入：main 里 `foo()` 行尾追加一行 `    bar()`
    let edits = [
        ranged_change(0, 7, 0, 12, "阿尔法"),
        ranged_change(2, 13, 2, 15, "你好"),
        ranged_change(5, 0, 9, 0, ""),
        ranged_change(6, 9, 6, 9, "\n    bar()"),
    ];
    s1.did_change(uri, &edits);

    let raw1 = s1.request_raw("textDocument/completion", &completion_params(uri, 6));
    let resp1 = common::parse_json(&raw1).expect("会话 1 响应是合法 JSON");

    // 会话 2：直接开最终文本 T（等价的一次性全量替换）
    let mut s2 = common::Lsp::spawn();
    s2.did_open(uri, FINAL);
    let raw2 = s2.request_raw("textDocument/completion", &completion_params(uri, 6));
    let resp2 = common::parse_json(&raw2).expect("会话 2 响应是合法 JSON");

    // 逐字节一致：帧体字符串相等；结构再深比一遍兜底。
    assert_eq!(raw1, raw2, "增量路径与全量路径响应帧体不一致");
    assert!(json_eq(&resp1, &resp2), "增量路径与全量路径响应结构不一致");

    // 两边都应只看到最终文本里的函数 foo / main，被删掉的 stub 不应出现。
    let items = match resp1.get("result") {
        Some(Json::Arr(a)) => a,
        other => panic!("result 应为数组，实际：{:?}", other),
    };
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|i| i.get("label").and_then(|l| l.as_str()))
        .collect();
    assert!(labels.contains(&"foo"), "缺 foo：{:?}", labels);
    assert!(labels.contains(&"main"), "缺 main：{:?}", labels);
    assert!(!labels.contains(&"stub"), "被删除的 stub 仍在候选里：{:?}", labels);
}

/// 越界 range：行号超界、列超行尾、start > end，都不许 panic，进程仍能响应下一个请求。
#[test]
fn out_of_range_ranges_are_ignored_or_clamped_without_panic() {
    let uri = "file:///lumen-test-invalid-range.lm";
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(uri, INITIAL);

    // ① 行号超界（99 行）：按规范截断到文档末尾，不 panic
    // ② 列超行尾（line 0 col 999）：夹到行尾，不 panic
    // ③ start > end（line 2 col 5 → line 0 col 0）：非法 range，忽略本次编辑
    let invalid = [
        ranged_change(99, 0, 99, 0, "X"),
        ranged_change(0, 999, 0, 999, "Y"),
        ranged_change(2, 5, 0, 0, "Z"),
    ];
    lsp.did_change(uri, &invalid);

    // 服务必须还活着：completion 正常回一个数组，而不是卡死 / 退出。
    let resp = lsp.request("textDocument/completion", &completion_params(uri, 9));
    match resp.get("result") {
        Some(Json::Arr(a)) => assert!(!a.is_empty(), "越界编辑后补全不应为空"),
        other => panic!("越界编辑后 result 应为数组，实际：{:?}", other),
    }

    // 再来一条合法增量编辑，确认服务状态可继续推进。
    lsp.did_change(
        uri,
        &[ranged_change(1, 9, 1, 12, "foo")],
    );
    let resp2 = lsp.request("textDocument/completion", &completion_params(uri, 9));
    assert!(resp2.get("result").is_some(), "合法编辑后应正常响应");
}

/// CRLF 换行下的增量编辑：跨多行删除 + 行内插入，结果与一次性全量替换逐字节一致。
#[test]
fn crlf_range_edits_match_full_replace() {
    let uri = "file:///lumen-test-crlf.lm";
    let initial = [
        "function foo(): void",
        "    print(\"a\")",
        "end",
        "",
        "function stub(): void",
        "    nop()",
        "end",
        "",
        "function main(): void",
        "    foo()",
        "end",
        "",
    ]
    .join("\r\n");
    let final_text = [
        "function foo(): void",
        "    print(\"a\")",
        "end",
        "",
        "function main(): void",
        "    foo()",
        "    bar()",
        "end",
        "",
    ]
    .join("\r\n");

    let mut s1 = common::Lsp::spawn();
    s1.did_open(uri, &initial);
    // 删除 stub 块及其后空行（原 line 4..8）；再在 main 的 foo() 行尾插入 bar() 行
    s1.did_change(
        uri,
        &[
            ranged_change(4, 0, 8, 0, ""),
            ranged_change(6, 9, 6, 9, "\r\n    bar()"),
        ],
    );
    let raw1 = s1.request_raw("textDocument/completion", &completion_params(uri, 6));

    let mut s2 = common::Lsp::spawn();
    s2.did_open(uri, &final_text);
    let raw2 = s2.request_raw("textDocument/completion", &completion_params(uri, 6));

    assert_eq!(raw1, raw2, "CRLF 增量路径与全量路径响应帧体不一致");
}

/// 无 range 的全量替换路径回归：老客户端发整条文本，文档应被整体覆盖。
#[test]
fn full_replace_without_range_still_works() {
    let uri = "file:///lumen-test-full-replace.lm";
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(uri, INITIAL);

    // 单条不带 range 的 change = 全量替换成 T
    lsp.did_change(
        uri,
        &[Json::Obj(vec![("text".into(), Json::Str(FINAL.into()))])],
    );

    let resp = lsp.request("textDocument/completion", &completion_params(uri, 6));
    let items = match resp.get("result") {
        Some(Json::Arr(a)) => a,
        other => panic!("result 应为数组，实际：{:?}", other),
    };
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|i| i.get("label").and_then(|l| l.as_str()))
        .collect();
    assert!(labels.contains(&"foo"), "全量替换后缺 foo：{:?}", labels);
    assert!(labels.contains(&"main"), "全量替换后缺 main：{:?}", labels);
    assert!(!labels.contains(&"stub"), "全量替换后旧文本 stub 仍在：{:?}", labels);
}
