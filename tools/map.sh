#!/usr/bin/env bash
# The repo in one screen: every source file with its header line and size. Cheaper than opening
# files to find where something lives. Usage: tools/map.sh [substring]
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 1
shopt -s nullglob
files=(
  shell/src/*.rs
  shell/px/src/*.rs
  shell/agents/src/*.rs
  shell/dev/src/*.rs
  install.sh
  installer/*.sh
  tools/*.sh
  tools/*.rs
  tools/release-test/*.sh
  packaging/stage.sh
  nix/*.nix
)
q="${1:-}"
for f in "${files[@]}"; do
  # the first comment or docstring line, without the comment marker
  h="$(grep -m1 -vE '^(#!|\s*$)' "$f" | sed -E 's@^\s*(//+|#+|"""|/\*+)\s*@@; s@"""\s*$@@')"
  if [[ -n $q && ${f,,} != *"${q,,}"* && ${h,,} != *"${q,,}"* ]]; then
    continue
  fi
  printf '%-34s %5s  %s\n' "$f" "$(wc -l <"$f")" "$h"
done
