//! S21c：LSP 的 import 解析接入 `[deps]` 依赖根。
//!
//! 起真实 `lumen lsp` 子进程走 stdio JSON-RPC，覆盖：
//! ① 依赖根里的定义跳转：`main.lm` `import "util.lm"`，`util.lm` 位于 `[deps]` 声明的
//!    依赖根目录，definition 落到该文件；
//! ② 同目录优先：同目录也有 `util.lm` 时，必须解析到同目录那个，而不是依赖根；
//! ③ 依赖根里不存在该文件：返回空结果（null），进程不崩，随后仍能正常响应请求；
//! ④ 依赖根里的函数 hover 同样能取到签名（走 Workspace 传递 import 路径）。

mod common;

use common::Json;
use std::path::PathBuf;

/// 原子落盘：先写 `.tmp~` 再 rename，避免并行用例读到截断的半个文件。
fn write_atomic(path: &std::path::Path, content: &str) {
    let tmp = path.with_extension("tmp~");
    std::fs::write(&tmp, content).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

/// 落盘带 `[deps]` 的工程：
///
/// ```text
/// <dir>/proj/lumen.toml   [deps] lib = "../shared"
/// <dir>/proj/main.lm      import "util.lm"
/// <dir>/shared/util.lm    function depFn(): void
/// ```
///
/// 返回 `(main.lm 路径, main.lm uri, shared/util.lm 路径)`。
fn write_project(dir: &std::path::Path) -> (PathBuf, String, PathBuf) {
    let proj = dir.join("proj");
    let shared = dir.join("shared");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    write_atomic(&proj.join("lumen.toml"), "[deps]\nlib = \"../shared\"\n");

    let main = proj.join("main.lm");
    write_atomic(
        &main,
        "import \"util.lm\"\nfunction main(): void\n    depFn()\nend\n",
    );
    let util = shared.join("util.lm");
    write_atomic(
        &util,
        "function depFn(): void\n    print(\"dep root\")\nend\n",
    );
    let uri = format!("file://{}", main.display());
    (main, uri, util)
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

/// ① `depFn` 定义在依赖根 `shared/util.lm`，definition 必须落到那个文件，行号正确。
#[test]
fn definition_jumps_to_dep_root_file() {
    let dir = common::Lsp::tmp_dir();
    let (main, uri_a, util) = write_project(&dir);
    let expect_uri = format!("file://{}", std::fs::canonicalize(&util).unwrap().display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(&main).unwrap());

    // main 内 `depFn()`：第 3 行（0-based 2），depFn 起始列 4
    let resp = definition_request(&mut lsp, &uri_a, 2, 4);
    let loc = resp.get("result").expect("跨依赖根跳转 result 不是 null");
    assert_eq!(
        loc.get("uri").and_then(|u| u.as_str()),
        Some(expect_uri.as_str()),
        "definition 应落到依赖根的 util.lm"
    );
    let start = loc.get("range").and_then(|r| r.get("start")).expect("range.start");
    // depFn 定义在 util.lm 第 1 行（0-based 0），`function ` 占 9 列
    assert_eq!(start.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(start.get("character").and_then(|v| v.as_i64()), Some(9));
    let end = loc.get("range").and_then(|r| r.get("end")).expect("range.end");
    assert_eq!(end.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(end.get("character").and_then(|v| v.as_i64()), Some(14));
}

/// ② 同目录优先：`proj/util.lm` 与依赖根 `shared/util.lm` 同名共存时，
///    definition 必须解析到同目录那个。
#[test]
fn definition_same_dir_shadows_dep_root() {
    let dir = common::Lsp::tmp_dir();
    let (main, uri_a, _util) = write_project(&dir);

    // 同目录再放一个同名 util.lm
    let local_util = main.parent().unwrap().join("util.lm");
    write_atomic(
        &local_util,
        "function depFn(): void\n    print(\"same dir\")\nend\n",
    );
    let expect_uri = format!("file://{}", std::fs::canonicalize(&local_util).unwrap().display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(&main).unwrap());

    let resp = definition_request(&mut lsp, &uri_a, 2, 4);
    let loc = resp.get("result").expect("同目录跳转 result 不是 null");
    assert_eq!(
        loc.get("uri").and_then(|u| u.as_str()),
        Some(expect_uri.as_str()),
        "同目录存在 util.lm 时必须优先解析到同目录"
    );
    let start = loc.get("range").and_then(|r| r.get("start")).expect("range.start");
    assert_eq!(start.get("line").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(start.get("character").and_then(|v| v.as_i64()), Some(9));
}

/// ③ 依赖根里不存在该文件：definition 返回 null，不崩；
///    随后再发一次请求，服务仍正常响应（进程存活证据）。
#[test]
fn definition_missing_file_returns_null_and_server_alive() {
    let dir = common::Lsp::tmp_dir();
    let proj = dir.join("proj");
    let shared = dir.join("shared");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    write_atomic(&proj.join("lumen.toml"), "[deps]\nlib = \"../shared\"\n");
    let main = proj.join("main.lm");
    write_atomic(
        &main,
        "import \"ghost.lm\"\nfunction main(): void\n    ghostFn()\nend\n",
    );
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, &std::fs::read_to_string(&main).unwrap());

    // ghostFn 在同目录与依赖根都不存在 → null
    let resp = definition_request(&mut lsp, &uri, 2, 4);
    match resp.get("result") {
        Some(Json::Null) => {}
        other => panic!("缺失 import 应返回 null，实际：{:?}", other),
    }

    // 存活证据：空白位置再发一次 hover，返回 null 而不是错误 / 断流。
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
    let resp2 = lsp.request("textDocument/hover", &hover_params);
    match resp2.get("result") {
        Some(Json::Null) => {}
        other => panic!("服务应继续正常响应（null），实际：{:?}", other),
    }
}

/// ④ 依赖根函数的 hover 也能取到签名（走 Workspace 传递 import 解析路径）。
#[test]
fn hover_resolves_dep_root_function() {
    let dir = common::Lsp::tmp_dir();
    let (main, uri_a, _util) = write_project(&dir);

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(&main).unwrap());

    let params = Json::Obj(vec![
        (
            "textDocument".into(),
            Json::Obj(vec![("uri".into(), Json::Str(uri_a.into()))]),
        ),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(2.0)),
                ("character".into(), Json::Num(4.0)),
            ]),
        ),
    ]);
    let resp = lsp.request("textDocument/hover", &params);
    let value = resp
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|c| c.get("value"))
        .and_then(|v| v.as_str())
        .expect("depFn hover 应有内容");
    assert_eq!(value, "function depFn() -> void", "依赖根函数签名应给出，实际：{value}");
}
