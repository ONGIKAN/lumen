//! S26：LSP 依赖根的**传递**解析（A → B → C），真实 stdio JSON-RPC 会话。
//!
//! 工程结构：
//! ```text
//! <tmp>/a/lumen.toml      [deps] b = "../b"
//! <tmp>/a/src/main.lm     import "c.lm"  → 调用 answer()
//! <tmp>/b/lumen.toml      [deps] c = "../c"
//! <tmp>/c/c.lm            export function answer(): int
//! ```
//! 编译侧（loader / `resolved_deps_transitive`）会把 A 的依赖根与 B 的依赖根一起展开，
//! 所以 A 里 `import "c.lm"` 能落到 C。LSP 必须跟上同口径：
//! ① 在 A 的 main.lm 里对 C 的 `answer` 请求 definition，必须跳到 c/c.lm 正确行列；
//! ② 同一符号的 hover 能取到签名；
//! ③ 成环依赖（A ↔ B）不能死循环：服务照常响应，未知符号返回 null / 空数组。

mod common;

use common::Json;
use std::path::PathBuf;

/// 原子落盘：先写 `.tmp~` 再 rename，避免并行用例读到截断的半个文件。
fn write_atomic(path: &std::path::Path, content: &str) {
    let tmp = path.with_extension("tmp~");
    std::fs::write(&tmp, content).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

/// 造 A→B→C 三层工程，返回 `(main.lm uri, c.lm 路径)`。
///
/// ```text
/// a/lumen.toml   [deps] b = "../b"
/// b/lumen.toml   [deps] c = "../c"
/// c/c.lm         export function answer(): int
/// a/src/main.lm  import "c.lm" / answer()
/// ```
fn write_abc_project(dir: &std::path::Path) -> (String, PathBuf) {
    let a = dir.join("a");
    let b = dir.join("b");
    let c = dir.join("c");
    std::fs::create_dir_all(a.join("src")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::create_dir_all(&c).unwrap();

    write_atomic(&a.join("lumen.toml"), "[deps]\nb = \"../b\"\n");
    write_atomic(&b.join("lumen.toml"), "[deps]\nc = \"../c\"\n");
    write_atomic(
        &c.join("c.lm"),
        "export function answer(): int\n  return 777\nend\n",
    );
    let main = a.join("src").join("main.lm");
    write_atomic(
        &main,
        "import \"c.lm\"\n\nfunction main(): int\n    print(answer());\n    return 0\nend\n",
    );
    let uri = format!("file://{}", main.display());
    (uri, c.join("c.lm"))
}

fn definition_request(lsp: &mut common::Lsp, uri: &str, line: u32, col: u32) -> Json {
    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(line as f64)),
                ("character".into(), Json::Num(col as f64)),
            ]),
        ),
    ]);
    lsp.request("textDocument/definition", &params)
}

/// ① 三层传递：A 的 main.lm 里调用 C 的 `answer`，definition 必须落到 c/c.lm，
///    行号 / 列号正确（不是只在单级依赖上通过）。
#[test]
fn definition_jumps_to_transitive_c() {
    let dir = common::Lsp::tmp_dir();
    let (uri_a, c_file) = write_abc_project(&dir);
    let expect_uri = format!("file://{}", std::fs::canonicalize(&c_file).unwrap().display());

    let mut lsp = common::Lsp::spawn();
    // didOpen 用 main.lm 自身文本
    let main_text = "import \"c.lm\"\n\nfunction main(): int\n    print(answer());\n    return 0\nend\n";
    lsp.did_open(&uri_a, main_text);

    // main 内 `print(answer())`：第 4 行（0-based 3），answer 在 `print(` 之后，起始列 10
    let resp = definition_request(&mut lsp, &uri_a, 3, 10);
    let loc = resp.get("result").expect("三层依赖跳转 result 不是 null");
    assert_eq!(
        loc.get("uri").and_then(|u| u.as_str()),
        Some(expect_uri.as_str()),
        "definition 应经过 B 落到 C 的 c.lm"
    );
    let start = loc.get("range").and_then(|r| r.get("start")).expect("range.start");
    // `export function answer`：answer 在第 1 行（0-based 0），`export function ` 占 16 列
    assert_eq!(start.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(start.get("character").and_then(|v| v.as_i64()), Some(16));
    let end = loc.get("range").and_then(|r| r.get("end")).expect("range.end");
    assert_eq!(end.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(end.get("character").and_then(|v| v.as_i64()), Some(22));
}

/// ② 同一传递依赖符号的 hover 也能取到签名（走 Workspace 传递 import 路径）。
#[test]
fn hover_resolves_transitive_c_function() {
    let dir = common::Lsp::tmp_dir();
    let (uri_a, _c_file) = write_abc_project(&dir);
    let main_text = "import \"c.lm\"\n\nfunction main(): int\n    print(answer());\n    return 0\nend\n";
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, main_text);

    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri_a.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(3.0)),
                ("character".into(), Json::Num(10.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    let value = resp
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|c| c.get("value"))
        .and_then(|v| v.as_str())
        .expect("传递依赖的 answer hover 应有内容");
    assert_eq!(value, "function answer() -> int", "实际：{value}");
}

/// ③ 成环依赖（A ↔ B）不能死循环：服务照常响应，未知符号 definition 返回 null、
///    references 返回空数组，随后仍能正常应答（进程存活证据）。
#[test]
fn cycle_deps_do_not_hang() {
    let dir = common::Lsp::tmp_dir();
    let a = dir.join("a");
    let b = dir.join("b");
    std::fs::create_dir_all(a.join("src")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    write_atomic(&a.join("lumen.toml"), "[deps]\nb = \"../b\"\n");
    write_atomic(&b.join("lumen.toml"), "[deps]\na = \"../a\"\n");
    let main = a.join("src").join("main.lm");
    write_atomic(
        &main,
        "function main(): int\n    nosuchfn();\n    return 0\nend\n",
    );
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, &std::fs::read_to_string(&main).unwrap());

    // 未知符号 definition → null，不崩、不挂起
    let resp = definition_request(&mut lsp, &uri, 1, 4);
    match resp.get("result") {
        Some(Json::Null) => {}
        other => panic!("成环工程里未知符号应返回 null，实际：{:?}", other),
    }

    // 未知符号 references → 空数组，不是 null、不是错误
    let refs_params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri.clone()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(1.0)),
                ("character".into(), Json::Num(4.0)),
            ]),
        ),
    ]);
    let resp2 = lsp.request("textDocument/references", &refs_params);
    match resp2.get("result") {
        Some(Json::Arr(arr)) => assert!(arr.is_empty(), "未知符号 references 应为空数组"),
        other => panic!("未知符号 references 应为空数组，实际：{:?}", other),
    }

    // 存活证据：再发一次 hover，返回 null 而不是断流 / 报错
    let hover_params = Json::Obj(vec![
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
    let resp3 = lsp.request("textDocument/hover", &hover_params);
    match resp3.get("result") {
        Some(Json::Null) => {}
        other => panic!("成环工程服务应继续正常响应（null），实际：{:?}", other),
    }
}
