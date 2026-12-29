//! M6b 尾巴：后备字体家族可配（`LUMEN_GUI_FALLBACK`）+ `.notdef`（缺字方框）形态断言。
//!
//! 环境缺 Xvfb / Xft 库 / 中文字体 / Pillow 时整个测试明确 skip 并打印原因，
//! 口径照抄 `gui_xft_size.rs` 的 `env_missing()`，不静默当作通过。
//!
//! 覆盖判据：
//! 1. `LUMEN_GUI_FONT="NoSuchFontZZZ"` 画中文：主家族匹配不上，后备链仍出像素、退出码 0；
//! 2. `.notdef` 形态：画所有字体都不覆盖的码点 U+10FFFD（私用区末端，`fc-list
//!    :charset=10FFFD` 为空），断言的是**相对形态**而不是绝对像素（S43）：画出来了、
//!    宽高比像方框、填充率像带叉方框、高度与字号同量级、宽度与同一轮真字「中」的宽度
//!    同量级。绝对像素只打印作诊断——换机器/字体版本不许假红；
//! 3. 主字体换成拉丁字体（`DejaVu Sans`，不含 CJK）时，**默认后备仍是 CJK 匹配链**，
//!    中文出真字（包围盒宽 ≥ 180px），不是豆腐块；
//! 4. 显式 `LUMEN_GUI_FALLBACK="DejaVu Sans"` 时后备真的换成 DejaVu：中文退化成 .notdef
//!    方框（包围盒宽 ≤ 160px）——证明这个变量确实接管了后备链（而不是被忽略）。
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

/// 起一台 Xvfb 并返回 DISPLAY。显示号按进程分配、被占就换号，两路 `cargo test`
/// 并行时不撞号（S42）。
fn start_xvfb() -> (String, Child) {
    let mut n = 300 + (std::process::id() % 600) * 4 + (NEXT_ID.fetch_add(1, Ordering::SeqCst) as u32) * 4;
    for _ in 0..40 {
        let disp = format!(":{}", n);
        let sock = format!("/tmp/.X11-unix/X{}", n);
        let lock = format!("/tmp/.X{}-lock", n);
        n += 1;
        if std::path::Path::new(&sock).exists() {
            continue;
        }
        if std::path::Path::new(&lock).exists() {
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
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(4000);
        let mut ok = false;
        while std::time::Instant::now() < deadline {
            if std::path::Path::new(&sock).exists() {
                ok = true;
                break;
            }
            if let Ok(Some(_)) = ch.try_wait() {
                break;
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
  while t < 160 do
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
    env_fallback: Option<&str>,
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
    if let Some(f) = env_fallback {
        app.env("LUMEN_GUI_FALLBACK", f);
    }
    // 子进程 stdio 不许继承测试管道：断言失败提前退出时，残留进程会挂住管道尾端。
    app.stdout(Stdio::null());
    app.stderr(Stdio::null());
    let mut child = app.spawn().expect("启动被测程序失败");

    // 轮询找窗口：最多 30 次 ×100ms；找不到就杀进程，不等裸截图挂死。
    let mut win_id = String::new();
    for _ in 0..60 {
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
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    let png = tmp.join("bogus.png");
    let out = run_case(&tmp, &disp, Some("NoSuchFontZZZ"), None, "回退匹配链中文测试", &png, "bogus-app");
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
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    // U+10FFFD：私用区末端，本机 `fc-list :charset=10FFFD` 为空，任何字体都不覆盖。
    //
    // 断言口径（S43，Wave-17 改）：不再钉死绝对像素区间。旧断言把 bbox 钉在
    // `22..=24 / 37..=40 / 43..=45 / 62..=64`，换机器或换字体版本必然假红——tofu 的
    // 绝对位置由字体 ascent/descent 与行高决定，不是我们承诺的语义。现在只承诺
    // **相对形态**，并与同一轮、同一字号下真实中文字形的宽度作比较：
    //   1) 画出来了（包围盒非空、前景像素数 > 0）；
    //   2) 是个"方框"而不是细线/粘连：宽高比与填充率落在方框区间；
    //   3) 高度与字号同量级（0.9×size ～ 1.8×size），排除整块填充或漏画；
    //   4) 宽度与真字宽同量级（真字宽的 0.7～1.5 倍）——tofu 是占位方框，宽度应接近一个 em。
    // 绝对像素仍打印出来供诊断，但不再当断言依据。
    let size = 19i64;
    let notdef = "\u{10FFFD}";
    let png = tmp.join("notdef.png");
    let out = run_case(&tmp, &disp, None, None, notdef, &png, "notdef-app");
    assert_eq!(out.code, Some(0), ".notdef 用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (10, 20, 200, 100));
    println!(".notdef U+10FFFD：fg={} bbox={:?}（绝对像素仅作诊断）", fg, bbox);
    assert_eq!(bbox.len(), 4, "区域内前景像素包围盒为空：实测 fg={}，.notdef 没画出形态", fg);
    assert!(fg > 0, "包围盒非空但前景像素数为 0");
    let (minx, miny, maxx, maxy) = (bbox[0], bbox[1], bbox[2], bbox[3]);
    let w = maxx - minx + 1;
    let h = maxy - miny + 1;
    assert!(w > 0 && h > 0, "包围盒退化：w={} h={}", w, h);

    // 2) 方框形态：宽高比接近 1（实测 22×26 ≈ 0.85），填充率 12%～65%（实测 229/572 ≈ 0.40）。
    let ratio = w as f64 / h as f64;
    assert!(
        (0.55..=1.45).contains(&ratio),
        ".notdef 宽高比 {:.2}（{}×{}）不像方框，可能画成了细线或粘连",
        ratio,
        w,
        h
    );
    let fill = fg as f64 / (w * h) as f64;
    assert!(
        (0.12..=0.65).contains(&fill),
        ".notdef 填充率 {:.2}（fg={} 面积={}）不像带叉方框（实测约 0.40）",
        fill,
        fg,
        w * h
    );

    // 3) 高度与字号同量级。
    assert!(
        (size as f64 * 0.9..=size as f64 * 1.8).contains(&(h as f64)),
        ".notdef 高度 {}px 与字号 {}px 不成比例",
        h,
        size
    );

    // 4) 宽度与同轮同字号的真实中文字宽同量级（相对口径，抗字体/机器漂移）。
    let cjk_png = tmp.join("cjk-ref.png");
    let cjk_out = run_case(&tmp, &disp, None, None, "中", &cjk_png, "cjk-ref-app");
    assert_eq!(cjk_out.code, Some(0), "中文字宽参照用例进程非正常退出：{:?}", cjk_out.code);
    let (cjk_fg, cjk_bbox) = count(&py, &cjk_png, (10, 20, 200, 100));
    assert_eq!(cjk_bbox.len(), 4, "中文字宽参照没出像素（fg={}）", cjk_fg);
    let cjk_w = cjk_bbox[2] - cjk_bbox[0] + 1;
    println!("参照真字「中」：fg={} 宽={}px；.notdef 宽={}px 高={}px", cjk_fg, cjk_w, w, h);
    let rel = w as f64 / cjk_w as f64;
    assert!(
        (0.7..=1.5).contains(&rel),
        ".notdef 宽 {}px 与真字宽 {}px 比例 {:.2} 超出 [0.7,1.5]：tofu 不是 em 方框？",
        w,
        cjk_w,
        rel
    );

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn dejavu_main_keeps_cjk_fallback() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 DejaVu 主字体 + 默认后备用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("dejavu-default");
    let py = write_py_count(&tmp);
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    // 主字体换成不含 CJK 的 DejaVu Sans，后备**不设**：默认后备仍是 sans-serif 的
    // CJK 匹配链，中文必须出真字。这是「不许为了统一配置把中文画成豆腐块」的回归闸门。
    let png = tmp.join("dejavu-default.png");
    let out = run_case(&tmp, &disp, Some("DejaVu Sans"), None, "中文后备家族测试", &png, "dj-default-app");
    assert_eq!(out.code, Some(0), "DejaVu 主字体用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (15, 20, 320, 100));
    println!("DejaVu 主字体 + 默认后备：fg={} bbox={:?}", fg, bbox);
    assert!(fg >= 15, "DejaVu 主字体下中文未出像素（{}）", fg);
    assert_eq!(bbox.len(), 4, "中文字形包围盒为空");
    let w = bbox[2] - bbox[0] + 1;
    assert!(w >= 180, "默认后备没给出真中文字形：包围盒宽 {}px（豆腐块约 125px）", w);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn fallback_env_takes_effect() {
    let miss = env_missing();
    if !miss.is_empty() {
        eprintln!("跳过 LUMEN_GUI_FALLBACK 用例：{}", miss.join("；"));
        return;
    }
    let tmp = scratch("fb-env");
    let py = write_py_count(&tmp);
    let (disp, xvfb_child) = start_xvfb();
    let mut xvfb: Option<Child> = Some(xvfb_child);

    // 显式把后备也换成 DejaVu Sans（不含 CJK）：中文退化成 .notdef 方框。
    // 断言宽度明显变窄，证明这个变量确实接管了后备字体链（不是被忽略）。
    let png = tmp.join("fb-env.png");
    let out = run_case(
        &tmp,
        &disp,
        Some("DejaVu Sans"),
        Some("DejaVu Sans"),
        "中文后备家族测试",
        &png,
        "fb-env-app",
    );
    assert_eq!(out.code, Some(0), "LUMEN_GUI_FALLBACK 用例进程非正常退出：{:?}", out.code);
    let (fg, bbox) = count(&py, &png, (15, 20, 320, 100));
    println!("LUMEN_GUI_FALLBACK=DejaVu Sans：fg={} bbox={:?}", fg, bbox);
    assert!(fg >= 15, "后备换成 DejaVu 后连 tofu 都没画出来（{}）", fg);
    assert_eq!(bbox.len(), 4, "tofu 包围盒为空");
    let w = bbox[2] - bbox[0] + 1;
    assert!(w <= 160, "LUMEN_GUI_FALLBACK 没生效：包围盒宽 {}px（应退化为 tofu 的 ~125px）", w);

    if let Some(c) = xvfb.as_mut() {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
