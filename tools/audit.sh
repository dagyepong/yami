#!/usr/bin/env bash
# Known vulnerabilities in the crates yami builds with: `cargo audit` (the RustSec advisory database)
# over the lock file of this workspace (the shell, yami-px, yami-agents, yami-dev) and of every module
# checkout next to it (../yami-modules/yami-*, or YAMI_MODULES_DIR). Needs the network for the database
# and cargo-audit itself (`cargo install cargo-audit --locked`); changes nothing.
# Usage: tools/audit.sh [--deny-warnings]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MODS="${YAMI_MODULES_DIR:-$([[ -d $ROOT/../yami-modules ]] && printf '%s' "$ROOT/../yami-modules" || printf '%s' "$HOME/Documents/yami-modules")}"
ARGS=()
[[ ${1:-} == --deny-warnings ]] && ARGS+=(--deny warnings)
if ! cargo audit --version >/dev/null 2>&1; then
  echo "audit: cargo-audit is missing: cargo install cargo-audit --locked" >&2
  exit 2
fi
locks=("$ROOT/shell/Cargo.lock")
for d in "$MODS"/yami-*/; do
  d=${d%/}
  n=${d##*/}
  # старые копии того, что теперь живёт в shell/ (px, agents), и брошенный каталог магазина — не модули
  [[ $n == yami-px || $n == yami-agents || $n == yami-store ]] && continue
  [[ -f $d/Cargo.lock ]] && locks+=("$d/Cargo.lock")
done
bad=0
for l in "${locks[@]}"; do
  printf '\n── %s\n' "${l#"$ROOT/"}"
  cargo audit --file "$l" "${ARGS[@]}" || bad=1
done
if ((bad)); then
  printf '\naudit: advisories above: update the crate (cargo update -p NAME in that tree), then tools/check.sh\n' >&2
  exit 1
fi
printf '\naudit: no known vulnerabilities in %d lock files\n' "${#locks[@]}"
