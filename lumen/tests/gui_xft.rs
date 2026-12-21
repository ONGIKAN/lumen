//! M6：GUI 文本走 Xft 后端渲染中文（UTF-8 原样透传），并可回退 X11 核心字体。
//!
//! 环境缺 Xvfb / Xft 库 / 中文字体 / Pillow 时整个测试明确 skip 并打印原因，
//! 不静默当作通过。
//!
//! 覆盖判据：
//! 1. Xvfb 下真实开窗，截图像素统计：中文行区域存在前景笔画像素，包围盒合理；
//! 2. 与 `LUMEN_GUI_NO_XFT=1`（回退核心字体，中文画成 `?`）的截图在同一区域像素有显著差异；
//! 3. `gui_text_width` 对中文串的返回值明显大于逐字节按 `?` 的朴素估算；
//! 4. 回退路径不崩、不报错退出。

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

fn lumen_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_lumen") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/lumen")
}

fn tool(name: &str) -> bool {
    Command::new("which")
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 环境缺失项；空向量表示可跑。
fn env_missing() -> Vec<String> {
    let mut miss = Vec::new();
    for t in ["Xvfb", "xdotool", "import"] {
        if !tool(t) {
            miss.push(format!("缺少命令 {}", t));
        }
    }
    if !tool("cc") && !tool("gcc") && !tool("clang") {
        miss.push("缺少 C 编译器（cc/gcc/clang）".to_string());
    }
    let xft_lib = ["/lib/x86_64-linux-gnu/libXft.so.2", "/usr/lib/x86_64-linux-gnu/libXft.so.2"]
        .iter()
        .any(|p| std::fs::metadata(p).is_ok());
    if !xft_lib {
        miss.push("缺少 libXft.so.2（Xft 后端无法加载）".to_string());
    }
    let zh = Command::new("fc-list")
        .arg(":lang=zh")
        .output()
        .ok()
        .filter(|o| !o.stdout.is_empty());
    if zh.is_none() {
        miss.push("没有中文字体（fc-list :lang=zh 为空）".to_string());
    }
    let pil = Command::new("python3")
        .args(["-c", "import PIL"])
        .output()
        .ok()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !pil {
        miss.push("python3 缺少 Pillow（截图像素统计需要）".to_string());
    }
    miss
}

fn scratch() -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-gui-xft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    t
}

/// 生成被测 Lumen 程序：开窗、清底色、画中文 + ASCII、打印中文宽度、停留等待事件。
fn program_source(std_gui: &str) -> String {
    format!(
        r#"import "{std_gui}"

function main(): int
  local win = gopen(480, 240, "Lumen Xft Smoke");
  if win < 0 then
    print("open failed");
    return 1
  end;
  gclear(win, 0x0B1220);
  gtext(win, 20, 40, "中文渲染测试", 0xE2E8F0, 0);
  gtext(win, 20, 80, "Lumen Xft backend", 0x22D3EE, 1);
  print("width=" .. to_string(gtext_w("中文渲染测试", 0)));
  gpresent(win);
  local t = 0;
  while t < 300 do
    sys_sleep_ms(100);
    local e = gpoll(win);
    if e.kind == 7 then
      break
    end;
    t = t + 1
  end;
  gclose(win);
  return 0
end
"#
    )
}

/// Python 像素统计脚本：输出 `fg_count minx miny maxx maxy`（区域内亮度 > 90 的前景像素）。
fn write_py_count(dir: &PathBuf) -> PathBuf {
    let p = dir.join("count.py");
    std::fs::write(
        &p,
        r#"import sys, json
from PIL import Image
png, x0, y0, x1, y1 = sys.argv[1], *map(int, sys.argv[2:6])
im = Image.open(png).convert("RGB")
px = im.load()
fg = []
for y in range(y0, y1):
    for x in range(x0, x1):
        r, g, b = px[x, y]
        lum = (r * 299 + g * 587 + b * 114) // 1000
        if lum > 90:
            fg.append((x, y))
if fg:
    xs = [q[0] for q in fg]; ys = [q[1] for q in fg]
    bbox = [min(xs), min(ys), max(xs), max(ys)]
else:
    bbox = []
print(" ".join(map(str, [len(fg)] + bbox)))
"#,
    )
    .unwrap();
    p
}

/// Python 差异脚本：输出两图同区域前景像素不一致的像素数（一明一暗）。
fn write_py_diff(dir: &PathBuf) -> PathBuf {
    let p = dir.join("diff.py");
    std::fs::write(
        &p,
        r#"import sys
from PIL import Image
a, b, x0, y0, x1, y1 = sys.argv[1], sys.argv[2], *map(int, sys.argv[3:7])
ia = Image.open(a).convert("RGB"); ib = Image.open(b).convert("RGB")
pa, pb = ia.load(), ib.load()
def fg(px, x, y):
    r, g, b = px[x, y]
    return (r * 299 + g * 587 + b * 114) // 1000 > 90
diff = 0
for y in range(y0, y1):
    for x in range(x0, x1):
        if fg(pa, x, y) != fg(pb, x, y):
            diff += 1
print(diff)
"#,
    )
    .unwrap();
    p
}

struct Case {
    width: Option<i64>,
    png: PathBuf,
}

/// 起 Xvfb → 编译并运行程序 → 截图。`no_xft=true` 走 LUMEN_GUI_NO_XFT=1 回退路径。
fn run_case(
    tmp: &PathBuf,
    disp: &str,
    no_xft: bool,
    png: &PathBuf,
) -> Case {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let std_gui = root.join("std/gui.lm");
    let src = tmp.join("main.lm");
    std::fs::write(&src, program_source(&std_gui.to_string_lossy())).unwrap();

    let bin = tmp.join("app");
    let build = Command::new(lumen_bin())
        .arg("build")
        .arg(&src)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "被测程序构建失败\nstderr: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    let mut app = Command::new(&bin);
    app.env("DISPLAY", disp);
    if no_xft {
        app.env("LUMEN_GUI_NO_XFT", "1");
    }
    let log = tmp.join(if no_xft { "fallback.log" } else { "xft.log" });
    app.stdout(Stdio::from(std::fs::File::create(&log).unwrap()));
    app.stderr(Stdio::inherit());
    let mut child = app.spawn().expect("启动被测程序失败");

    // 等窗口出现再截图
    std::thread::sleep(std::time::Duration::from_millis(1600));
    let win = Command::new("xdotool")
        .env("DISPLAY", disp)
        .arg("search")
        .arg("--name")
        .arg("Lumen Xft Smoke")
        .output()
        .unwrap();
    let win_id = String::from_utf8_lossy(&win.stdout)
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .to_string();
    assert!(!win_id.is_empty(), "找不到程序窗口（回退路径也不应崩）");

    let _ = Command::new("import")
        .env("DISPLAY", disp)
        .arg("-window")
        .arg(&win_id)
        .arg(png)
        .output();
    assert!(png.exists(), "截图失败");

    let width = std::fs::read_to_string(&log)
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("width="))
                .and_then(|l| l[6..].trim().parse::<i64>().ok())
        });

    let _ = child.kill();
    let _ = child.wait();
    Case { width, png: png.clone() }
}

#[test]
fn gui_xft_renders_chinese() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 GUI Xft 测试：{}", miss.join("；"));
        return;
    }

    let tmp = scratch();
    let py_count = write_py_count(&tmp);
    let py_diff = write_py_diff(&tmp);
    let disp = format!(":{}", 90 + std::process::id() % 20);

    let mut xvfb: Option<Child> = Command::new("Xvfb")
        .arg(&disp)
        .arg("-screen")
        .arg("0")
        .arg("1280x800x24")
        .spawn()
        .ok();
    std::thread::sleep(std::time::Duration::from_millis(900));
    if xvfb.is_none() {
        eprintln!("跳过：Xvfb 启动失败");
        return;
    }

    // 中文行裁剪区域（窗口 480x240，基线 y=40，小字号 14px）
    let (x0, y0, x1, y1) = (15, 25, 230, 55);

    let xft_png = tmp.join("xft.png");
    let fb_png = tmp.join("fallback.png");
    let xft = run_case(&tmp, &disp, false, &xft_png);
    let fb = run_case(&tmp, &disp, true, &fb_png);

    let count = |png: &PathBuf| -> (i64, Vec<i64>) {
        let out = Command::new("python3")
            .arg(&py_count)
            .arg(png)
            .arg(x0.to_string())
            .arg(y0.to_string())
            .arg(x1.to_string())
            .arg(y1.to_string())
            .output()
            .unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        let nums: Vec<i64> = s.trim().split_whitespace().filter_map(|v| v.parse().ok()).collect();
        (nums.first().copied().unwrap_or(0), nums)
    };

    let (xft_fg, xft_bbox) = count(&xft.png);
    let (fb_fg, _) = count(&fb.png);

    // 1. Xft 截图：中文区域必须真有笔画像素
    assert!(xft_fg >= 15, "Xft 截图中文区域前景像素过少（{}），字形没画出来", xft_fg);
    let bbox_w = xft_bbox.get(3).copied().unwrap_or(0) - xft_bbox.get(1).copied().unwrap_or(0);
    assert!(bbox_w >= 30, "Xft 中文行包围盒宽度异常：{:?}", xft_bbox);

    // 2. 与回退路径截图在同区域像素显著不同
    let diff_out = Command::new("python3")
        .arg(&py_diff)
        .arg(&xft.png)
        .arg(&fb.png)
        .arg(x0.to_string())
        .arg(y0.to_string())
        .arg(x1.to_string())
        .arg(y1.to_string())
        .output()
        .unwrap();
    let diff: i64 = String::from_utf8_lossy(&diff_out.stdout)
        .trim()
        .parse()
        .unwrap_or(0);
    assert!(diff >= 10, "Xft 与回退截图区域差异过小（{} 像素），中文可能也被画成了 ?", diff);

    // 3. 宽度：Xft 按字形算，明显大于逐字节朴素估算（15 字节 × 6px = 90）
    let width = xft.width.expect("未读到 Xft 路径的 gui_text_width 返回值");
    assert!(width > 90, "中文宽度 {} 没超过逐字节朴素估算 90", width);

    // 4. 回退路径未崩：窗口能开、能截图；其宽度走旧 XTextWidth 路径，这里只要求不报错。
    let _ = fb_fg;

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
