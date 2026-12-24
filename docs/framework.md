# Lumen 内置框架层（v0.11.0）

> 一句话：`std/` 之外不再需要任何第三方依赖——GUI、网络、系统调用是**编译器自带原语**，
> 其上是 Lumen 自己写的框架模块（窗口/控件、HTTP 服务、日志、配置、调度、随机数），
> 再往上是演示「超大型项目服务」`apps/consoled`。
>
> 全部内容都经过无头环境实测：Xvfb + ImageMagick 截图像素校验、curl 端到端断言、
> 断言式自测；证据路径见 §7。

## 1. 分层与设计取舍

```
┌─────────────────────────────────────────────────────────────┐
│ apps/consoled      HTTP 服务 + GUI 实时看板 + 日志/配置/采样线程 │
│ apps/widget-gallery 控件画廊   apps/http-lab 路由实验室          │
├─────────────────────────────────────────────────────────────┤
│ std/app.lm  std/gui.lm  std/widgets.lm  std/http.lm  std/net.lm │
│ std/log.lm  std/config.lm  std/task.lm  std/path.lm  std/rand.lm│
├─────────────────────────────────────────────────────────────┤
│ 内置原语（rust 侧 rt.rs 的 C 运行时 + interp 解释档实装）        │
│   gui_* 13 条   net_* 8 条   sys_* 14 条   append_file_ok       │
└─────────────────────────────────────────────────────────────┘
```

三条硬约束决定了实现方式：

1. **语言没有全局变量、没有指针算术、没有结构体布局控制**，所以 X11 的
   `XEvent`（192 字节联合体）、`sockaddr`、`DIR*` 这类东西不可能在 Lumen 侧构造。
   → 统一沉到 C 运行时里，Lumen 侧只看到 int/string 句柄与打包位。
2. **GUI 不能给编译器强加链接依赖**。`libX11` 在首次 `gui_open` 时 `dlopen`，
   没装 X11 的机器照样能编译、能跑纯服务程序；只有真正开窗才需要显示服务。
3. **三档一致**（解释 / JIT / C 原生）是仓库既有红线。GUI 在解释档没有 X11 绑定，
   `gui_open` 会**明确报错**（而不是假装成功）；网络与系统原语在解释档用 Rust 标准库
   实装，语义与 C 后端对齐（失败写错误槽、不 panic）。

## 2. 原语参考

错误约定与既有 I/O 内建一致：**失败不退出进程**，返回零值（`-1` / `""` / `false`）
并把原因写进错误槽，用 `last_error()` / `has_error()` / `clear_error()` 观察。
例外：`gui_open` 在连不上 X 时返回 `-1` 且错误槽写明原因。

### 2.1 GUI（13 条）

| 原语 | 说明 |
|---|---|
| `gui_open(w, h, title) -> int` | 开窗，返回句柄；内部等 `MapNotify` 后才返回，返回即可 `present` |
| `gui_close(id)` | 销毁窗口与后台位图 |
| `gui_clear(id, color)` | 整窗底色 |
| `gui_fill(id, x, y, w, h, color)` | 填充矩形 |
| `gui_stroke(id, x, y, w, h, color, thick)` | 矩形描边 |
| `gui_line(id, x0, y0, x1, y1, color, thick)` | 直线 |
| `gui_circle(id, cx, cy, r, color, fill)` | 圆（`fill=1` 填充） |
| `gui_text(id, x, y, s, color, size)` | 文本；`size` 为真实像素字号，`<=0` 取默认 14，夹紧到 8..96；Xft 后端可渲染中文等 CJK、缺字自动换 CJK 后备字体，回退核心字体时非 ASCII 画成 `?`；主字体家族可用环境变量 `LUMEN_GUI_FONT` 覆盖 |
| `gui_text_width(s, size) -> int` | 文本像素宽 |
| `gui_present(id)` | 把后台位图提交到窗口（双缓冲，无闪烁） |
| `gui_poll(id) -> int` | 取一个事件，打包格式见下 |
| `gui_size(id) -> int` | `w<<32 \| h` |
| `gui_should_close(id) -> int` | 1 = 已关闭 |

**事件打包**：`type<<56 | key<<48 | x<<24 | y<<24`。
`type`：1 键盘按下、2 鼠标按下、3 鼠标松开、4 鼠标移动、5 曝光、6 尺寸变化、7 关窗请求。
鼠标键 `key`：1 左 / 2 中 / 3 右。曝光事件到达时运行时会自动重铺最后一帧，
静态界面不需要自己处理重绘（但仍会收到事件，方便做统计）。

**双缓冲与重铺**：绘制全部落在窗口同尺寸的 Pixmap 上，`gui_present` 才 `XCopyArea`
到窗口。窗口管理器（Openbox 等）的 reparent 是异步的，`gui_open` 里的
`MapNotify` 等待就是为此——否则第一帧会被 X 服务器丢弃。

### 2.2 网络（8 条，阻塞 socket）

| 原语 | 说明 |
|---|---|
| `net_listen(host, port) -> int` | 监听；`host` 空串 = 全部地址；失败 `-1` |
| `net_accept(fd) -> int` | 接受连接；配合 `net_timeout` 可做轮询式 accept |
| `net_connect(host, port) -> int` | 连接 |
| `net_send(fd, data) -> int` | 发完为止，返回字节数 |
| `net_recv(fd, max) -> string` | 最多读 `max` 字节（上限 1 MB）；**EOF 返回空串且不写错误槽** |
| `net_close(fd)` | |
| `net_timeout(fd, ms)` | `SO_RCVTIMEO`/`SO_SNDTIMEO`；0 = 不超时 |
| `net_peer(fd) -> string` | `"ip:port"` |

### 2.3 系统（14 条）

`sys_mkdir(path, recursive)` / `sys_remove` / `sys_rename` / `sys_list` /
`sys_is_dir` / `sys_size` / `sys_mtime_ms` / `sys_cwd` / `sys_sleep_ms` /
`sys_mono_ms` / `sys_pid` / `sys_hostname` / `sys_setenv` /
`sys_timefmt(fmt, ms)`（strftime，本地时区），以及 `append_file_ok(path, data)`（追加写）。

`sys_list` 返回的条目**不排序**（顺序即 `readdir` 顺序，便于观察文件系统行为）；
需要稳定顺序请自己排序。

### 2.4 平台边界

| 平台 | GUI | 网络 / 系统 |
|---|---|---|
| Linux（glibc） | 需要 `libX11.so.6` + 24 位 TrueColor 视觉 | 全支持 |
| 解释档（`lumen run`） | `gui_open` 明确报错 | 全支持（Rust 标准库实装） |
| Windows（MinGW） | 桩：报「GUI 需要 X11」 | 桩：报「网络/系统原语不支持 Windows」 |

## 3. 框架模块

所有模块都是普通 `.lm` 源文件，`import` 相对路径引入；导出名全局唯一，统一前缀。

### 3.1 `std/gui.lm`（前缀 `g`）

结构体 `UiRect { x, y, w, h }`、`UiEvent { kind, key, x, y }`、
`UiTheme { bg, panel, panel2, text, muted, accent, accent2, ok, warn, danger, border }`。

关键函数：`gtheme_dark()` / `gtheme_light()`、`gopen` / `gclose` / `gclear` / `gpresent`、
`gwidth` / `gheight` / `gclosed` / `gpoll`、`gtext` / `gtext_w` / `gtext_right` / `gtext_center`、
`gfill` / `gstroke` / `gline` / `gcircle`、`ginset` / `gsplit_row` / `gsplit_col` / `ghit`、
图表 `gbars` / `gseries` / `ggauge` / `gspark`。

```lumen
import "../std/gui.lm"

function main(): int
  local th = gtheme_dark();
  local win = gopen(480, 280, "hello gui");
  if win < 0 then
    print(last_error());
    return 1
  end;
  local hist: int[] = [12, 40, 22, 68, 90, 55, 70];
  gclear(win, th.bg);
  gtext(win, 20, 40, "lumen built-in gui", th.text, 1);
  gseries(win, UiRect { x = 20, y = 70, w = 440, h = 160 }, hist, 100, th.accent);
  gpresent(win);
  sys_sleep_ms(1500);
  gclose(win);
  return 0
end
```

### 3.2 `std/widgets.lm`（前缀 `wg`）

即时模式控件：`wg_titlebar` / `wg_panel` / `wg_label` / `wg_button`（返回是否命中）/
`wg_progress` / `wg_badge`（返回宽度）/ `wg_kv` / `wg_divider` / `wg_table_head`。
没有保留状态：按钮的 hover 由调用方把「当前鼠标位置命中」传进来，这样事件循环里不需要
控件树，也不会出现「状态和画面不同步」。

### 3.3 `std/net.lm`（前缀 `ne`）与 `std/http.lm`（前缀 `ht`）

`ne_*` 是 socket 薄封装，另加 `ne_recv_all`（读到 EOF/空闲超时）与
`ne_client_get` / `ne_client_post`（够用的 HTTP 客户端）。

`ht_*` 是 HTTP/1.1 服务端：

- `ht_read_request(fd, maxbytes)`：读到 `\r\n\r\n`，按 `Content-Length` 补 body；
  请求行畸形 / 头部超过 `maxbytes` / `Content-Length` 超过 `maxbytes` → 返回空 path 的请求，
  调用方回 400（不会崩，也不会无限读）。
- `ht_route_*`：精确匹配（method + path），返回调用方自定的 handler id。
  路由不接管函数指针——没有泛型、没有统一闭包类型时，用 int id + `if/elseif` 分派最稳。
- `ht_static(root, path)`：``..`` 逃逸一律 403；目录 → 404；`/` → `index.html`；
  MIME 按扩展名（html/css/js/json/png/jpg/svg/txt/lm …）。
- 响应一律 `Connection: close`（**未实现 keep-alive**，这是明确的取舍：单连接单请求，
  代码路径短、没有超时状态机）。
- 服务线程用「`net_timeout(listen, 200)` + 轮询 accept」实现可停止的服务循环。

### 3.4 `std/log.lm`（前缀 `lg`）

级别 0 DEBUG / 1 INFO / 2 WARN / 3 ERROR，低于阈值不写。
行格式：`2026-12-20 23:10:00 [INFO ] tag: msg`（`sys_timefmt` 本地时区）。
`Logger` 是值类型，写日志返回更新后的 `Logger`（`count` 自增），跨线程写同一个文件
时每行是一次 `O_APPEND` 追加，不会互撕。`lg_read_tail(path, n)` 给 `/api/logs` 与看板用。

### 3.5 `std/config.lm`（前缀 `cf`）

`key = value` + `#`/`;` 注释 + `[section]` 前缀 + **后者覆盖前者**。
`cf_get_env` 实现「环境变量优先」：`server.port` 对应 `SERVER_PORT`。
配置读不到不报错，返回空 `Cfg`，调用方拿默认值——服务启动不该因为少一个配置文件就死。

### 3.6 `std/task.lm`（前缀 `tk`）

周期调度器（纯函数式，`now` 由调用方传入，方便单测）：
`tk_every` / `tk_due` / `tk_mark` / `tk_tick`（一轮返回所有到期下标）。
线程池辅助 `tk_chan` / `tk_counter` / `tk_spawn_workers` 基于 `spawn` + `chan[int]` + `shared[int]`。

### 3.7 `std/path.lm`（前缀 `pt`）与 `std/rand.lm`（前缀 `rd`）

`pt_*`：纯字符串路径运算（`join/base/dir/ext/stem/is_abs/normalize`）+ `pt_files`
（递归列文件，深度上限 8，排序输出）。
`rd_*`：确定性伪随机（同种子同序列），自测里锁死前 8 个输出。**实现是 32 位取模 LCG**——
Lumen 目前没有位运算（无 XOR/移位），写不了 splitmix64/xorshift，所以分布质量一般，**不可用于密码学**。

### 3.8 `std/app.lm`（前缀 `ap`）

应用容器最小件：`ap_new`（装机信息 + 启动时刻）、`ap_uptime_ms` / `ap_fmt_ms` /
`ap_pad2`、`ap_banner`（ASCII 横幅）、`ap_status_json`（状态 JSON）、
`ap_shutdown_line`（关机摘要）。不做信号处理、不解析命令行——那些属于应用。

## 4. 演示应用：`apps/consoled`

一个「能上生产的最小服务骨架」，把上面所有层串起来：

```
./consoled                        # GUI 实时看板（需要 DISPLAY）
./consoled --headless             # 纯服务，Ctrl-C 结束
./consoled --headless --port 18501 --requests 3 --seconds 15
```

- **线程模型**：主线程（GUI 或 headless 循环）+ `serve` 线程（accept/路由）+ `sampler` 线程
  （每 500 ms 采 `/proc/stat`、`/proc/meminfo`）。采样结果通过 `chan[int]` 给画曲线，
  通过 `shared[int]` 给 HTTP 线程读最新值——不共享可变容器，就不会有数据竞争。
- **路由**：`/`（静态看板）、`/health`、`/api/status`、`/api/metrics`、`/api/logs?n=`、
  `POST /api/log`、`/static/*`。
- **可停止**：`stop.store(1)` + 关闭监听 fd，accept 立刻返回，线程 `future.get()` 收尾，
  然后写关机日志并打印摘要。
- **GUI 模式**：标题栏 + 服务状态 KV + 日志尾部 + CPU 折线 + 内存仪表 + 请求计数；
  `Q` / `Esc` / 关窗退出；点击清空曲线。

## 5. 无头验收

GUI 在本仓库的验收方式是**像素级**的，不是「进程没崩就算过」：

```bash
Xvfb :77 -screen 0 1280x800x24 &
DISPLAY=:77 ./apps/widget-gallery/widget-gallery &
sleep 2
DISPLAY=:77 import -window $(DISPLAY=:77 xdotool search --name "Lumen Widget Gallery" | head -1) shot.png
python3 - <<'PY'
from PIL import Image, ImageStat
im = Image.open("shot.png").convert("RGB")
st = ImageStat.Stat(im)
print("size", im.size, "mean", [round(v,1) for v in st.mean], "stddev", [round(v,1) for v in st.stddev])
assert min(st.stddev) > 3, "画面几乎是单色，说明没画东西"
PY
```

HTTP 用 curl 断言（`apps/consoled`、`apps/http-lab` 各自 README 里有完整脚本）：

```bash
./consoled --headless --requests 4 --seconds 20 &
sleep 0.5
curl -sS -i http://127.0.0.1:18500/health
curl -sS http://127.0.0.1:18500/api/status | head -c 200
curl -sS "http://127.0.0.1:18500/api/logs?n=5"
```

一键脚本：`dev/verify-framework.sh`（编译全部演示 + 自测 + 截图校验 + curl 断言，
失败非 0 退出）。

## 6. 已知约束（诚实清单）

1. **文本后端可回退**：优先 Xft（dlopen libXft + libXrender，fontconfig 取 `Noto Sans CJK SC`），UTF-8 原样透传，中文等 CJK 可渲染；缺库 / 缺符号 / 无 XRender 格式 / `LUMEN_GUI_NO_XFT=1` 时回退 X11 核心字体，非 ASCII 画成 `?`。emoji / 彩色字形不在支持范围。
2. **颜色假设 24 位 TrueColor**：颜色值直接当像素用；PseudoColor 视觉会走样。
3. **解释档没有 GUI**：`lumen run` 下 `gui_open` 返回 -1 并报错。
4. **HTTP 无 keep-alive**、无 chunked、无 TLS、无 HTTP/2；请求头上限由调用方传。
5. **TCP 阻塞 + 超时**，没有事件多路复用（epoll）；几百个并发连接够用，再多请上多进程。
6. **Windows**：GUI/网络/系统原语是明确报错的桩，不是静默失败。
7. `sys_list` 不排序；`pt_files` 排序但深度上限 8。
8. **`std/string.lm` 的 `substr` 是严格越界语义**：`hi > #s` 直接写错误槽并返回空串
   （不是截断）。用它切「最多 N 个字符」的日志行时必须自己夹：`if cut > N then cut = N end`，
   否则整行变成空串——本项目就踩过这个坑（看板日志区一片空白）。
9. **错误槽是全局的、粘滞的**：上一个失败的 `net_accept` 超时 / `gui_poll` 空转都会留下错误，
   所以「`clear_error()` → 读文件 → `has_error()`」这个组合必须先清再读，
   `std/log.lm`、`std/config.lm`、`std/http.lm`、`std/fs.lm` 都按这个顺序写。
10. **`read_file` 现在能读 `/proc`、`/sys` 这类 `st_size == 0` 的伪文件**（运行时按块读到 EOF），
    此前只按 `stat` 大小申请缓冲，读到 0 字节。

## 7. 证据索引

| 内容 | 位置 |
|---|---|
| 原语一致性测试（表 ↔ C 符号 ↔ 解释器） | `lumen/tests/builtins_table.rs` |
| GUI 画廊自测与截图 | `apps/widget-gallery/shots/` |
| HTTP 路由实验室与 curl 记录 | `apps/http-lab/README.md` |
| 服务控制台端到端 | `apps/consoled/README.md` |
| 一键验收 | `dev/verify-framework.sh` |
| 模块自测 | `std/examples/gui_*.lm`、`std/examples/http_*.lm`、`std/examples/svc_*.lm` |
