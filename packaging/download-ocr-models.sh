#!/bin/bash
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
MODELS="$ROOT/packaging/models"
mkdir -p "$MODELS"

download() {
  local name=$1
  local expected=$2
  local url="https://ocrs-models.s3-accelerate.amazonaws.com/$name"
  local target="$MODELS/$name"

  if [ -f "$target" ] && echo "$expected  $target" | sha256sum -c - >/dev/null 2>&1; then
    return
  fi

  local temporary="$target.download"
  curl -fsSL --retry 3 "$url" -o "$temporary"
  echo "$expected  $temporary" | sha256sum -c - >/dev/null
  mv "$temporary" "$target"
}

download text-detection.onnx a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe
download text-recognition.onnx 86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5
