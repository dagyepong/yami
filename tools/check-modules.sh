#!/usr/bin/env bash
# Every module next to this repository, the way check.sh checks the shell: no warnings, unit tests,
# i18n, every state rendered in both looks and every language, scripts parse.
# Usage: tools/check-modules.sh [yami-files …]    the modules live in YAMI_MODULES_DIR (../yami-modules)
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MODS="${YAMI_MODULES_DIR:-$([[ -d $ROOT/../yami-modules ]] && printf '%s' "$ROOT/../yami-modules" || printf '%s' "$HOME/Documents/yami-modules")}"
# shellcheck source=/dev/null
[[ -f $MODS/env.sh ]] && . "$MODS/env.sh"
TMP="$(mktemp -d)"
LOCK_ORIG=""
cleanup() {
  if [[ -n $LOCK_ORIG && -f $TMP/Cargo.lock.bak ]]; then
    mv -f "$TMP/Cargo.lock.bak" "$LOCK_ORIG" 2>/dev/null || true
  fi
  rm -rf "$TMP"
}
trap cleanup EXIT INT TERM
fail=0
bad() { printf '\e[31m  ✗ %s\e[0m\n' "$1"; fail=1; }
ok() { printf '\e[32m  ✓ %s\e[0m\n' "$1"; }
# fast linker when available (mold → lld)
if [[ -z ${CARGO_ENCODED_RUSTFLAGS:-} ]]; then
  for _ld in mold lld; do
    if command -v "ld.$_ld" >/dev/null 2>&1 || command -v "$_ld" >/dev/null 2>&1; then
      if "${CC:-cc}" "-fuse-ld=$_ld" -Wl,--version -o /dev/null >/dev/null 2>&1; then
        export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-fuse-ld=$_ld"
        break
      fi
    fi
  done
fi
[[ -z ${RUSTC_WRAPPER:-} ]] && command -v sccache >/dev/null 2>&1 && export RUSTC_WRAPPER=sccache
PX_PATCH="patch.\"https://github.com/Trendorin/yami\".yami-px.path=\"$ROOT/shell/px\""
DEV="$ROOT/shell/target/release/yami-dev"
[[ -x $DEV ]] || cargo build --release --locked -p yami-dev --manifest-path "$ROOT/shell/Cargo.toml" || exit 1
printf '{"preset":"plain"}\n' >"$TMP/plain.json"
printf '{"preset":"yami","palette":"ash"}\n' >"$TMP/yami.json"
list=("$@")
# yami-px and yami-agents are checked with the shell (tools/check.sh): they live in shell/px and shell/agents
((${#list[@]})) || list=(yami-files yami-view yami-play yami-shot yami-connect yami-greet)
for m in "${list[@]}"; do
  d="$MODS/$m"
  [[ -d $d ]] || { bad "$m: no $d"; continue; }
  printf '\e[1m── %s\e[0m\n' "$m"
  # patch yami-px to the local workspace shell/px while keeping the module's Cargo.lock clean
  LOCK_ORIG=""
  if [[ -f $d/Cargo.lock ]]; then
    cp -p "$d/Cargo.lock" "$TMP/Cargo.lock.bak"
    LOCK_ORIG="$d/Cargo.lock"
  fi
  if out="$(cd "$d" && cargo build --release --config "$PX_PATCH" --message-format short 2>&1)"; then
    if grep -q 'warning:' <<<"$out"; then
      grep 'warning:' <<<"$out" | grep -v 'generated [0-9]* warning' | head
      bad "warnings"
    else
      ok "build"
    fi
  else
    grep -E '^(error|.*: error)' <<<"$out" | head
    bad "build"
    if [[ -n $LOCK_ORIG ]]; then mv -f "$TMP/Cargo.lock.bak" "$LOCK_ORIG"; LOCK_ORIG=""; fi
    continue
  fi
  (cd "$d" && cargo test --release --config "$PX_PATCH" --quiet >"$TMP/test.log" 2>&1) && ok "tests" || { tail -20 "$TMP/test.log"; bad "tests"; }
  if [[ -n $LOCK_ORIG ]]; then mv -f "$TMP/Cargo.lock.bak" "$LOCK_ORIG"; LOCK_ORIG=""; fi
  for f in "$d"/*.sh "$d/greet-session"; do
    [[ -f $f ]] || continue
    bash -n "$f" || bad "syntax: $f"
    if command -v shellcheck >/dev/null 2>&1; then
      shellcheck -S error "$f" || bad "shellcheck: $f"
    fi
  done
  "$DEV" check-i18n "$d/src" >/dev/null && ok "i18n" || { "$DEV" check-i18n "$d/src" | head; bad "i18n"; }
  exe="$d/target/release/$m"
  # yami-connect рисует только уведомлениями: снимков у него нет, его вид — вкладка шелла
  if [[ $m != yami-connect ]]; then
    langs=(en ru pt-BR es de fr uk pl)
    s_pids=() s_tags=() s_fail=0
    for look in plain yami; do
      for lang in "${langs[@]}"; do
        YAMI_STYLE="$TMP/$look.json" "$exe" shot --fit --lang "$lang" -o "$TMP/$m-$look-$lang" >"$TMP/shot-$m-$look-$lang.log" 2>&1 &
        s_pids+=("$!")
        s_tags+=("$look,$lang")
      done
    done
    for i in "${!s_pids[@]}"; do
      if ! wait "${s_pids[$i]}"; then
        tag="${s_tags[$i]}"
        tail -5 "$TMP/shot-$m-${tag/,/-}.log"
        bad "shot: ${tag/,/, }"
        s_fail=1
      fi
    done
    ((s_fail)) || ok "renders: plain and yami, every language, every text fits"
  fi
  if [[ $m != yami-greet ]]; then
    h="$TMP/home-$m"
    mkdir -p "$h"
    box=(env -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u XDG_STATE_HOME -u YAMI_STYLE -u PREFIX HOME="$h")
    if "${box[@]}" "$exe" install </dev/null >/dev/null 2>&1 || [[ -e $h/.local/bin/$m ]]; then bad "install without a yes"; fi
    if "${box[@]}" "$exe" install --yes --all >/dev/null 2>&1 && [[ -x $h/.local/bin/$m ]] && "${box[@]}" "$exe" uninstall --yes >/dev/null 2>&1 && [[ ! -e $h/.local/bin/$m ]]; then ok "install, uninstall"; else bad "install, uninstall"; fi
  fi
done
if (($# == 0)) && [[ -f $MODS/yami-niri/yami-niri.sh ]]; then
  printf '\e[1m── %s\e[0m\n' "yami-niri"
  bash -n "$MODS/yami-niri/yami-niri.sh" && ok "syntax" || bad "syntax: yami-niri.sh"
  if command -v shellcheck >/dev/null 2>&1; then
    shellcheck -S error "$MODS/yami-niri/yami-niri.sh" && ok "shellcheck" || bad "shellcheck: yami-niri.sh"
  fi
fi
echo
if ((fail)); then
  printf '\e[31mcheck-modules: FAILED\e[0m\n'
  exit 1
fi
printf '\e[32mcheck-modules: all good\e[0m\n'
