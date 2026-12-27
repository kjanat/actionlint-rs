set -eu
cd "$(dirname "$0")/../.."
d=.review-artifacts/symbols
export RUSTUP_TOOLCHAIN=nightly-2026-12-08
cargo build --locked --offline -p actionlint-semantic --message-format=json >"${d}/build.jsonl"
paths=$(
	python3 - "${d}/build.jsonl" <<'PY'
import sys,json,os
paths=set()
for data in map(json.loads,open(sys.argv[1])):
 if data.get("reason")!="compiler-artifact":continue
 for f in data['filenames']:
  if f.endswith(('.rlib','.so')):paths.add(os.path.dirname(f))
  if f.endswith(('.rlib','.rmeta')) and data["target"]["name"]=="actionlint_semantic":print('--extern actionlint_semantic='+f)
for f in paths:print('-L dependency='+f)
PY
)
rustc --edition 2024 "${d}/dump.rs" $paths -o target/symbol-dump
target/symbol-dump <"${d}/cases.txt" | tee "${d}/output.txt"
