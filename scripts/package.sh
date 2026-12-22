#!/bin/bash
# 发行打包：release 构建 → 汇总二进制与文档 → 二进制 tar.gz；--tag 路径再用
# git archive 从已校验标签现打源码 tar.gz；三者的 SHA256SUMS 落到 dist/。
#
# 版本号从 lumen/Cargo.toml 读取，不在脚本里手写死。
# 附件命名：
#   二进制包：lumen-<ver>-<target>.tar.gz
#   源码包：  Lumen-v<ver>-src.tar.gz（git archive <tag>，与标签逐字节一致；仅 --tag 路径生成）
#   校验和：  SHA256SUMS（覆盖上述归档）
#
# 用法：
#   scripts/package.sh [选项]
#
# 选项：
#   --tag <tag>          发行标签校验：要求工作树干净、本地存在该标签、且标签指向 HEAD；
#                        任一不满足即非零退出，不静默出包。
#   --upload-gh          打包后通过 gh 上传到 GitHub Release（需要 gh 已登录且网络可达）；
#                        缺 gh 或无网时专用报错退出，不会静默跳过。不传本参数时脚本不联网。
#   --force-platform     跳过平台闸门：允许在非 Linux / 非 x86_64 上出包。
#                        风险：产物是宿主三元组原生编译，FFI（pthread/dlopen/mmap）与
#                        代码生成在其它平台未经验证，目标平台上可能无法运行；风险自负。
#   -h, --help           显示本帮助。
#
# 闸门与诊断口径：
#   - 平台闸门：uname -s 期望 Linux、uname -m 期望 x86_64；不符即拒绝（退出码 3），
#     打印实际检测值与期望。负向测试可设 LUMEN_PKG_OS / LUMEN_PKG_ARCH 覆盖检测值。
#   - 网络闸门：仅 --upload-gh 路径需要联网；gh 缺失或探测不可达时专用报错（退出码 5）。
#     负向测试可设 LUMEN_PKG_OFFLINE=1 强制离线模拟、LUMEN_PKG_NO_GH=1 模拟 gh 缺失。
#   - 标签闸门：工作树脏（退出码 6）、标签不存在（退出码 4）、标签指向与 HEAD 不一致（退出码 4）。
#   - 缺工具（cargo/rustc/tar/sha256sum/git）、缺必须随包发布的文件、包内缺关键条目，
#     都直接非零退出（退出码 2），不允许静默出包。
#   - 本地构建一律 cargo build --release --offline；脚本不主动访问网络。
set -euo pipefail
cd "$(dirname "$0")/.."

show_help() {
  sed -n '2,27p' "$0"
}

TAG=""
FORCE_PLATFORM=0
UPLOAD_GH=0
while [ $# -gt 0 ]; do
  case "$1" in
    --tag)
      [ $# -ge 2 ] || { echo "package.sh: --tag 需要 <tag> 参数" >&2; exit 2; }
      TAG="$2"; shift 2;;
    --force-platform) FORCE_PLATFORM=1; shift;;
    --upload-gh) UPLOAD_GH=1; shift;;
    -h|--help) show_help; exit 0;;
    *) echo "package.sh: 未知参数 $1（用 --help 查看用法）" >&2; exit 2;;
  esac
done

# ---------- 0) 前置工具检查：缺什么报什么，不让下游抛难懂的错 ----------
need() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "package.sh: 缺少必需工具：$1" >&2
    exit 2
  fi
}
need cargo
need rustc
need tar
need sha256sum

# ---------- 1) 平台闸门：只保证 Linux / x86_64 宿主出包 ----------
# 检测值可用环境变量覆盖，专供负向测试（LUMEN_PKG_OS / LUMEN_PKG_ARCH）；
# 正常留空，直接读 uname。
SYS="$(uname -s)"
MACH="$(uname -m)"
if [ -n "${LUMEN_PKG_OS:-}" ]; then SYS="$LUMEN_PKG_OS"; fi
if [ -n "${LUMEN_PKG_ARCH:-}" ]; then MACH="$LUMEN_PKG_ARCH"; fi

if [ "$SYS" != "Linux" ] || [ "$MACH" != "x86_64" ]; then
  if [ "$FORCE_PLATFORM" -eq 1 ]; then
    echo "package.sh: 警告：--force-platform 已跳过平台闸门（检测值 $SYS / $MACH）。" >&2
    echo "  产物为宿主三元组原生编译，FFI 与代码生成在该平台未经验证，可能无法运行；风险自负。" >&2
  else
    echo "package.sh: 平台不匹配，拒绝出包。" >&2
    echo "  检测到操作系统：$SYS（期望 Linux）" >&2
    echo "  检测到架构：    $MACH（期望 x86_64）" >&2
    echo "  本脚本打包宿主三元组产物；非 Linux/x86_64 上 pthread/dlopen/mmap 等 FFI 与代码生成未经验证。" >&2
    echo "  如确需强行出包，显式传 --force-platform（风险自负，不保证产物在目标平台可用）。" >&2
    exit 3
  fi
fi

# ---------- 2) 版本与目标三元组（rustc -vV 的 host 字段） ----------
VERSION="$(awk -F'"' '/^version = / { print $2; exit }' lumen/Cargo.toml)"
if [ -z "$VERSION" ]; then
  echo "package.sh: 无法从 lumen/Cargo.toml 解析 version" >&2
  exit 2
fi
TRIPLE="$(rustc -vV | awk '/^host:/ { print $2 }')"
if [ -z "$TRIPLE" ]; then
  echo "package.sh: 无法从 rustc -vV 解析 host 三元组" >&2
  exit 2
fi
NAME="lumen-${VERSION}-${TRIPLE}"
DIST="dist"

# 网络探测：仅 --upload-gh 路径使用。env LUMEN_PKG_OFFLINE=1 强制返回不可达，供负向测试；
# LUMEN_PKG_NO_GH=1 模拟 gh 缺失（测试钩子，正常打包不要设）。
network_ok() {
  if [ "${LUMEN_PKG_OFFLINE:-0}" = "1" ]; then return 1; fi
  if command -v curl >/dev/null 2>&1; then
    curl -fsS --max-time 5 -o /dev/null https://api.github.com/ && return 0
  fi
  if [ "${LUMEN_PKG_NO_GH:-0}" != "1" ] && command -v gh >/dev/null 2>&1; then
    gh api rate_limit >/dev/null 2>&1 && return 0
  fi
  return 1
}

# ---------- 3) 标签校验：工作树干净 → 标签存在 → 标签指向 HEAD ----------
if [ -n "$TAG" ]; then
  need git

  dirty="$(git status --porcelain=v1 -uall)"
  if [ -n "$dirty" ]; then
    echo "package.sh: 工作树不干净，拒绝按标签 $TAG 出包。未提交条目：" >&2
    printf '%s\n' "$dirty" | sed 's/^/  /' >&2
    exit 6
  fi

  if ! git rev-parse -q --verify "refs/tags/$TAG" >/dev/null 2>&1; then
    echo "package.sh: git tag 不存在：$TAG（本地仓库无此 tag，拒绝出包）" >&2
    exit 4
  fi

  TAG_COMMIT="$(git rev-parse "$TAG^{commit}")"
  HEAD_COMMIT="$(git rev-parse HEAD)"
  if [ "$TAG_COMMIT" != "$HEAD_COMMIT" ]; then
    echo "package.sh: 标签与 HEAD 不一致，拒绝出包：" >&2
    echo "  标签 $TAG 指向：$TAG_COMMIT" >&2
    echo "  当前 HEAD：      $HEAD_COMMIT" >&2
    exit 4
  fi

  # 标签名必须与 Cargo.toml 版本一致（兼容前导 v：v0.11.0 ↔ 0.11.0）。
  # 否则归档名（取 manifest 版本）与 GitHub Release 名（取标签）会对不上，
  # 而旧版闸门对此静默放行。
  TAG_VER="${TAG#v}"
  if [ "$TAG_VER" != "$VERSION" ]; then
    echo "package.sh: 标签版本与 Cargo.toml 不一致，拒绝出包：" >&2
    echo "  标签 $TAG → 版本 $TAG_VER；lumen/Cargo.toml 版本 $VERSION" >&2
    exit 4
  fi
fi

# --upload-gh 必须与 --tag 一起用（Release 名取标签）。
if [ "$UPLOAD_GH" -eq 1 ] && [ -z "$TAG" ]; then
  echo "package.sh: --upload-gh 必须配合 --tag <tag> 使用（Release 名取自标签）" >&2
  exit 2
fi

# 网络/工具预检（--upload-gh 路径）：在构建之前亮红，缺 gh 或无网不静默跳过。
if [ "$UPLOAD_GH" -eq 1 ]; then
  if [ "${LUMEN_PKG_NO_GH:-0}" = "1" ] || ! command -v gh >/dev/null 2>&1; then
    echo "package.sh: 要求 --upload-gh，但 gh 不在 PATH（GitHub CLI 未安装）。" >&2
    echo "  不静默跳过上传：请安装并登录 gh，或去掉 --upload-gh 只出本地包。" >&2
    exit 5
  fi
  if ! network_ok; then
    echo "package.sh: 要求 --upload-gh，但网络不可达（探测 GitHub API 失败）。" >&2
    echo "  不静默跳过上传：请检查网络与 gh 登录态，或去掉 --upload-gh 只出本地包。" >&2
    exit 5
  fi
fi

# ---------- 4) 必须随包发布的源文件：先盘点，缺任一就报错 ----------
REQUIRED=(README.md LICENSE NOTICE docs examples demo std)
missing=()
for f in "${REQUIRED[@]}"; do
  [ -e "$f" ] || missing+=("$f")
done
if [ ${#missing[@]} -gt 0 ]; then
  echo "package.sh: 打包前缺少必需条目：${missing[*]}" >&2
  exit 2
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

echo "== cargo build --release --offline"
( cd lumen && cargo build --release --offline )

if [ ! -x lumen/target/release/lumen ]; then
  echo "package.sh: release 二进制不存在或不可执行：lumen/target/release/lumen" >&2
  exit 2
fi

# 内嵌版本闸门：二进制 `lumen version` 必须与 Cargo.toml 一致；
# 防止源码侧改了 manifest 却漏改版本常量（历史上 main.rs 曾硬编码 0.7.0）。
BIN_VER="$(lumen/target/release/lumen version 2>/dev/null | awk '{print $2}')"
if [ -z "$BIN_VER" ] || [ "$BIN_VER" != "$VERSION" ]; then
  echo "package.sh: 二进制内嵌版本与 Cargo.toml 不一致：二进制 '$BIN_VER'，manifest '$VERSION'" >&2
  exit 4
fi

# ---------- 5) 汇总文件到暂存目录 ----------
STAGE_OUT="$STAGE/$NAME"
mkdir -p "$STAGE_OUT/docs" "$STAGE_OUT/examples" "$STAGE_OUT/demo" "$STAGE_OUT/std"

cp lumen/target/release/lumen "$STAGE_OUT/"
cp README.md LICENSE NOTICE "$STAGE_OUT/"
cp -r docs/. "$STAGE_OUT/docs/"
cp -r examples/. "$STAGE_OUT/examples/"
cp -r demo/. "$STAGE_OUT/demo/"
# 标准库（v0.4.0 起随发行包提供；漏了它发行包里的 import 会全断）
cp -r std/. "$STAGE_OUT/std/"

# ---------- 6) 打 tar.gz 并附 SHA256SUMS ----------
mkdir -p "$DIST"
ARCHIVE="$DIST/$NAME.tar.gz"
echo "== 打包 $ARCHIVE"
tar -C "$STAGE" -czf "$ARCHIVE" "$NAME"

# 包内完整性复验：关键条目必须在归档里；缺任一即失败，不允许静默成功。
echo "== 复验包内关键条目"
REQUIRED_IN_PACKAGE=(
  "$NAME/lumen"
  "$NAME/README.md"
  "$NAME/LICENSE"
  "$NAME/NOTICE"
  "$NAME/std"
)
for entry in "${REQUIRED_IN_PACKAGE[@]}"; do
  if ! tar -tzf "$ARCHIVE" "$entry" >/dev/null 2>&1; then
    echo "package.sh: 归档缺少关键条目：$entry（$ARCHIVE）" >&2
    exit 2
  fi
done

# ---------- 6b) 源码归档：仅 --tag 路径，git archive 从已校验标签现打 ----------
# 工作树脏 / 标签不存在 / 标签与 HEAD 不一致 / 标签版本与 manifest 不一致，
# 已在第 3 步闸门拒绝；这里直接从标签 ref 导出，归档内容与标签逐字节一致。
SRC_ARCHIVE=""
if [ -n "$TAG" ]; then
  SRC_NAME="Lumen-v${VERSION}-src"
  SRC_ARCHIVE="$DIST/${SRC_NAME}.tar.gz"
  echo "== 打包源码 $SRC_ARCHIVE（git archive $TAG）"
  git archive --format=tar.gz --prefix="${SRC_NAME}/" -o "$SRC_ARCHIVE" "$TAG"
  # 源码包必须能解出条目（不允许静默出空包）。
  # 注意：不要写 `tar -tzf … | grep -q .`——grep -q 命中即退出会给 tar 发 SIGPIPE，
  # 在 `set -o pipefail` 下整条管道返回 141，把好好的包判成坏包（v0.14.0 首次发版踩到）。
  # 用 wc -l 吃掉全部输出，既不产生 SIGPIPE 也能报出条目数。
  SRC_ENTRIES=$(tar -tzf "$SRC_ARCHIVE" | wc -l)
  if [ "${SRC_ENTRIES:-0}" -lt 1 ]; then
    echo "package.sh: 源码归档为空或不可读：$SRC_ARCHIVE" >&2
    exit 2
  fi
  echo "== 源码归档条目：$SRC_ENTRIES"
fi

echo "== 生成 SHA256SUMS"
( cd "$DIST" && sha256sum "$(basename "$ARCHIVE")" ${SRC_ARCHIVE:+"$(basename "$SRC_ARCHIVE")"} > SHA256SUMS )
# 校验和自复验：算出来的 sums 必须能被 sha256sum -c 解开
( cd "$DIST" && sha256sum -c SHA256SUMS )
cat "$DIST/SHA256SUMS"

# ---------- 7) 可选：gh 上传（预检已在前置步骤通过；这里只执行上传） ----------
if [ "$UPLOAD_GH" -eq 1 ]; then
  echo "== gh release 上传 $ARCHIVE${SRC_ARCHIVE:+ + $SRC_ARCHIVE}"
  gh release upload "$TAG" "$ARCHIVE" ${SRC_ARCHIVE:+"$SRC_ARCHIVE"} "$DIST/SHA256SUMS" --clobber
fi

echo "产物：$ARCHIVE"
