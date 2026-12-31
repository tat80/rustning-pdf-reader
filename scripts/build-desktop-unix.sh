#!/usr/bin/env sh
set -eu

cd "$(dirname "$0")/.."

cargo build --release -p rustning-pdf-reader-desktop
mv target/release/rustning-pdf-reader target/release/rnpdf

echo "Built target/release/rnpdf"
