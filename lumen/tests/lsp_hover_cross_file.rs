//! `textDocument/hover` 跨 import 集成测试（S21b）：结构体定义位于 import 文件
//! （含两层传递 import）时，字段链 hover 给出真实字段类型；环形 import 不死循环、
//! 不 panic、不超时；chan / future / shared 的真实方法给签名；拿不到类型仍写「未知类型」。
//!
//! 全部走真实 stdio JSON-RPC 会话，临时目录里落盘多个 `.lm` 文件。

mod common;

use common::Json;

fn hover_value(resp: &Json) -> Option<&str> {
    resp.get("result")?
        .get("contents")?
        .get("value")?
        .as_str()
}

fn utf16_len(c: char) -> u32 {
    if (c as u32) <= 0xFFFF {
        1
    } else {
        2
    }
}

/// 原子落盘：先写同目录的 `.tmp`，再 `rename` 覆盖目标。并行用例即便共用目录，
/// 也不会读到被截断的半个文件（`fs::write` 是截断后才写，读侧可能撞进空窗）。
fn write_atomic(path: &std::path::Path, content: &str) {
    let tmp = path.with_extension("tmp~");
    std::fs::write(&tmp, content).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

/// 行内某个符号起始位置的 UTF-16 码元列（`rfind` 取最后一次出现，用于字段访问链）。
fn col_of(line: &str, symbol: &str, last: bool) -> u32 {
    let start = if last {
        line.rfind(symbol).expect("符号在行内")
    } else {
        line.find(symbol).expect("符号在行内")
    };
    line[..start].chars().map(utf16_len).sum()
}

fn hover_at(lsp: &mut common::Lsp, uri: &str, line: u32, col: u32) -> Json {
    let params = Json::Obj(vec![
        ("textDocument".into(), Json::Obj(vec![("uri".into(), Json::Str(uri.into()))])),
        (
            "position".into(),
            Json::Obj(vec![
                ("line".into(), Json::Num(line as f64)),
                ("character".into(), Json::Num(col as f64)),
            ]),
        ),
    ]);
    lsp.request("textDocument/hover", &params)
}

/// 落盘三层文件：`x_c.lm`（第二层，传递 import）→ `x_b.lm`（第一层）→ `x_a.lm`（打开文档）。
///
/// ```text
/// x_c.lm:  type C = struct x: int, y: int end
///          type Deep = struct r: C end
///          function makeC(): C
/// x_b.lm:  import "x_c.lm"
///          type B = struct head: Deep, tag: string end
///          function makeB(): B
///          function makeCs(): C[]
///          function cmaps(): map[string, C]
/// x_a.lm:  import "x_b.lm"
///          function main(): int
///              local p = makeB();
///              local arr = makeCs();
///              local m: map[string, C] = cmaps();
///              local d = makeC();
///              ...
/// ```
fn write_cross_files(dir: &std::path::Path) -> String {
    let c_lines = vec![
        "type C = struct x: int, y: int end",
        "type Deep = struct r: C end",
        "function makeC(): C",
        "    return C { x = 1, y = 2 }",
        "end",
    ];
    write_atomic(&dir.join("x_c.lm"), &(c_lines.join("\n") + "\n"));

    let b_lines = vec![
        "import \"x_c.lm\"",
        "",
        "type B = struct head: Deep, tag: string end",
        "function makeB(): B",
        "    return B { head = Deep { r = C { x = 3, y = 4 } }, tag = \"b\" }",
        "end",
        "function makeCs(): C[]",
        "    return [C { x = 5, y = 6 }, C { x = 7, y = 8 }]",
        "end",
        "function cmaps(): map[string, C]",
        "    return { k = C { x = 9, y = 10 } }",
        "end",
    ];
    write_atomic(&dir.join("x_b.lm"), &(b_lines.join("\n") + "\n"));

    let a_lines = vec![
        "import \"x_b.lm\"",
        "",
        "function main(): int",
        "    local p = makeB();",
        "    local arr = makeCs();",
        "    local m: map[string, C] = cmaps();",
        "    local d = makeC();",
        "    local ch: chan[int] = chan[int](0);",
        "    local fu: future[int] = spawn makeC();",
        "    local sh: shared[int] = shared[int](0);",
        "    print(p.tag);",
        "    print(p.head.r.x);",
        "    print(arr[0].x);",
        "    print(m[\"k\"].x);",
        "    print(d.y);",
        "    print(p.nope);",
        "    print(ch.send);",
        "    print(ch.recv);",
        "    print(ch.close);",
        "    print(ch.is_closed);",
        "    print(ch.len);",
        "    print(fu.get);",
        "    print(sh.load);",
        "    print(sh.store);",
        "    print(sh.fetch_add);",
        "    print(sh.compare_exchange);",
        "    return 0",
        "end",
    ];
    let a = dir.join("x_a.lm");
    write_atomic(&a, &(a_lines.join("\n") + "\n"));

    format!("file://{}", a.display())
}

/// ① `p.tag`：B 定义在第一层 import（x_b.lm），字段 `tag: string` 跨文件给出。
#[test]
fn hover_field_from_direct_import() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 10 行 `    print(p.tag);`
    let line = "    print(p.tag);";
    let resp = hover_at(&mut lsp, &uri_a, 10, col_of(line, "tag", true));
    let value = hover_value(&resp).expect("p.tag 应有 hover 内容");
    assert_eq!(value, "tag: string", "第一层 import 结构体字段应给真实类型，实际：{value}");
}

/// ② `p.head.r.x`：B → Deep → C，Deep / C 定义在第二层传递 import（x_c.lm，a→b→c）。
#[test]
fn hover_chain_through_transitive_import() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 11 行 `    print(p.head.r.x);`
    let line = "    print(p.head.r.x);";
    let resp = hover_at(&mut lsp, &uri_a, 11, col_of(line, "x", true));
    let value = hover_value(&resp).expect("p.head.r.x 应有 hover 内容");
    assert_eq!(value, "x: int", "两层传递 import 上的结构体字段应给真实类型，实际：{value}");
}

/// ③ `arr[0].x`：数组元素类型 C 定义在第二层传递 import（x_c.lm）。
#[test]
fn hover_array_index_field_transitive() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 12 行 `    print(arr[0].x);`
    let line = "    print(arr[0].x);";
    let resp = hover_at(&mut lsp, &uri_a, 12, col_of(line, "x", true));
    let value = hover_value(&resp).expect("arr[0].x 应有 hover 内容");
    assert_eq!(value, "x: int", "数组元素结构体字段（传递 import）应给真实类型，实际：{value}");
}

/// ④ `m["k"].x`：映射值类型 C 定义在第二层传递 import（x_c.lm）。
#[test]
fn hover_map_index_field_transitive() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 13 行 `    print(m["k"].x);`
    let line = "    print(m[\"k\"].x);";
    let resp = hover_at(&mut lsp, &uri_a, 13, col_of(line, "x", true));
    let value = hover_value(&resp).expect("m[\"k\"].x 应有 hover 内容");
    assert_eq!(value, "x: int", "映射值结构体字段（传递 import）应给真实类型，实际：{value}");
}

/// ⑤ `d.y`：`d = makeC()`，makeC 在第二层传递 import（x_c.lm，a→b→c），返回 C。
#[test]
fn hover_func_call_ret_struct_transitive() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 14 行 `    print(d.y);`
    let line = "    print(d.y);";
    let resp = hover_at(&mut lsp, &uri_a, 14, col_of(line, "y", true));
    let value = hover_value(&resp).expect("d.y 应有 hover 内容");
    assert_eq!(value, "y: int", "跨文件函数返回结构体的字段应给真实类型，实际：{value}");
}

/// ⑥ 不存在的字段不编造：`p.nope`（B 无 nope 字段）保持「未知类型」。
#[test]
fn hover_unknown_field_stays_unknown() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 15 行 `    print(p.nope);`
    let line = "    print(p.nope);";
    let resp = hover_at(&mut lsp, &uri_a, 15, col_of(line, "nope", true));
    let value = hover_value(&resp).expect("p.nope 应有 hover 内容");
    assert_eq!(value, "nope: 未知类型", "不存在的字段不得编造类型，实际：{value}");
}

/// ⑦ chan[int] 的真实方法：send / recv / close / is_closed / len，签名按 checker 口径。
#[test]
fn hover_chan_methods() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 16 行 `    print(ch.send);`
    let line = "    print(ch.send);";
    let resp = hover_at(&mut lsp, &uri_a, 16, col_of(line, "send", true));
    let value = hover_value(&resp).expect("ch.send 应有 hover 内容");
    assert_eq!(value, "send: fn(int) -> void", "chan.send 签名应与 checker 一致，实际：{value}");

    // 第 17 行 `    print(ch.recv);`
    let line = "    print(ch.recv);";
    let resp = hover_at(&mut lsp, &uri_a, 17, col_of(line, "recv", true));
    let value = hover_value(&resp).expect("ch.recv 应有 hover 内容");
    assert_eq!(value, "recv: fn() -> int", "chan.recv 签名应与 checker 一致，实际：{value}");

    // 第 18 行 `    print(ch.close);`
    let line = "    print(ch.close);";
    let resp = hover_at(&mut lsp, &uri_a, 18, col_of(line, "close", true));
    let value = hover_value(&resp).expect("ch.close 应有 hover 内容");
    assert_eq!(value, "close: fn() -> void", "chan.close 签名应与 checker 一致，实际：{value}");

    // 第 19 行 `    print(ch.is_closed);`
    let line = "    print(ch.is_closed);";
    let resp = hover_at(&mut lsp, &uri_a, 19, col_of(line, "is_closed", true));
    let value = hover_value(&resp).expect("ch.is_closed 应有 hover 内容");
    assert_eq!(value, "is_closed: fn() -> bool", "chan.is_closed 签名应与 checker 一致，实际：{value}");

    // 第 20 行 `    print(ch.len);`
    let line = "    print(ch.len);";
    let resp = hover_at(&mut lsp, &uri_a, 20, col_of(line, "len", true));
    let value = hover_value(&resp).expect("ch.len 应有 hover 内容");
    assert_eq!(value, "len: fn() -> int", "chan.len 签名应与 checker 一致，实际：{value}");
}

/// ⑧ future[int] 的真实方法：`get() -> int`。
#[test]
fn hover_future_method() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 21 行 `    print(fu.get);`
    let line = "    print(fu.get);";
    let resp = hover_at(&mut lsp, &uri_a, 21, col_of(line, "get", true));
    let value = hover_value(&resp).expect("fu.get 应有 hover 内容");
    assert_eq!(value, "get: fn() -> int", "future.get 签名应与 checker 一致，实际：{value}");
}

/// ⑨ shared[int] 的真实方法：load / store / fetch_add / compare_exchange。
#[test]
fn hover_shared_methods() {
    let dir = common::Lsp::tmp_dir();
    let uri_a = write_cross_files(&dir);
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(dir.join("x_a.lm")).unwrap());

    // 第 22 行 `    print(sh.load);`
    let line = "    print(sh.load);";
    let resp = hover_at(&mut lsp, &uri_a, 22, col_of(line, "load", true));
    let value = hover_value(&resp).expect("sh.load 应有 hover 内容");
    assert_eq!(value, "load: fn() -> int", "shared.load 签名应与 checker 一致，实际：{value}");

    // 第 23 行 `    print(sh.store);`
    let line = "    print(sh.store);";
    let resp = hover_at(&mut lsp, &uri_a, 23, col_of(line, "store", true));
    let value = hover_value(&resp).expect("sh.store 应有 hover 内容");
    assert_eq!(value, "store: fn(int) -> void", "shared.store 签名应与 checker 一致，实际：{value}");

    // 第 24 行 `    print(sh.fetch_add);`
    let line = "    print(sh.fetch_add);";
    let resp = hover_at(&mut lsp, &uri_a, 24, col_of(line, "fetch_add", true));
    let value = hover_value(&resp).expect("sh.fetch_add 应有 hover 内容");
    assert_eq!(value, "fetch_add: fn() -> int", "shared.fetch_add 签名应与 checker 一致，实际：{value}");

    // 第 25 行 `    print(sh.compare_exchange);`
    let line = "    print(sh.compare_exchange);";
    let resp = hover_at(&mut lsp, &uri_a, 25, col_of(line, "compare_exchange", true));
    let value = hover_value(&resp).expect("sh.compare_exchange 应有 hover 内容");
    assert_eq!(value, "compare_exchange: fn() -> bool", "shared.compare_exchange 签名应与 checker 一致，实际：{value}");
}

/// ⑩ 环形 import 负例：cyc_a imports cyc_b，cyc_b imports cyc_a。
/// hover 必须在环保护下返回，不死循环、不 panic、不超时；服务随后仍能响应。
#[test]
fn hover_cycle_import_does_not_hang() {
    let dir = common::Lsp::tmp_dir();
    let a_lines = vec![
        "import \"cyc_b.lm\"",
        "function main(): int",
        "    local n = loop();",
        "    print(n);",
        "    return 0",
        "end",
    ];
    let a = dir.join("cyc_a.lm");
    write_atomic(&a, &(a_lines.join("\n") + "\n"));

    let b_lines = vec![
        "import \"cyc_a.lm\"",
        "function loop(): int",
        "    return 0",
        "end",
    ];
    let b = dir.join("cyc_b.lm");
    write_atomic(&b, &(b_lines.join("\n") + "\n"));

    let uri_a = format!("file://{}", a.display());
    let mut lsp = common::Lsp::spawn();
    lsp.did_open(&uri_a, &std::fs::read_to_string(&a).unwrap());

    // 第 3 行 `    local n = loop();`：loop 在 cyc_b，返回 int；环保护下不重复展开。
    let resp = hover_at(&mut lsp, &uri_a, 3, col_of("    local n = loop();", "n", false));
    let value = hover_value(&resp).expect("环 import 下 hover 仍应响应，不 panic");
    assert!(value.contains("int"), "loop() 返回 int，实际：{value}");

    // 服务存活证据：空白位置再请求一次，返回 null 而不是错误。
    let resp2 = hover_at(&mut lsp, &uri_a, 1, 0);
    match resp2.get("result") {
        Some(Json::Null) => {}
        other => panic!("空白处应返回 null，实际：{:?}", other),
    }
}
