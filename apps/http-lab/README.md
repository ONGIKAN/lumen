# http-lab（std/http.lm 演示服务）

Lumen P2 工作包的演示应用：基于 `std/net.lm`（TCP 封装 + HTTP/1.1 客户端）与
`std/http.lm`（HTTP/1.1 服务端：请求解析、路由、响应序列化、静态文件、MIME）。

## 目录

```
apps/http-lab/
├── main.lm            # 入口：参数解析、路由注册、accept 主循环
├── static/
│   ├── index.html     # 演示首页
│   └── style.css      # 演示样式
└── .tmp/              # 编译产物与运行日志（本地产物，不提交）
```

## 构建与运行

编译器（只读，不重新 cargo build）：`../../lumen/target/release/lumen`

```bash
# 编译（C 后端）
lumen build main.lm -o .tmp/http-lab

# 运行（默认 127.0.0.1:18400，静态根 ./static）
./.tmp/http-lab --host 127.0.0.1 --port 18400 --root static
```

### 启动参数

| 参数 | 说明 | 默认 |
|---|---|---|
| `--host <h>` | 监听地址 | `127.0.0.1` |
| `--port <p>` | 端口（W2 范围 18400–18499） | `18400` |
| `--root <dir>` | 静态文件根目录 | `static` |
| `--requests N` | 处理 N 个请求后退出（`0` = 不限制） | `0` |

## 路由

| 方法 | 路径 | 行为 |
|---|---|---|
| GET | `/health` | 200 JSON：`{"status":"ok","pid":...,"peer":...}` |
| GET | `/static/<file>` | 静态文件，按扩展名给 Content-Type |
| POST | `/echo` | 回显 body，Content-Type 透传 |
| 其他 | — | 404 纯文本 |

## 自测

- 离线解析单测（不联网，断言 PASS/FAIL）：

  ```bash
  lumen build ../../std/examples/http_parse_test.lm -o .tmp/http_parse_test
  ./.tmp/http_parse_test
  ```

  覆盖：正常请求、缺 Host、畸形请求行、Content-Length 超限（413）、超长头部（431）、
  body 含 CRLF、路由精确匹配、MIME、序列化、静态文件防逃逸（403/404/200）、`ht_res_file`。

- 客户端示例（需先起本服务）：

  ```bash
  lumen build ../../std/examples/http_client_demo.lm -o .tmp/http_client_demo
  ./.tmp/http_client_demo
  ```

## 边界与降级声明

- **不实现 keep-alive**：每个请求一条 TCP 连接，响应头固定 `Connection: close`，
  不支持管线化（pipelining）。
- **串行处理**：语言没有线程池 / 异步模型，accept 循环串行服务连接；并发请求在
  监听队列里排队，单连接吞吐受此限制。
- 只解析 **Content-Length** 定长 body；不解析 chunked `Transfer-Encoding`、
  multipart 表单；URL 百分号编码（`%XX`）不做解码。
- 请求头块上限 8192 字节；body 内部 sanity 上限 16 MiB，超过判 413。
- HTTP/1.1 要求 `Host`，缺失判 400。
- 静态文件防逃逸：路径段出现 `..` 判 403；不跟踪符号链接，不解码 `%2e%2e`。
- 客户端只发明文 HTTP/1.1；不做 TLS、不跟随重定向、不解析 chunked 响应。
- 语言侧没有信号处理内建：SIGTERM 走默认处置直接终止进程（退出码 143）；
  优雅退出路径为 `--requests N` 计数退出。
