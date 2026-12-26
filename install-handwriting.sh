#!/bin/bash
# Install an independent local CPU runtime from installed packages and supplied
# TrOCR-small-handwritten ONNX files. No accounts, requests or user datasets.
set -eu
umask 077
base=${2:-"$HOME/Library/Application Support/Koala"}
test "$#" -ge 1 || { echo 'Supply the directory containing tokenizer.json and onnx/.' >&2; exit 1; }
source_dir=$(cd "$1" && pwd -P)
test ! -L "$base" || exit 1
mkdir -p "$base"
test ! -e "$base/handwriting-v1" && test ! -L "$base/handwriting-v1" || { echo 'Handwriting is already installed.' >&2; exit 1; }
root=$(mktemp -d "$base/.reader.XXXXXXXX")
mkdir "$root/onnx"
for file in tokenizer.json onnx/encoder_model_quantized.onnx onnx/decoder_model_quantized.onnx; do
  test -f "$source_dir/$file" && test ! -L "$source_dir/$file" || exit 1
  cp "$source_dir/$file" "$root/$file"
done
uv venv --offline --no-python-downloads --python 3.13 "$root/env"
packages=lib/python3.13/site-packages
for package in numpy PIL onnxruntime flatbuffers packaging google; do
  from="$source_dir/env/$packages/$package"
  test -d "$from" && test ! -L "$from" && test -z "$(find "$from" -type l -print -quit)" || exit 1
  /usr/bin/rsync -a --exclude=__pycache__ --exclude='*.pyc' "$from/" "$root/env/$packages/$package/"
done
"$root/env/bin/python" -I -B -c 'import numpy, PIL, onnxruntime'
mv -n "$root" "$base/handwriting-v1"
