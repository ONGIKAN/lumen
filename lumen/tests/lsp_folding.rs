//! S38：`textDocument/foldingRange` 集成测试，真实 stdio JSON-RPC 会话。
//!
//! 覆盖：
//! ① 三层嵌套 if：外层 if / 内层 if / 最内层 if 的 then/else 分支体都出折叠区间；
//! ② for + while 循环体；
//! ③ 多行块注释；
//! ④ 连续 import 段（≥2 行）；
//! ⑤ 空文件返回 `[]`；
//! ⑥ initialize 如实声明 `foldingRangeProvider`。

mod common;

use common::Json;

fn fold_request(lsp: &mut common::Lsp, uri: &str) -> Json {
    let params = Json::Obj(vec![(
        "textDocument".into(),
        Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
    )]);
    lsp.request("textDocument/foldingRange", &params)
}

fn folds(resp: &Json) -> Vec<(i64, i64, Option<String>)> {
    match resp.get("result") {
        Some(Json::Arr(arr)) => arr
            .iter()
            .map(|f| {
                let s = f.get("startLine").and_then(|v| v.as_i64()).unwrap_or(-1);
                let e = f.get("endLine").and_then(|v| v.as_i64()).unwrap_or(-1);
                let kind = f.get("kind").and_then(|k| k.as_str()).map(|s| s.to_string());
                (s, e, kind)
            })
            .collect(),
        other => panic!("foldingRange 响应 result 应为数组: {:?}", other),
    }
}

fn has(fs: &[(i64, i64, Option<String>)], s: i64, e: i64) -> bool {
    fs.iter().any(|(s0, e0, _)| *s0 == s && *e0 == e)
}

/// ① 三层嵌套 if：逐分支断言起止行（不是只断言非空）。
#[test]
fn folds_nested_if() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    let text = "function main(): void\n    if a > 0 then\n        if b > 0 then\n            if c > 0 then\n                print(\"deep\")\n            else\n                print(\"else3\")\n            end\n        end\n    end\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let fs = folds(&fold_request(&mut lsp, &uri));
    // 函数体：0..10
    assert!(has(&fs, 0, 10), "缺函数体折叠: {:?}", fs);
    // 外层 if（a>0）：then 臂 1..9
    assert!(has(&fs, 1, 9), "缺外层 if 折叠: {:?}", fs);
    // 中层 if（b>0）：then 臂 2..8
    assert!(has(&fs, 2, 8), "缺中层 if 折叠: {:?}", fs);
    // 最内层 then 臂：3..5；else 臂：5..7
    assert!(has(&fs, 3, 5), "缺最内层 then 臂折叠: {:?}", fs);
    assert!(has(&fs, 5, 7), "缺最内层 else 臂折叠: {:?}", fs);

    // 不许出现 endLine < startLine
    for (s, e, _) in &fs {
        assert!(e >= s, "非法折叠区间 endLine < startLine: {}..{}", s, e);
    }
}

/// ② for + while：两个循环体各出一条折叠区间。
#[test]
fn folds_for_and_while() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    let text = "function main(): void\n    for i = 1, 10 do\n        print(i)\n    end\n    while i < 10 do\n        i = i + 1\n    end\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let fs = folds(&fold_request(&mut lsp, &uri));
    assert!(has(&fs, 0, 7), "缺函数体折叠: {:?}", fs);
    assert!(has(&fs, 1, 3), "缺 for 循环体折叠: {:?}", fs);
    assert!(has(&fs, 4, 6), "缺 while 循环体折叠: {:?}", fs);
}

/// ③ 多行块注释：0..4，kind 为 comment。
#[test]
fn folds_block_comment() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    let text = "--[[\nmulti\nline\ncomment\n]]\nfunction main(): void\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let fs = folds(&fold_request(&mut lsp, &uri));
    let comment = fs.iter().find(|(_, _, k)| k.as_deref() == Some("comment"));
    assert_eq!(comment, Some(&(0, 4, Some("comment".into()))), "块注释折叠应为 0..4: {:?}", fs);
}

/// ④ 连续 import 段：0..2，kind 为 imports。
#[test]
fn folds_consecutive_imports() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    let text = "import \"a.lm\"\nimport \"b.lm\"\nimport \"c.lm\"\nfunction main(): void\nend\n";
    common::Lsp::write_atomic(&main, text);
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, text);

    let fs = folds(&fold_request(&mut lsp, &uri));
    let imports = fs.iter().find(|(_, _, k)| k.as_deref() == Some("imports"));
    assert_eq!(imports, Some(&(0, 2, Some("imports".into()))), "连续 import 折叠应为 0..2: {:?}", fs);
}

/// ⑤ 空文件：返回空数组 `[]`。
#[test]
fn folds_empty_file() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    common::Lsp::write_atomic(&main, "");
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, "");

    let resp = fold_request(&mut lsp, &uri);
    match resp.get("result") {
        Some(Json::Arr(arr)) => assert!(arr.is_empty(), "空文件折叠应为空数组"),
        other => panic!("空文件应返回空数组，实际：{:?}", other),
    }
}

/// ⑥ initialize 如实声明 `foldingRangeProvider`。
#[test]
fn capabilities_advertise_folding() {
    let lsp = common::Lsp::spawn();
    let caps = lsp.capabilities().expect("initialize 带 capabilities");
    assert_eq!(
        caps.get("foldingRangeProvider").and_then(|v| match v {
            Json::Bool(b) => Some(*b),
            _ => None,
        }),
        Some(true)
    );
}
