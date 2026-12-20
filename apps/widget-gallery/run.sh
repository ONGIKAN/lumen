#!/bin/sh
# widget-gallery 启动 + 截图脚本（无头环境，Xvfb :101）
# 用法：sh run.sh
# 步骤：确保 :101 上的 Xvfb 在跑 → C 后端构建 → 运行 2 秒 → 截窗口到 shots/shot.png
set -e
cd "$(dirname "$0")"

# 1. 确保 Xvfb :101 在运行（已在跑则复用）
if ! xdpyinfo -display :101 >/dev/null 2>&1; then
  Xvfb :101 -screen 0 1280x800x24 >/tmp/xvfb101.log 2>&1 &
  sleep 1.5
fi

# 2. C 后端构建（lumen build，走 C 后端）
../../lumen/target/release/lumen build main.lm -o gallery_app

# 3. 后台运行，2 秒后截图
DISPLAY=:101 ./gallery_app &
APP=$!
sleep 2
WIN=$(DISPLAY=:101 xdotool search --name "Lumen Widget Gallery" | head -1)
DISPLAY=:101 import -window "$WIN" shots/shot.png
kill "$APP" 2>/dev/null || true
wait "$APP" 2>/dev/null || true
echo "screenshot: shots/shot.png"
