//! M6b：GUI 文本字体细粒度——真实像素字号、家族可配、缺字回退、字号缓存、宽度同源。
//!
//! 环境缺 Xvfb / Xft 库 / 中文字体 / Pillow 时整个测试明确 skip 并打印原因，
//! 不静默当作通过。
//!
//! 覆盖判据：
//! 1. 同一窗口 size=14/19/28 三行同文本，真实截图包围盒高度单调递增，且 28px 行高
//!    ≥ 14px 行高的 1.6 倍；
//! 2. `LUMEN_GUI_FONT="DejaVu Sans"` 开窗画 ASCII 不崩、正常退出；
//! 3. `LUMEN_GUI_FONT="NoSuchFontZZZ"` 中文仍出像素（fontconfig 回退匹配链）；
//! 4. 主字体（DejaVu）缺的字（U+9F98 / U+20BB7）在 size=19 下由 CJK 后备字体出像素；
//! 5. `LUMEN_GUI_NO_XFT=1` 回退 X11 核心字体路径：中文画 `?`，进程正常退出；
//! 6. `gtext_w` 与绘制同源：同文本宽度随字号单调递增。

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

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

fn scratch(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-gui-xft-size-{}-{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    t
}

/// 每个用例独立 Xvfb 显示号，避免并行测试串台。
/// 起一台 Xvfb 并返回它的 DISPLAY。显示号必须每进程不同（两路 `cargo test` 并行时撞号，
/// 后起的 Xvfb 直接失败，截图全空白）；候选号被占（残留 socket / 残留 lock）就换下一个重试。
fn start_xvfb() -> (String, Child) {
    let mut n = 300 + (std::process::id() % 600) * 4 + (NEXT_ID.fetch_add(1, Ordering::SeqCst) as u32) * 4;
    for _ in 0..40 {
        let disp = format!(":{}", n);
        let sock = format!("/tmp/.X11-unix/X{}", n);
        let lock = format!("/tmp/.X{}-lock", n);
        n += 1;
        if std::path::Path::new(&sock).exists() {
            continue; // 这个号有人用
        }
        if std::path::Path::new(&lock).exists() {
            // socket 不在但 lock 还在 = 上次异常退出的残留锁，清掉再用
            let _ = std::fs::remove_file(&lock);
        }
        let mut ch = match Command::new("Xvfb")
            .arg(&disp)
            .arg("-screen")
            .arg("0")
            .arg("1280x800x24")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => panic!("Xvfb 启动失败（{}）：{}", disp, e),
        };
        // 等 socket 真的出现（最多 4s）；高负载下 900ms 不够，这是 S42 的另一半
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(4000);
        let mut ok = false;
        while std::time::Instant::now() < deadline {
            if std::path::Path::new(&sock).exists() {
                ok = true;
                break;
            }
            if let Ok(Some(_)) = ch.try_wait() {
                break; // Xvfb 自己退了（多半是撞号），换下一个
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if ok {
            return (disp, ch);
        }
        let _ = ch.kill();
        let _ = ch.wait();
    }
    panic!("连续 40 个候选显示号都起不来 Xvfb（检查 /tmp/.X*-lock 残留）");
}

/// 轮询等窗口出现：窗口映射有延迟，固定 `sleep` 在高负载下会睡过头。
/// S42：以前是「睡 1.2 s → xdotool search → import」，并发跑两套全量 `cargo test` 时
/// 窗口已销毁、`import -window` 会一直阻塞（实测挂 12 分钟）。
fn find_window(disp: &str, name: &str, budget_ms: u64) -> Option<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(budget_ms);
    loop {
        let out = Command::new("xdotool")
            .env("DISPLAY", disp)
            .arg("search")
            .arg("--name")
            .arg(name)
            .output()
            .ok()?;
        let id = String::from_utf8_lossy(&out.stdout)
            .trim()
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        if !id.is_empty() {
            return Some(id);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// 截图，带硬超时。窗口已销毁时 `import -window <id>` 不会自己退出（S42 实测 12 分钟），
/// 超时就 kill 并把原因带出来，绝不让整个测试进程静默挂死。
fn shot(disp: &str, win: &str, png: &PathBuf, budget_ms: u64) -> Result<(), String> {
    let mut ch = Command::new("import")
        .env("DISPLAY", disp)
        .arg("-window")
        .arg(win)
        .arg(png)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("启动 import 失败：{}", e))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(budget_ms);
    loop {
        match ch.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            Ok(Some(st)) => return Err(format!("import 退出码 {}", st.code().unwrap_or(-1))),
            Ok(None) => {}
            Err(e) => return Err(format!("等待 import 失败：{}", e)),
        }
        if std::time::Instant::now() >= deadline {
            let _ = ch.kill();
            let _ = ch.wait();
            return Err(format!("import 超过 {} ms 仍未完成，已强制结束", budget_ms));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// 一行文本：x, y(基线), 内容, 字号。
type Line = (i64, i64, String, i64);

fn program_source(std_gui: &str, lines: &[Line], widths: &[(&str, i64, &str)]) -> String {
    let mut body = String::new();
    for (x, y, s, size) in lines {
        body.push_str(&format!("  gtext(win, {}, {}, \"{}\", 0xE2E8F0, {});\n", x, y, s, size));
    }
    for (tag, size, text) in widths {
        body.push_str(&format!(
            "  print(\"{}=\" .. to_string(gtext_w(\"{}\", {})));\n",
            tag, text, size
        ));
    }
    format!(
        r#"import "{std_gui}"

function main(): int
  local win = gopen(480, 250, "Lumen Xft Size");
  if win < 0 then
    print("open failed");
    return 1
  end;
  gclear(win, 0x0B1220);
{body}  gpresent(win);
  local t = 0;
  -- 存活 12s：全量测试里 6 个 GUI 用例并发抢 CPU，窗口出现可能晚于 3s，别太早销毁（S42）
  while t < 120 do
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
"#,
        std_gui = std_gui,
        body = body
    )
}

/// Python 像素统计脚本：输出 `fg_count minx miny maxx maxy`（区域内亮度 > 90 的前景像素）。
fn write_py_count(dir: &PathBuf) -> PathBuf {
    let p = dir.join("count.py");
    std::fs::write(
        &p,
        r#"import sys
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

struct Outcome {
    code: Option<i32>,
}

/// 编译并运行被测程序，截图；返回退出码（None = 没等到退出）。
fn run_case(
    tmp: &PathBuf,
    disp: &str,
    env_font: Option<&str>,
    no_xft: bool,
    lines: &[Line],
    widths: &[(&str, i64, &str)],
    png: &PathBuf,
    stem: &str,
) -> Outcome {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let std_gui = root.join("std/gui.lm");
    let src = tmp.join("main.lm");
    std::fs::write(&src, program_source(&std_gui.to_string_lossy(), lines, widths)).unwrap();

    let bin = tmp.join(stem);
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
    if let Some(f) = env_font {
        app.env("LUMEN_GUI_FONT", f);
    }
    if no_xft {
        app.env("LUMEN_GUI_NO_XFT", "1");
    }
    let log = tmp.join("app.log");
    app.stdout(Stdio::from(std::fs::File::create(&log).unwrap()));
    app.stderr(Stdio::inherit());
    let mut child = app.spawn().expect("启动被测程序失败");

    let win_id = find_window(disp, "Lumen Xft Size", 6000)
        .expect("找不到程序窗口（回退路径也不应崩）");
    if let Err(e) = shot(disp, &win_id, png, 8000) {
        panic!("截图失败：{}", e);
    }
    assert!(png.exists(), "截图失败");

    // 应用在轮询 60 次（6s）后自行 gclose 退出；等待其自然退出并核对退出码。
    let status = child.wait().expect("等待被测程序退出失败");
    Outcome { code: status.code() }
}

/// 读截图区域前景像素统计：(fg 数, 包围盒 [minx,miny,maxx,maxy])。
fn count(py: &PathBuf, png: &PathBuf, band: (i64, i64, i64, i64)) -> (i64, Vec<i64>) {
    let out = Command::new("python3")
        .arg(py)
        .arg(png)
        .arg(band.0.to_string())
        .arg(band.1.to_string())
        .arg(band.2.to_string())
        .arg(band.3.to_string())
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    let nums: Vec<i64> = s.trim().split_whitespace().filter_map(|v| v.parse().ok()).collect();
    (nums.first().copied().unwrap_or(0), nums)
}

fn read_width(tmp: &PathBuf, tag: &str) -> Option<i64> {
    let log = tmp.join("app.log");
    std::fs::read_to_string(&log)
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with(&format!("{}=", tag)))
                .and_then(|l| l[tag.len() + 1..].trim().parse::<i64>().ok())
        })
}

#[test]
fn gui_xft_size_monotonic_and_ratio() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 GUI Xft 字号测试：{}", miss.join("；"));
        return;
    }

    let tmp = scratch("size");
    let py = write_py_count(&tmp);
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    let text = "中文 ABC 渲染测试";
    let lines: Vec<Line> = vec![
        (20, 40, text.to_string(), 14),
        (20, 100, text.to_string(), 19),
        (20, 170, text.to_string(), 28),
    ];
    let widths = [
        ("w14", 14, text),
        ("w19", 19, text),
        ("w28", 28, text),
    ];
    let png = tmp.join("size.png");
    let out = run_case(&tmp, &disp, None, false, &lines, &widths, &png, "mono-app");
    assert_eq!(out.code, Some(0), "被测进程非正常退出：{:?}", out.code);

    // 三行各自的包围盒裁剪带（基线 40 / 100 / 170，互不重叠）
    let bands = [(15, 15, 320, 62), (15, 72, 320, 128), (15, 138, 320, 215)];
    let mut heights = Vec::new();
    for (i, band) in bands.iter().enumerate() {
        let (fg, bbox) = count(&py, &png, *band);
        // nums: [fg, minx, miny, maxx, maxy]
        let h = if bbox.len() == 5 { bbox[4] - bbox[2] + 1 } else { 0 };
        println!("size={} 行：fg={} bbox={:?} 行高={}px", lines[i].3, fg, bbox, h);
        assert!(fg >= 10, "size={} 行前景像素过少（{}），字形没画出来", lines[i].3, fg);
        heights.push(h);
    }
    assert!(heights[0] > 0 && heights[1] > 0 && heights[2] > 0, "包围盒高度为 0：{:?}", heights);
    assert!(
        heights[0] < heights[1] && heights[1] < heights[2],
        "包围盒高度未单调递增：{:?}",
        heights
    );
    let ratio = heights[2] as f64 / heights[0] as f64;
    println!("28px 行高 / 14px 行高 = {:.3}", ratio);
    assert!(ratio >= 1.6, "28px 行高 / 14px 行高 = {:.3}，未达 1.6", ratio);

    // 宽度与绘制同源：同文本宽度随字号单调递增
    let w14 = read_width(&tmp, "w14").expect("未读到 w14 宽度");
    let w19 = read_width(&tmp, "w19").expect("未读到 w19 宽度");
    let w28 = read_width(&tmp, "w28").expect("未读到 w28 宽度");
    println!("宽度：w14={} w19={} w28={}", w14, w19, w28);
    assert!(w14 < w19 && w19 < w28, "宽度未随字号单调递增：{} {} {}", w14, w19, w28);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn gui_xft_dejavu_ascii() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 GUI Xft DejaVu 用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("dejavu");
    let py = write_py_count(&tmp);
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    let lines: Vec<Line> = vec![(20, 60, "DejaVu Sans smoke ABC 123".to_string(), 19)];
    let png = tmp.join("dejavu.png");
    let out = run_case(&tmp, &disp, Some("DejaVu Sans"), false, &lines, &[], &png, "dejavu-app");
    assert_eq!(out.code, Some(0), "DejaVu 用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (15, 30, 420, 95));
    println!("DejaVu ASCII：fg={} bbox={:?}", fg, bbox);
    assert!(fg >= 15, "DejaVu Sans 下 ASCII 前景像素过少（{}）", fg);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn gui_xft_bogus_family_chinese() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 GUI Xft 假家族用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("bogus");
    let py = write_py_count(&tmp);
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    let lines: Vec<Line> = vec![(20, 60, "回退匹配链中文测试".to_string(), 19)];
    let png = tmp.join("bogus.png");
    let out = run_case(&tmp, &disp, Some("NoSuchFontZZZ"), false, &lines, &[], &png, "bogus-app");
    assert_eq!(out.code, Some(0), "假家族用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (15, 30, 320, 95));
    println!("假家族中文：fg={} bbox={:?}", fg, bbox);
    assert!(fg >= 15, "假家族名下中文未出像素（{}），回退匹配链失效", fg);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn gui_xft_missing_glyph_fallback() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 GUI Xft 缺字回退用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("missing");
    let py = write_py_count(&tmp);
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    // DejaVu 主字体不含 CJK；U+9F98 / U+20BB7 只能由 CJK 后备字体绘制。
    let rare = "中文\u{9F98}\u{20BB7}回退";
    let lines: Vec<Line> = vec![(20, 60, rare.to_string(), 19)];
    let png = tmp.join("missing.png");
    let out = run_case(&tmp, &disp, Some("DejaVu Sans"), false, &lines, &[], &png, "missing-app");
    assert_eq!(out.code, Some(0), "缺字回退用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (15, 30, 360, 95));
    println!("缺字回退：fg={} bbox={:?}", fg, bbox);
    assert!(fg >= 15, "主字体缺的字未由后备字体出像素（{}）", fg);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 生成走 std/widgets.lm 真实组件 API 的被测程序：标题栏 + 面板，标题均为 19px。
fn widgets_source(std_gui: &str, std_widgets: &str) -> String {
    format!(
        r#"import "{std_gui}"
import "{std_widgets}"

function main(): int
  local win = gopen(480, 250, "Lumen Widget Gallery");
  if win < 0 then
    print("open failed");
    return 1
  end;
  local th = gtheme_dark();
  gclear(win, th.bg);
  local bar = UiRect {{ x = 0, y = 0, w = 480, h = 36 }};
  wg_titlebar(win, bar, "Lumen Widget Gallery", "", th);
  local pan = UiRect {{ x = 12, y = 56, w = 456, h = 90 }};
  wg_panel(win, pan, "Controls", th);
  gpresent(win);
  local t = 0;
  -- 存活 12s：全量测试里 6 个 GUI 用例并发抢 CPU，窗口出现可能晚于 3s，别太早销毁（S42）
  while t < 120 do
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
"#,
        std_gui = std_gui,
        std_widgets = std_widgets
    )
}

/// 编译并运行 widgets 组件程序，截图；返回退出码（None = 没等到退出）。
fn run_widgets_case(tmp: &PathBuf, disp: &str, png: &PathBuf) -> Outcome {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let std_gui = root.join("std/gui.lm");
    let std_widgets = root.join("std/widgets.lm");
    let src = tmp.join("main.lm");
    std::fs::write(
        &src,
        widgets_source(&std_gui.to_string_lossy(), &std_widgets.to_string_lossy()),
    )
    .unwrap();

    let bin = tmp.join("widgets-app");
    let build = Command::new(lumen_bin())
        .arg("build")
        .arg(&src)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "widgets 程序构建失败\nstderr: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    let mut app = Command::new(&bin);
    app.env("DISPLAY", disp);
    let log = tmp.join("app.log");
    app.stdout(Stdio::from(std::fs::File::create(&log).unwrap()));
    app.stderr(Stdio::inherit());
    let mut child = app.spawn().expect("启动 widgets 被测程序失败");

    let win_id = find_window(disp, "Lumen Widget Gallery", 6000).expect("找不到 widgets 测试窗口");
    if let Err(e) = shot(disp, &win_id, png, 8000) {
        panic!("widgets 截图失败：{}", e);
    }
    assert!(png.exists(), "widgets 截图失败");

    let status = child.wait().expect("等待 widgets 程序退出失败");
    Outcome { code: status.code() }
}

#[test]
fn gui_xft_widgets_title_bbox() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 widgets 标题像素断言：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("widgets");
    let py = write_py_count(&tmp);
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    let png = tmp.join("widgets.png");
    let out = run_widgets_case(&tmp, &disp, &png);
    assert_eq!(out.code, Some(0), "widgets 标题用例进程非正常退出：{:?}", out.code);

    // 标题栏标题：x=14 起、基线 r.y+18；19px ASCII 行高实测 24px（8px 回退值实测 10px），
    // 断言落在 [18,28]，既兜住字号被塞回二值 1（8px）的回归，又不把 CJK 全高字形的余量算进去。
    let (fg_bar, bbox_bar) = count(&py, &png, (14, 0, 430, 34));
    let h_bar = if bbox_bar.len() == 5 { bbox_bar[4] - bbox_bar[2] + 1 } else { 0 };
    println!("标题栏标题：fg={} bbox={:?} 行高={}px", fg_bar, bbox_bar, h_bar);
    assert!(fg_bar >= 15, "标题栏标题前景像素过少（{}），标题没画出来", fg_bar);
    assert!(
        h_bar >= 18 && h_bar <= 28,
        "标题栏标题行高 {}px 不在 19px 对应区间 [18,28]（若为 8px 旧二值语义应约 10px）",
        h_bar
    );

    // 面板标题：基线 r.y+16=72；同 19px，断言区间一致。
    let (fg_pan, bbox_pan) = count(&py, &png, (22, 50, 300, 88));
    let h_pan = if bbox_pan.len() == 5 { bbox_pan[4] - bbox_pan[2] + 1 } else { 0 };
    println!("面板标题：fg={} bbox={:?} 行高={}px", fg_pan, bbox_pan, h_pan);
    assert!(fg_pan >= 10, "面板标题前景像素过少（{}）", fg_pan);
    assert!(
        h_pan >= 18 && h_pan <= 28,
        "面板标题行高 {}px 不在 19px 对应区间 [18,28]",
        h_pan
    );

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn gui_xft_fallback_core_font() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 GUI 核心字体回退用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("core");
    let py = write_py_count(&tmp);
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    let lines: Vec<Line> = vec![(20, 60, "中文回退路径".to_string(), 19)];
    let png = tmp.join("core.png");
    let out = run_case(&tmp, &disp, None, true, &lines, &[], &png, "core-app");
    assert_eq!(out.code, Some(0), "核心字体回退用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (15, 30, 320, 95));
    println!("核心字体回退：fg={} bbox={:?}（中文按 ? 绘制）", fg, bbox);
    assert!(fg >= 5, "核心字体路径下连 ? 都没画出（{}）", fg);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
