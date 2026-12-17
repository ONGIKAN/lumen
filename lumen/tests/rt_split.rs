//! 验证 `rt::split_rt()`：切出来的头文件能被独立 TU 使用，瘦实现能编成 .o，
//! 两者链接后能真正跑起来。这三件事任何一件不成立，多编译单元就是空中楼阁。

use std::process::Command;

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("lm_rt_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cc() -> String {
    std::env::var("LUMEN_CC").unwrap_or_else(|_| "cc".into())
}

#[test]
fn split_header_is_selfcontained() {
    let s = lumen::rt::split_rt();
    assert!(s.header.starts_with("/* lumen runtime header"));
    assert!(s.header.contains("#ifndef LUMEN_RT_H"));
    assert!(s.header.contains("#endif"));
    // 运行时函数必须全部留在头里（否则热点跨 TU 无法内联）
    assert!(s.header.contains("lm_farr_getf") || s.header.contains("lm_iarr_get"));
    // 瘦实现单元只该有 include 与全局变量
    assert!(
        s.body.lines().filter(|l| !l.trim().is_empty()).count() < 20,
        "body 过长，说明函数没被搬进头文件：\n{}",
        s.body
    );
}

#[test]
fn split_compiles_and_links() {
    let s = lumen::rt::split_rt();
    let dir = tmpdir("link");
    std::fs::write(dir.join("lm_rt.h"), &s.header).unwrap();
    std::fs::write(dir.join("rt.c"), &s.body).unwrap();
    // 一个独立 TU：只用头文件里的类型与 inline 函数
    std::fs::write(
        dir.join("user.c"),
        "#include \"lm_rt.h\"\n\
         int main(void) {\n\
         \x20 lm_val v = Vint(42);\n\
         \x20 if (v.t != T_INT || v.u.i != 42) return 1;\n\
         \x20 lm_iarr* a = lm_iarr_new(4);\n\
         \x20 lm_iarr_push(a, 7);\n\
         \x20 return lm_iarr_get(a, 0) == 7 ? 0 : 2;\n\
         }\n",
    )
    .unwrap();

    let rt_o = Command::new(cc())
        .args(["-std=c11", "-O1", "-w", "-c", "rt.c", "-o", "rt.o"])
        .current_dir(&dir)
        .status()
        .expect("调用 cc 失败");
    assert!(rt_o.success(), "瘦实现 rt.c 编译失败");

    let usr_o = Command::new(cc())
        .args(["-std=c11", "-O1", "-w", "-c", "user.c", "-o", "user.o"])
        .current_dir(&dir)
        .status()
        .expect("调用 cc 失败");
    assert!(usr_o.success(), "独立 TU 引用头文件失败");

    let link = Command::new(cc())
        .args(["user.o", "rt.o", "-o", "app", "-lm", "-ldl", "-pthread"])
        .current_dir(&dir)
        .status()
        .expect("链接失败");
    assert!(link.success(), "链接 rt.o 失败");

    let run = Command::new(dir.join("app"))
        .status()
        .expect("运行失败");
    assert_eq!(run.code(), Some(0), "链接后的程序行为不对");
    let _ = std::fs::remove_dir_all(&dir);
}