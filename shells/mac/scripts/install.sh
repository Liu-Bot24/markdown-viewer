#!/usr/bin/env bash
set -euo pipefail

MAC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
ROOT="$(cd "$MAC_DIR/../.." && pwd -P)"
SRC_APP="$ROOT/dist/MD Viewer.app"
SRC_CLI="$MAC_DIR/bin/mdview"

if [ ! -d "$SRC_APP" ]; then
  echo "未找到 $SRC_APP，请先运行 npm run app:mac 构建。" >&2
  exit 1
fi

DEST_DIR="$HOME/Applications"
mkdir -p "$DEST_DIR"
rm -rf "$DEST_DIR/MD Viewer.app"
cp -R "$SRC_APP" "$DEST_DIR/MD Viewer.app"
echo "已安装应用到: $DEST_DIR/MD Viewer.app"

BIN_DIR="$HOME/.local/bin"
if [ -d "/usr/local/bin" ] && [ -w "/usr/local/bin" ]; then
  BIN_DIR="/usr/local/bin"
else
  mkdir -p "$BIN_DIR"
fi

chmod +x "$SRC_CLI"
ln -sf "$SRC_CLI" "$BIN_DIR/mdview"
echo "已链接命令行工具: $BIN_DIR/mdview -> $SRC_CLI"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "提示：请将 $BIN_DIR 加入你的 PATH（例如在 ~/.zshrc 中添加 export PATH=\"$BIN_DIR:\$PATH\"）。" ;;
esac
