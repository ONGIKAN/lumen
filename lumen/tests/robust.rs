//! 健壮性：任何截断/加料的输入都只应返回错误，不得 panic 或死循环。

use std::fs;
use std::path::{Path, PathBuf};

fn suite_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("grammar-tests")
}

fn collect(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "lm").unwrap_or(false))
        .collect();
    v.sort();
    v
}

#[test]
fn truncated_inputs_never_panic() {
    let mut cases = collect(&suite_dir().join("valid"));
    cases.extend(collect(&suite_dir().join("invalid")));

    let mut n = 0usize;
    for f in &cases {
        let src = fs::read_to_string(f).unwrap();
        let bytes = src.as_bytes();

        // 每一个字节前缀都喂一遍（保证落在 char 边界上）
        for cut in 0..=bytes.len() {
            if !src.is_char_boundary(cut) {
                continue;
            }
            let prefix = &src[..cut];
            let r = std::panic::catch_unwind(|| lumen::parse_program(prefix));
            assert!(r.is_ok(), "{} 在截断到 {} 字节时 panic", f.display(), cut);
            n += 1;
        }

        // 删掉任一字符
        let chars: Vec<char> = src.chars().collect();
        for skip in 0..chars.len() {
            let mutated: String = chars
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != skip)
                .map(|(_, c)| *c)
                .collect();
            let r = std::panic::catch_unwind(|| lumen::parse_program(&mutated));
            assert!(r.is_ok(), "{} 删掉第 {} 字符时 panic", f.display(), skip);
            n += 1;
        }
    }
    assert!(n > 1000, "样本太少：{}", n);
}