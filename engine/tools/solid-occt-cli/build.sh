#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
BUILD_DIR="${SCRIPT_DIR}/build"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
OUT_BIN="${SOLID_OCCT_OUT:-$PROJECT_ROOT/out/bin/solid-occt-cli}"

cmake -S "${SCRIPT_DIR}" -B "${BUILD_DIR}" -DCMAKE_BUILD_TYPE=Release
cmake --build "${BUILD_DIR}" -j 8

mkdir -p "$(dirname "${OUT_BIN}")"
cp "${BUILD_DIR}/solid-occt-cli" "${OUT_BIN}"
chmod +x "${OUT_BIN}"
echo "Built and installed: ${OUT_BIN}"
