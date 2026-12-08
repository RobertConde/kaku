#!/bin/sh
# Reproducibility acceptance check (see DESIGN.md, "Open questions").
#
# Builds a fixture twice, from two different directories and under two different
# time zones, and fails unless the output trees are byte-identical. Prints the
# tree hash on the last line so CI can compare it across machines.
#
# usage: scripts/repro-check.sh [path-to-kaku-binary [fixture-dir]]
#   fixture-dir defaults to tests/repro (POSIX tools + zip);
#   tests/repro-real needs typst and soffice.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
bin=${1:-$here/target/release/kaku}
fixture=${2:-$here/tests/repro}
[ -x "$bin" ] || { echo "kaku binary not found: $bin (cargo build --release)" >&2; exit 2; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Same commit time everywhere, so {mtime} is the same everywhere.
export GIT_AUTHOR_DATE="1700000000 +0000" GIT_COMMITTER_DATE="1700000000 +0000"

for name in first second; do
  if [ "$name" = first ]; then zone=UTC; else zone=Asia/Tokyo; fi
  # deliberately different path lengths and names
  dir="$work/$name/nested-$name/src"
  mkdir -p "$dir"
  cp -R "$fixture/." "$dir/"
  (
    cd "$dir"
    git init -q
    git add .
    git -c user.name=repro -c user.email=repro@example.com commit -q -m fixture
  )
  TZ=$zone "$bin" build --config "$dir/kaku.yaml" --out "$work/$name/published"
done

diff -r "$work/first/published" "$work/second/published"

# One hash for the whole tree: file names and contents, in a fixed order.
(
  cd "$work/first/published"
  find . -type f | LC_ALL=C sort | while read -r f; do
    printf '%s  %s\n' "$(shasum -a 256 < "$f" | cut -d' ' -f1)" "$f"
  done
) > "$work/manifest"
cat "$work/manifest" >&2
shasum -a 256 < "$work/manifest" | cut -d' ' -f1
