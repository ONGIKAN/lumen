//! 端到端：examples/*.lm 必须跑出 examples/expected/*.out 的内容。
//!
//! 这批用例是解释器语义基线，也是将来 C 后端的一致性对照：
//! 同一份 .lm，解释器与原生程序必须输出完全相同的字节。

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

#[test]
fn examples_match_golden_output() {
    let ex = root().join("examples");
    let mut files: Vec<PathBuf> = fs::read_dir(&ex)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "lm").unwrap_or(false))
        .collect();
    files.sort();
    assert!(files.len() >= 5, "examples 太少：{}", files.len());

    let mut fails = Vec::new();
    for f in &files {
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        let src = fs::read_to_string(f).unwrap();
        let prog = match lumen::parse_program(&src) {
            Ok(p) => p,
            Err(e) => {
                fails.push(format!("  {}: 解析失败 {}", name, e));
                continue;
            }
        };
        match lumen::interp::run_capture(&prog, Vec::new()) {
            Err(e) => fails.push(format!("  {}: {}", name, e)),
            Ok((_code, out)) => {
                let golden = ex.join("expected").join(format!("{}.out", name));
                let want = fs::read_to_string(&golden)
                    .unwrap_or_else(|_| panic!("缺少黄金文件 {}", golden.display()));
                if out != want {
                    fails.push(format!(
                        "  {}: 输出不符\n   期望:\n{}\n   实际:\n{}",
                        name, want, out
                    ));
                }
            }
        }
    }
    assert!(fails.is_empty(), "{} 个用例不符：\n{}", fails.len(), fails.join("\n"));
}