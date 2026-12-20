//! 版本号一致性回归（Wave-7 审查发现的历史缺陷）。
//!
//! 现象：`lib.rs` 与 `main.rs` 各自硬编码一份版本号，v0.8.0 / v0.9.0 两次升级只改了
//! `Cargo.toml` 与 `lib.rs`，`main.rs` 停在 `0.7.0`，于是 `lumen version` 一直报旧版本。
//! 现在 `lumen::VERSION` 直接取 `env!("CARGO_PKG_VERSION")`，`main.rs` 引用它，
//! 这份测试把「Cargo 元数据 == 库常量 == CLI 输出」三处钉在一起。
//!
//! `main.rs` 的版本常量若被重新硬编码，`cargo test` 会在这里亮红；`Cargo.toml` 升版本而
//! 忘了改别处也会在这里亮红。

use std::process::Command;

#[test]
fn version_single_source() {
    let cargo_ver = env!("CARGO_PKG_VERSION");

    // ① 库常量必须等于 Cargo 元数据
    assert_eq!(
        lumen::VERSION,
        cargo_ver,
        "lumen::VERSION 与 Cargo.toml 的 package.version 不一致"
    );

    // ② CLI 输出必须等于库常量（`lumen version` / `--version` / `-v` 三条口径）
    for flag in ["version", "--version", "-v"] {
        let out = Command::new(env!("CARGO_BIN_EXE_lumen"))
            .arg(flag)
            .output()
            .expect("拉起 lumen 二进制失败");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let want = format!("lumen {cargo_ver}");
        assert!(
            out.status.success(),
            "`lumen {flag}` 退出码非零：{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            stdout.trim(),
            want,
            "`lumen {flag}` 输出与 Cargo 版本不一致（历史缺陷：main.rs 硬编码旧版本号）"
        );
    }

    // ③ 版本号必须是「主.次.修订」三段数字，且不许出现 v1 这种超前大版本
    let parts: Vec<&str> = cargo_ver.split('.').collect();
    assert_eq!(parts.len(), 3, "版本号不是三段语义化格式：{cargo_ver}");
    for p in &parts {
        assert!(
            p.chars().all(|c| c.is_ascii_digit()),
            "版本号段 `{p}` 不是纯数字（{cargo_ver}）"
        );
    }
    assert_eq!(parts[0], "0", "版本纪律：0.x 阶段不许出现超前大版本（{cargo_ver}）");
}
