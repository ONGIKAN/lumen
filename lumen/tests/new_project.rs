//! `lumen new` 脚手架端到端测试：用子进程起编译好的 lumen 二进制，
//! 验证成功创建、目录已存在报错、非法名字报错三类行为。

use std::path::PathBuf;
use std::process::Command;

fn lumen_bin() -> PathBuf {
    // cargo 在跑集成测试时会把 [[bin]] 的路径放进 CARGO_BIN_EXE_lumen；
    // 直接用 target/release/lumen 作为兜底。
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/lumen")
}

fn scratch_dir(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-new-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    t
}

#[test]
fn new_creates_project_layout() {
    let bin = lumen_bin();
    let cwd = scratch_dir("ok");
    let out = Command::new(&bin)
        .arg("new")
        .arg("foo")
        .current_dir(&cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "退出码 {:?}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );

    let toml_path = cwd.join("foo/lumen.toml");
    let main_path = cwd.join("foo/src/main.lm");
    let gitignore_path = cwd.join("foo/.gitignore");
    assert!(toml_path.is_file(), "缺 lumen.toml");
    assert!(main_path.is_file(), "缺 src/main.lm");
    assert!(gitignore_path.is_file(), "缺 .gitignore");

    let toml = std::fs::read_to_string(&toml_path).unwrap();
    assert!(toml.contains("name = \"foo\""), "toml 缺 name: {}", toml);
    assert!(toml.contains("version = \"0.1.0\""), "toml 缺 version");
    assert!(toml.contains("entry = \"src/main.lm\""), "toml 缺 entry");
    assert!(toml.contains("out = \"foo\""), "toml 缺 out");

    let main = std::fs::read_to_string(&main_path).unwrap();
    assert!(main.contains("hello from foo"), "main.lm 缺输出文案: {}", main);

    let _ = std::fs::remove_dir_all(&cwd);
}

#[test]
fn existing_directory_fails_nonzero() {
    let bin = lumen_bin();
    let cwd = scratch_dir("exists");
    std::fs::create_dir_all(cwd.join("foo")).unwrap();

    let out = Command::new(&bin)
        .arg("new")
        .arg("foo")
        .current_dir(&cwd)
        .output()
        .unwrap();
    assert!(!out.status.success(), "目录已存在时必须非零退出");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("已存在"),
        "stderr 应提示目录已存在: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = std::fs::remove_dir_all(&cwd);
}

#[test]
fn invalid_name_fails_nonzero() {
    let bin = lumen_bin();
    let cwd = scratch_dir("bad");
    for bad in ["a/b", "foo bar", "foo\tbar"] {
        let out = Command::new(&bin)
            .arg("new")
            .arg(bad)
            .current_dir(&cwd)
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "非法名 `{}` 必须非零退出",
            bad
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("非法工程名"), "stderr 应拒绝非法名: {}", err);
        // 非法名不应在磁盘上留下目录
        assert!(!cwd.join(bad).exists(), "非法名不应创建目录 {}", bad);
    }
    let _ = std::fs::remove_dir_all(&cwd);
}
