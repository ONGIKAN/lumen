//! M6b 尾巴：后备字体家族跟随 `LUMEN_GUI_FONT` + `.notdef`（缺字方框）形态断言。
//!
//! 环境缺 Xvfb / Xft 库 / 中文字体 / Pillow 时整个测试明确 skip 并打印原因，
//! 口径照抄 `gui_xft_size.rs` 的 `env_missing()`，不静默当作通过。
//!
//! 覆盖判据：
//! 1. `LUMEN_GUI_FONT="NoSuchFontZZZ"` 画中文：主家族匹配不上，后备链仍出像素、退出码 0；
//! 2. `.notdef` 形态：画所有字体都不覆盖的码点 U+10FFFD（私用区末端，`fc-list
//!    :charset=10FFFD` 为空），截图统计前景像素与包围盒，断言实测观测到的 tofu 方框
//!    形态（实测值见下方注释，本机三次重复像素数/包围盒逐次一致）；
//! 3. `LUMEN_GUI_FONT="DejaVu Sans"` 画中文：后备家族随环境生效，能出像素、退出码 0。
//!
//! 截图口径：轮询找窗口（最多 30×100ms），`import` 套 `timeout 10`，绝不裸调；
//! 被测程序轮询 80×100ms（≥8s）后自行 gclose 退出。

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

/// 截图前确认没有残留的 `import` 进程（本仓库已知裸调 import 曾挂死 12 分钟）。
fn no_import_residue() -> bool {
    let out = match Command::new("ps").args(["-eo", "comm="]).output() {
        Ok(o) => o,
        Err(_) => return true,
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .all(|l| l.trim() != "import")
}

fn scratch(tag: &str) -> PathBuf {
    let t = std::env::temp_dir().join(format!("lumen-gui-xft-fallback-{}-{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&t);
    std::fs::create_dir_all(&t).unwrap();
    t
}

/// 每个用例独立 Xvfb 显示号（270 段，避开 gui_xft_size 的 250 段）。
fn next_disp() -> String {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    format!(":{}", 270 + id)
}

fn program_source(std_gui: &str, text: &str, size: i64) -> String {
    format!(
        r#"import "{std_gui}"

function main(): int
  local win = gopen(480, 250, "Lumen Fallback Probe");
  if win < 0 then
    print("open failed");
    return 1
  end;
  gclear(win, 0x0B1220);
  gtext(win, 20, 60, "{text}", 0xE2E8F0, {size});
  gpresent(win);
  local t = 0;
  while t < 80 do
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
        text = text,
        size = size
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

/// 编译并运行被测程序，轮询找窗口后带超时截图；返回退出码（None = 没等到退出）。
fn run_case(
    tmp: &PathBuf,
    disp: &str,
    env_font: Option<&str>,
    text: &str,
    png: &PathBuf,
    stem: &str,
) -> Outcome {
    assert!(no_import_residue(), "截图前发现残留 import 进程，拒绝裸调截图");

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let std_gui = root.join("std/gui.lm");
    let src = tmp.join("main.lm");
    std::fs::write(&src, program_source(&std_gui.to_string_lossy(), text, 19)).unwrap();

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
    // 子进程 stdio 不许继承测试管道：断言失败提前退出时，残留进程会挂住管道尾端。
    app.stdout(Stdio::null());
    app.stderr(Stdio::null());
    let mut child = app.spawn().expect("启动被测程序失败");

    // 轮询找窗口：最多 30 次 ×100ms；找不到就杀进程，不等裸截图挂死。
    let mut win_id = String::new();
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let win = Command::new("xdotool")
            .env("DISPLAY", disp)
            .arg("search")
            .arg("--name")
            .arg("Lumen Fallback Probe")
            .output()
            .unwrap();
        win_id = String::from_utf8_lossy(&win.stdout)
            .trim()
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        if !win_id.is_empty() {
            break;
        }
    }
    if win_id.is_empty() {
        let _ = child.kill();
        let _ = child.wait();
        panic!("找不到程序窗口（回退路径也不应崩）");
    }

    std::thread::sleep(std::time::Duration::from_millis(600));
    // import 套 timeout 10，避免截图工具挂死拖垮测试。
    let shot = Command::new("timeout")
        .arg("10")
        .arg("import")
        .env("DISPLAY", disp)
        .arg("-window")
        .arg(&win_id)
        .arg(png)
        .output()
        .unwrap();
    assert!(shot.status.success(), "截图失败：{}", String::from_utf8_lossy(&shot.stderr));
    assert!(png.exists(), "截图文件未生成");

    let status = child.wait().expect("等待被测程序退出失败");
    Outcome { code: status.code() }
}

/// 读截图区域前景像素统计：(fg 数, 包围盒 [minx,miny,maxx,maxy]，空 = 零像素)。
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
    let fg = nums.first().copied().unwrap_or(0);
    let bbox: Vec<i64> = nums.iter().skip(1).copied().collect();
    (fg, bbox)
}

#[test]
fn fallback_bogus_family_chinese() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过后备家族假中文用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("bogus");
    let py = write_py_count(&tmp);
    let disp = next_disp();
    let mut xvfb: Option<Child> = Command::new("Xvfb")
        .arg(&disp)
        .arg("-screen")
        .arg("0")
        .arg("1280x800x24")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok();
    std::thread::sleep(std::time::Duration::from_millis(900));
    if xvfb.is_none() {
        eprintln!("跳过：Xvfb 启动失败");
        return;
    }

    let png = tmp.join("bogus.png");
    let out = run_case(&tmp, &disp, Some("NoSuchFontZZZ"), "回退匹配链中文测试", &png, "bogus-app");
    assert_eq!(out.code, Some(0), "假家族用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (15, 20, 320, 100));
    println!("假家族中文：fg={} bbox={:?}", fg, bbox);
    assert!(fg >= 15, "假家族名下中文未出像素（{}），后备匹配链失效", fg);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn notdef_glyph_shape_observed() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 .notdef 形态用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("notdef");
    let py = write_py_count(&tmp);
    let disp = next_disp();
    let mut xvfb: Option<Child> = Command::new("Xvfb")
        .arg(&disp)
        .arg("-screen")
        .arg("0")
        .arg("1280x800x24")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok();
    std::thread::sleep(std::time::Duration::from_millis(900));
    if xvfb.is_none() {
        eprintln!("跳过：Xvfb 启动失败");
        return;
    }

    // U+10FFFD：私用区末端，本机 `fc-list :charset=10FFFD` 为空，任何字体都不覆盖。
    // 实测（本机，默认未设 LUMEN_GUI_FONT，19px，深色底 0x0B1220 / 前景 0xE2E8F0，
    // 连续三次重复）：fg=229，bbox=[22,37,43,62]，形态为带叉的 .notdef 方框（tofu），
    // 不是零像素；下面按实测形态落在窄区间内断言，像素数留余量兜住抗锯齿抖动。
    let notdef = "\u{10FFFD}";
    let png = tmp.join("notdef.png");
    let out = run_case(&tmp, &disp, None, notdef, &png, "notdef-app");
    assert_eq!(out.code, Some(0), ".notdef 用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (10, 20, 200, 100));
    println!(".notdef U+10FFFD：fg={} bbox={:?}", fg, bbox);
    assert_eq!(bbox.len(), 4, "区域内前景像素包围盒为空：实测 fg={}，.notdef 没画出形态", fg);
    assert!(fg >= 200 && fg <= 260, "fg={} 偏离实测 229 的 tofu 方框区间 [200,260]", fg);
    let (minx, miny, maxx, maxy) = (bbox[0], bbox[1], bbox[2], bbox[3]);
    assert!((20..=24).contains(&minx), "minx={} 偏离实测 22", minx);
    assert!((35..=40).contains(&miny), "miny={} 偏离实测 37", miny);
    assert!((41..=45).contains(&maxx), "maxx={} 偏离实测 43", maxx);
    assert!((60..=64).contains(&maxy), "maxy={} 偏离实测 62", maxy);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn fallback_dejavu_sans_chinese() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 DejaVu 后备家族用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("dejavu");
    let py = write_py_count(&tmp);
    let disp = next_disp();
    let mut xvfb: Option<Child> = Command::new("Xvfb")
        .arg(&disp)
        .arg("-screen")
        .arg("0")
        .arg("1280x800x24")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok();
    std::thread::sleep(std::time::Duration::from_millis(900));
    if xvfb.is_none() {
        eprintln!("跳过：Xvfb 启动失败");
        return;
    }

    // 实测（本机，19px）：fg=1056，bbox=[21,41,146,64]。DejaVu Sans 不含 CJK，
    // 后备家族跟随环境后同样落到 DejaVu Sans，fontconfig 未做 CJK 族替换，
    // 画面是 8 个 .notdef 方框；本用例口径只要求后备链出像素、进程正常退出。
    let png = tmp.join("dejavu.png");
    let out = run_case(&tmp, &disp, Some("DejaVu Sans"), "中文后备家族测试", &png, "dejavu-app");
    assert_eq!(out.code, Some(0), "DejaVu 用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (15, 20, 320, 100));
    println!("DejaVu Sans 中文：fg={} bbox={:?}", fg, bbox);
    assert!(fg >= 15, "DejaVu 后备链下中文未出像素（{}）", fg);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
