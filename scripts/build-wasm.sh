#!/usr/bin/env bash
# 把 Lumen 解释档编成 wasm32-unknown-unknown，产物拷到 assets/wasm/lumen-web.wasm。
# 一条命令复现：默认离线构建（本机不联网拉依赖）；CI 首次构建需要联网拉 crates 时用 OFFLINE=0。
# 失败非零退出，末尾打印产物字节数。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
# 独立 target 目录：不复用主仓库 target，避开工件陈旧 / 复活问题。
# 已设 CARGO_TARGET_DIR 时沿用外部值（CI / 验收可指到别处）。
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/wasmtgt}"

TARGET="wasm32-unknown-unknown"
OUT_DIR="$ROOT/assets/wasm"
mkdir -p "$OUT_DIR"

# 本机（vm）一律离线；CI runner 无本地 registry 缓存，需 OFFLINE=0 放开网络。
CARGO_ARGS=(build --lib --release --target "$TARGET")
if [ "${OFFLINE:-1}" = "1" ]; then
  CARGO_ARGS+=(--offline)
fi

echo "[build-wasm] cargo ${CARGO_ARGS[*]}"
cargo "${CARGO_ARGS[@]}" --manifest-path "$ROOT/lumen/Cargo.toml"

SRC="$CARGO_TARGET_DIR/$TARGET/release/lumen.wasm"
DST="$OUT_DIR/lumen-web.wasm"
cp "$SRC" "$DST"

SIZE="$(stat -c%s "$DST")"
echo "[build-wasm] 产物: $DST ($SIZE bytes)"
