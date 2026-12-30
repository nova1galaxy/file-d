#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

TARGET="x86_64-pc-windows-gnu"

if ! rustup target list --installed | grep -qx "$TARGET"; then
  echo "Cible Rust manquante. Lance : rustup target add $TARGET" >&2
  exit 1
fi
for tool in x86_64-w64-mingw32-gcc makensis; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Outil manquant : $tool" >&2
    exit 1
  fi
done

PKG_NAME="$(grep -m1 '^name' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"
PKG_VERSION="$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"

APP_NAME="${APP_NAME:-$PKG_NAME}"
APP_VERSION="${APP_VERSION:-$PKG_VERSION}"
EXE_NAME="${PKG_NAME}.exe"
BIN_PATH="$ROOT_DIR/target/$TARGET/release/$EXE_NAME"
OUT_FILE="$ROOT_DIR/dist/Setup-${APP_NAME}-${APP_VERSION}.exe"

mkdir -p "$ROOT_DIR/dist"

echo "==> Compilation Rust ($TARGET)..."
cargo build --release --target "$TARGET"

echo "==> Vérification de l'exécutable :"
file "$BIN_PATH"

echo "==> Génération de l'installateur NSIS..."
makensis \
  -DAPP_NAME="$APP_NAME" \
  -DAPP_VERSION="$APP_VERSION" \
  -DEXE_NAME="$EXE_NAME" \
  -DBIN_PATH="$BIN_PATH" \
  -DOUT_FILE="$OUT_FILE" \
  "$ROOT_DIR/scripts/installer.nsi"

echo "==> Terminé !"
ls -lh "$BIN_PATH" "$OUT_FILE"
file "$OUT_FILE"
