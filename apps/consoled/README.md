# consoled —— Lumen 内置框架的「超大型」演示服务

一个进程里同时跑三件事：

1. **HTTP 服务**（`std/http.lm`，TCP 走编译内置原语）；
2. **GUI 实时看板**（`std/gui.lm` + `std/widgets.lm`，X11 走编译内置原语）；
3. **后台采样线程**（`std/task.lm` 的 `chan`/`shared` 协作，读 `/proc/stat`、`/proc/meminfo`）。

没有第三方依赖，没有 CMake/Makefile，`lumen build` 一条命令出原生二进制。

## 构建与运行

```bash
cd apps/consoled
../../lumen/target/release/lumen build src/main.lm -o consoled

./consoled                                   # GUI 看板（需要 DISPLAY）
./consoled --headless                        # 纯服务（Ctrl-C 结束）
./consoled --headless --requests 3           # 处理 3 个请求后自动退出
./consoled --headless --port 18501 --seconds 30
```

| 参数 | 含义 |
|---|---|
| `--headless` | 不开窗，只跑 HTTP 服务与采样 |
| `--port N` | 覆盖配置里的 `server.port` |
| `--requests N` | 处理完 N 个请求就退出（联调/CI 用） |
| `--seconds N` | 最多活 N 秒 |

监听地址固定 `127.0.0.1`（示例服务，不对外）。日志写到 `var/consoled.log`，
同时回显到 stdout。

## 路由

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/` | `static/index.html`（深色看板，1 s 轮询下面三个 API） |
| GET | `/static/*` | 静态文件，`..` 逃逸返回 403 |
| GET | `/health` | `{"status":"ok"}` |
| GET | `/api/status` | 名称/版本/主机/pid/端口/uptime/CPU/内存/请求数/日志路径 |
| GET | `/api/metrics` | 只给数字：`cpu_permille`、`mem_pct`、`requests`、`uptime_ms`、`pid` |
| GET | `/api/logs?n=5` | 日志尾部 N 行（默认 8，上限 200），JSON 字符串数组 |
| POST | `/api/log` | 把请求 body 写进日志（≤ max_body，超了 413） |
| * | 其它 | 404 |

## 实测证据（本机，2026-12-20）

```
$ ./consoled --headless --port 18500 --requests 4 --seconds 25 &

$ curl -sS -i http://127.0.0.1:18500/health
HTTP/1.1 200 OK
Content-Type: application/json; charset=utf-8
Content-Length: 15
Connection: close

{"status":"ok"}

$ curl -sS http://127.0.0.1:18500/api/status
{"name":"lumen-consoled","version":"0.11.0","host":"…","pid":12671,"port":18500,
 "uptime_ms":1206,"uptime":"1s","cpu_permille":0,"mem_pct":0,"requests":1,
 "log":"…/apps/consoled/var/consoled.log","ok":true}

$ curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:18500/nope
404

$ curl -sS -X POST -d 'hello from curl' http://127.0.0.1:18500/api/log
{"logged":true}
```

GUI 模式（Xvfb :103，980×620）第 4 秒的截图里可以看到：服务信息面板
（host/port/pid/uptime/requests）、CPU 折线（11 个样本，随负载起伏）、
内存进度条（11%）、日志尾部 7 行、底部 `Q / Esc quit` 提示。
证据文件：`shots/gui-console.png`。

## 设计与边界

- **线程模型**：主线程画界面/等按键，`serve` 线程 accept+路由，`sampler` 线程每 500 ms 采样。
  三者只通过 `chan[int]`（采样包 `cpu_permille*1000 + mem_pct`）和 `shared[int]`（停止位、请求计数）
  通信，不共享可变数组/Map，所以没有数据竞争的窗口。
- **停止**：`stop.store(1)` + 关闭监听 fd。`serve` 用 `net_timeout(listen, 200)` 轮询 accept，
  最多 200 ms 就会看到停止位并收尾；主线程 `future.get()` 等两个线程退出，再写关机日志。
- **HTTP 吞吐**：连接串行处理（无 epoll、无 keep-alive），适合看板/内网工具；
  高并发请上多进程或反向代理。
- **GUI 文本只支持 ASCII**，看板上的中文会画成 `?`，所以界面文案用英文。
- 采样读 `/proc` 依赖 Linux；其它平台 `--headless` 也能起服务，只是指标恒为 0。

## 目录

```
apps/consoled/
├── lumen.toml          # build: entry src/main.lm -> out consoled
├── conf/consoled.conf  # [server]/[app] 配置
├── src/main.lm         # 约 520 行：参数/采样/路由/看板/主循环
├── static/index.html   # 浏览器看板（深色 + 紫青）
└── var/consoled.log    # 运行时生成
```
