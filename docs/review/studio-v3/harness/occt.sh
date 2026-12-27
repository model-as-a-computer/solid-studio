#!/bin/sh
# Supply dependencies only for this isolated child. Keep all arguments unchanged.
base="$(cd "$(dirname "$0")" && pwd -P)"
export DYLD_LIBRARY_PATH="$base/../../provision/libs"
exec "$base/solid-occt-cli-real" "$@"
