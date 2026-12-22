//! S26：`textDocument/references` 集成测试，真实 stdio JSON-RPC 会话。
//!
//! 覆盖：
//! ① 同文件：函数定义 + 两处调用，返回全部引用位置；
//! ② 跨文件：import 进来的函数，定义位置 + 调用位置都要返回；
//! ③ 跨依赖根（A→B→C 传递）：引用能落到间接依赖 C 的定义处；
//! ④ 局部变量：只收当前作用域内的出现，别的函数里同名局部不算；
//! ⑤ 符号不存在：返回空数组 `[]`，不崩、不中断会话；
//! ⑥ initialize 如实声明 `referencesProvider`。

mod common;

use common::Json;

/// 原子落盘：先写 `.tmp~` 再 rename，避免并行用例读到截断的半个文件。
fn write_atomic(path: &std::path::Path, content: &str) {
    let tmp = path.with_extension("tmp~");
    std::fs::write(&tmp, content).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

fn refs_request(lsp: &mut common::Lsp, uri: &str, line: u32, col: u32) -> Json {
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
    lsp.request("textDocument/references", &params)
}

/// 从 references 响应里取出位置列表：`result: [{ uri, range: { start: { line, character } } }]`。
fn locs(resp: &Json) -> Vec<(String, i64, i64)> {
    let Some(Json::Arr(arr)) = resp.get("result") else {
        panic!("references 响应 result 应为数组: {:?}", resp);
    };
    arr.iter()
        .map(|loc| {
            let uri = loc
                .get("uri")
                .and_then(|u| u.as_str())
                .unwrap_or_default()
                .to_string();
            let start = loc.get("range").and_then(|r| r.get("start")).expect("range.start");
            let line = start.get("line").and_then(|v| v.as_i64()).unwrap_or(-1);
            let col = start.get("character").and_then(|v| v.as_i64()).unwrap_or(-1);
            (uri, line, col)
        })
        .collect()
}

/// ① 同文件函数：定义 + 两处调用，三处引用全部返回，行列正确。
#[test]
fn refs_same_file_function() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    write_atomic(
        &main,
        "function helper(): void\n    print(\"h\")\nend\n\nfunction main(): void\n    helper()\n    helper()\nend\n",
    );
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, &std::fs::read_to_string(&main).unwrap());

    // main 内第一处 `helper()`：第 6 行（0-based 5），helper 起始列 4
    let resp = refs_request(&mut lsp, &uri, 5, 4);
    let mut got = locs(&resp);
    got.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)));

    let expect = vec![
        (uri.clone(), 0, 9), // helper 定义行
        (uri.clone(), 5, 4),  // 第一处调用
        (uri.clone(), 6, 4),  // 第二处调用
    ];
    assert_eq!(got, expect, "同文件函数引用应为 3 处");
}

/// ② 跨文件 import：a 引入 b 的 `val`，定义位置（b.lm）+ 调用位置（a.lm）都要返回。
#[test]
fn refs_cross_file_imported_function() {
    let dir = common::Lsp::tmp_dir();
    let b = dir.join("b.lm");
    let a = dir.join("a.lm");
    write_atomic(&b, "function val(): void\n    print(\"b\")\nend\n");
    write_atomic(&a, "import \"b.lm\"\nfunction main(): void\n    val()\nend\n");
    let uri_a = format!("file://{}", a.display());
    let expect_b = format!("file://{}", std::fs::canonicalize(&b).unwrap().display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(&a).unwrap());

    // a 内 `val()`：第 3 行（0-based 2），val 起始列 4
    let resp = refs_request(&mut lsp, &uri_a, 2, 4);
    let mut got = locs(&resp);
    got.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.cmp(&y.1)));

    let expect = vec![
        (uri_a.clone(), 2, 4),  // a 里的调用
        (expect_b.clone(), 0, 9), // b 里的定义
    ];
    assert_eq!(got, expect, "跨文件引用应包含定义处与调用处");
}

/// ③ 跨依赖根（传递 A→B→C）：main 里引用 C 的 `answer`，定义位置要落到 c/c.lm。
#[test]
fn refs_reaches_transitive_dep_root() {
    let dir = common::Lsp::tmp_dir();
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
    let main_text = "import \"c.lm\"\n\nfunction main(): int\n    print(answer());\n    return 0\nend\n";
    write_atomic(&main, main_text);
    let uri_a = format!("file://{}", main.display());
    let expect_c = format!("file://{}", std::fs::canonicalize(c.join("c.lm")).unwrap().display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, main_text);

    // main 内 `print(answer())`：第 4 行（0-based 3），answer 在 `print(` 之后，起始列 10
    let resp = refs_request(&mut lsp, &uri_a, 3, 10);
    let mut got = locs(&resp);
    got.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.cmp(&y.1)));

    let expect = vec![
        (uri_a.clone(), 3, 10),      // main.lm 里的调用
        (expect_c.clone(), 0, 16), // c/c.lm 里的定义
    ];
    assert_eq!(got, expect, "传递依赖根上的引用应落到 C 的定义处");
}

/// ④ 局部变量：只收当前作用域内的出现；别的函数里同名局部不算引用。
#[test]
fn refs_local_scope_filtered() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    write_atomic(
        &main,
        "function main(): void\n    local x: int = 1\n    print(x)\nend\n\nfunction other(): void\n    local x: int = 2\n    print(x)\nend\n",
    );
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, &std::fs::read_to_string(&main).unwrap());

    // main 内 `print(x)`：第 3 行（0-based 2），x 起始列 10
    let resp = refs_request(&mut lsp, &uri, 2, 10);
    let mut got = locs(&resp);
    got.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)));

    // 只应有 main 作用域内两处：local x（行 1）+ print(x)（行 2）；other 的 x 排除。
    let expect = vec![(uri.clone(), 1, 10), (uri.clone(), 2, 10)];
    assert_eq!(got, expect, "局部变量引用必须按作用域过滤");
}

/// ⑤ 符号不存在：返回空数组 `[]`，不崩；随后再发 hover 服务仍正常响应。
#[test]
fn refs_unknown_symbol_empty_array_and_alive() {
    let dir = common::Lsp::tmp_dir();
    let main = dir.join("main.lm");
    write_atomic(&main, "function main(): void\n    nosuchfn();\nend\n");
    let uri = format!("file://{}", main.display());

    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri, &std::fs::read_to_string(&main).unwrap());

    // 未知符号 references → 空数组
    let resp = refs_request(&mut lsp, &uri, 1, 4);
    match resp.get("result") {
        Some(Json::Arr(arr)) => assert!(arr.is_empty(), "未知符号 references 应为空数组"),
        other => panic!("未知符号 references 应为空数组，实际：{:?}", other),
    }

    // 存活证据：空白位置 hover 返回 null，不断流 / 报错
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

/// ⑥ initialize 如实声明 `referencesProvider`。
#[test]
fn capabilities_advertise_references() {
    let lsp = common::Lsp::spawn();
    let caps = lsp.capabilities().expect("initialize 带 capabilities");
    assert_eq!(
        caps.get("referencesProvider").and_then(|v| match v {
            Json::Bool(b) => Some(*b),
            _ => None,
        }),
        Some(true)
    );
}
