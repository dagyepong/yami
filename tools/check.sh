#!/usr/bin/env bash
# One command before every commit: clippy (-D warnings), release build, crate versions, i18n
# (static + every panel rendered in all 8 languages + Hyprland mode), EN/RU docs, unit tests,
# shell syntax/shellcheck, niri + Hyprland config validation, CLI smoke tests, installer dry runs.
# Touches nothing outside the repo and a temp dir. Usage: tools/check.sh [--fast]
#   --fast  skip the installer dry run matrix
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
FAST=0
[[ ${1:-} == --fast ]] && FAST=1
fail=0
step() { printf '\e[1m── %s\e[0m\n' "$1"; }
bad() { printf '\e[31m✗ %s\e[0m\n' "$1"; fail=1; }
ok() { printf '\e[32m✓ %s\e[0m\n' "$1"; }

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

step "clippy (-D warnings)"
if cargo clippy --locked --workspace --all-targets --manifest-path "$ROOT/shell/Cargo.toml" -- -D warnings >"$TMP/clippy.log" 2>&1; then
  ok "clippy"
else
  grep -E '^(error|warning|  -->)' "$TMP/clippy.log" | head -30
  bad "clippy failed"
fi

step "build (release, warnings are errors)"
out="$(cargo build --release --locked --workspace --message-format short --manifest-path "$ROOT/shell/Cargo.toml" 2>&1)"
if [[ $? -ne 0 ]]; then
  printf '%s\n' "$out" | grep -E '^(error|.*: error)' | head -20
  bad "build failed"
elif grep -q 'warning:' <<<"$out"; then
  grep 'warning:' <<<"$out" | grep -v 'generated [0-9]* warning' | head -20
  bad "build has warnings"
else
  ok "build"
fi
BIN="$ROOT/shell/target/release/yami-shell"

step "versions"
want="$(cat "$ROOT/VERSION")"
vbad=0
for f in "$ROOT"/shell/Cargo.toml "$ROOT"/shell/*/Cargo.toml; do
  [[ -f $f ]] || continue
  # yami-px has its own version: the modules take it by the tag px-vX.Y.Z (see shell/px/Cargo.toml)
  [[ $f == */shell/px/Cargo.toml ]] && continue
  v="$(sed -n '0,/^version = "\(.*\)"/s//\1/p' "$f")"
  [[ $v == "$want" ]] || { echo "${f#"$ROOT"/}: $v, VERSION: $want"; vbad=1; }
done
((vbad)) && bad "crate versions differ from VERSION (tools/release.sh sets them)" || ok "every crate is $want"

step "i18n & offscreen renders"
DEV="$ROOT/shell/target/release/yami-dev"
"$DEV" check-i18n || bad "static i18n"
# README, CHANGELOG, docs/* and their .ru.md twins: one skeleton, links, anchors
"$DEV" check-docs && ok "docs: English and Russian in step" || bad "docs EN/RU (yami-dev check-docs)"
# every language in parallel: --fit checks layout overflow, and --lang en / pt-BR also fail on untranslated text
langs=(ru en pt-BR es de fr uk pl)
if [[ -x $BIN ]]; then
  pids=()
  for lang in "${langs[@]}"; do
    "$BIN" shot --defaults --fit --lang "$lang" -o "$TMP/$lang" >"$TMP/fit-$lang.log" 2>&1 &
    pids+=("$!")
  done
  # also verify Hyprland, sway, and wlroots (Other) UI strings & layout fit
  env -u NIRI_SOCKET -u SWAYSOCK -u I3SOCK HYPRLAND_INSTANCE_SIGNATURE=qa "$BIN" shot --defaults --fit --lang en -o "$TMP/hypr-en" >"$TMP/fit-hypr.log" 2>&1 &
  hypr_pid=$!
  env -u NIRI_SOCKET -u HYPRLAND_INSTANCE_SIGNATURE -u I3SOCK SWAYSOCK=/tmp/sway-qa.sock "$BIN" shot --defaults --fit --lang en -o "$TMP/sway-en" >"$TMP/fit-sway.log" 2>&1 &
  sway_pid=$!
  env -u NIRI_SOCKET -u HYPRLAND_INSTANCE_SIGNATURE -u SWAYSOCK -u I3SOCK WAYLAND_DISPLAY=wayland-qa XDG_CURRENT_DESKTOP=labwc:wlroots "$BIN" shot --defaults --fit --lang en -o "$TMP/wlr-en" >"$TMP/fit-wlr.log" 2>&1 &
  wlr_pid=$!
  fit=0
  for i in "${!langs[@]}"; do
    lang="${langs[$i]}"
    if ! wait "${pids[$i]}"; then
      echo "[$lang]"
      grep -E "layout:|untranslated" "$TMP/fit-$lang.log" | head -10
      fit=1
    fi
  done
  for comp_chk in "hyprland-en:$hypr_pid:$TMP/fit-hypr.log" "sway-en:$sway_pid:$TMP/fit-sway.log" "wlr-en:$wlr_pid:$TMP/fit-wlr.log"; do
    IFS=: read -r c_name c_pid c_log <<<"$comp_chk"
    if ! wait "$c_pid"; then
      echo "[$c_name]"
      grep -E "layout:|untranslated" "$c_log" | head -10
      fit=1
    fi
  done
  ((fit)) && bad "yami-shell shot --fit (untranslated text or layout overflow)" || ok "yami-shell shot --fit: all 8 languages + Hyprland/sway/wlroots UI"
else
  bad "yami-shell binary missing"
fi
# the services' windows (yami-agents): both looks, all eight languages in parallel
AG="$ROOT/shell/target/release/yami-agents"
printf '{"preset":"plain"}\n' >"$TMP/plain.json"
printf '{"preset":"yami","palette":"ash"}\n' >"$TMP/yami.json"
ag=0
if [[ -x $AG ]]; then
  ag_pids=() ag_tags=()
  for look in plain yami; do
    for lang in "${langs[@]}"; do
      YAMI_STYLE="$TMP/$look.json" "$AG" shot --lang "$lang" -o "$TMP/ag-$look-$lang" >"$TMP/ag-$look-$lang.log" 2>&1 &
      ag_pids+=("$!")
      ag_tags+=("$look-$lang")
    done
  done
  for i in "${!ag_pids[@]}"; do
    if ! wait "${ag_pids[$i]}"; then
      tail -5 "$TMP/ag-${ag_tags[$i]}.log"
      ag=1
    fi
  done
  ((ag)) && bad "yami-agents shot" || ok "yami-agents shot: plain and yami, every language"
else
  bad "yami-agents binary missing"
fi

step "unit tests"
cargo test --release --locked --workspace --quiet --manifest-path "$ROOT/shell/Cargo.toml" >"$TMP/test.log" 2>&1 && ok "cargo test" || { tail -20 "$TMP/test.log"; bad "cargo test"; }
# a package manager's build (Nix, distro packages): the updater is off (docs/PACKAGING.md)
cargo test --release --locked -p yami-shell --features package-managed --quiet --manifest-path "$ROOT/shell/Cargo.toml" package_manager_owns_updates >"$TMP/managed.log" 2>&1 && ok "cargo test (package-managed)" || { tail -20 "$TMP/managed.log"; bad "cargo test --features package-managed"; }

step "scripts"
shopt -s nullglob
scripts=("$ROOT"/install.sh "$ROOT"/installer/*.sh "$ROOT"/installer/lang/*.sh "$ROOT"/tools/*.sh "$ROOT"/tools/release-test/*.sh "$ROOT"/packaging/*.sh)
shopt -u nullglob
for f in "${scripts[@]}"; do
  bash -n "$f" || bad "syntax: ${f#"$ROOT"/}"
done
if command -v shellcheck >/dev/null; then
  shellcheck -S error -x "${scripts[@]}" || bad "shellcheck"
  ok "scripts parsed + shellcheck"
else
  ok "scripts parsed (shellcheck not installed)"
fi

# checks of a local checkout that are not part of the repository
if [[ -x $ROOT/tools/check.local.sh ]]; then
  step "local"
  "$ROOT/tools/check.local.sh" || bad "tools/check.local.sh"
fi

step "compositor configs & CLI smoke"
box_base=(env -u DBUS_SESSION_BUS_ADDRESS -u NIRI_CONFIG -u HYPRLAND_INSTANCE_SIGNATURE -u SWAYSOCK XDG_CONFIG_HOME= XDG_STATE_HOME= XDG_CACHE_HOME= XDG_DATA_HOME= NIRI_SOCKET= WAYLAND_DISPLAY=)
# CLI smoke checks in a clean home
ch="$TMP/cli-home"
mkdir -p "$ch"
if "${box_base[@]}" HOME="$ch" XDG_RUNTIME_DIR="$ch" "$BIN" --version >/dev/null \
  && "${box_base[@]}" HOME="$ch" XDG_RUNTIME_DIR="$ch" "$BIN" help >/dev/null \
  && "${box_base[@]}" HOME="$ch" XDG_RUNTIME_DIR="$ch" "$BIN" config check >/dev/null \
  && "${box_base[@]}" HOME="$ch" XDG_RUNTIME_DIR="$ch" "$BIN" config kdl >/dev/null \
  && "${box_base[@]}" HOME="$ch" XDG_RUNTIME_DIR="$ch" "$BIN" binds print >/dev/null; then
  ok "CLI smoke (version, help, config check/kdl, binds print)"
else
  bad "CLI smoke tests failed"
fi

# niri config validation
if command -v niri >/dev/null; then
  h="$TMP/niri-home"
  box=("${box_base[@]}" HOME="$h" XDG_RUNTIME_DIR="$h")
  mkdir -p "$h"
  if "${box[@]}" "$BIN" niri connect >/dev/null && "${box[@]}" "$BIN" niri write && "${box[@]}" niri validate -c "$h/.config/niri/config.kdl" >/dev/null 2>&1; then
    ok "niri: starting config validates"
  else
    bad "niri validate: the starting config"
  fi
  printf '// mine\ninput {\n}\nbinds {\n    Mod+Space { spawn "true"; }\n}\n' >"$h/.config/niri/config.kdl"
  if "${box[@]}" "$BIN" niri connect >/dev/null && grep -q "yami/niri/yami.kdl" "$h/.config/niri/config.kdl" && "${box[@]}" niri validate -c "$h/.config/niri/config.kdl" >/dev/null 2>&1; then
    ok "niri: user config with yami include validates"
  else
    bad "niri validate: a config of one's own with yami's line"
  fi
else
  echo "niri not installed, skipped"
fi

# Hyprland config generation & Lua syntax validation
hh="$TMP/hypr-home"
mkdir -p "$hh/.config/hypr"
printf -- '-- user hyprland.lua\n' >"$hh/.config/hypr/hyprland.lua"
hbox=("${box_base[@]}" HOME="$hh" XDG_RUNTIME_DIR="$hh")
if "${hbox[@]}" "$BIN" hypr connect >/dev/null \
  && "${hbox[@]}" "$BIN" hypr write >/dev/null \
  && grep -q 'yami/hypr/yami.lua' "$hh/.config/hypr/hyprland.lua" \
  && [[ -s $hh/.config/yami/hypr/yami.lua && -s $hh/.config/yami/hypr/binds.lua && -s $hh/.config/yami/hypr/rules.lua && -s $hh/.config/yami/hypr/yami.conf ]]; then
  lua_ok=1
  if command -v luac >/dev/null 2>&1; then
    for lf in "$hh/.config/yami/hypr"/*.lua; do
      luac -p "$lf" || { bad "luac syntax: ${lf##*/}"; lua_ok=0; }
    done
  fi
  ((lua_ok)) && ok "Hyprland: connect + Lua & legacy configs valid"
else
  bad "Hyprland: hypr connect / hypr write failed"
fi

if ((!FAST)); then
  step "installer dry run (throwaway HOME)"
  mkdir -p "$TMP/home"
  dry_run() {
    local label="$1" wm="${2:-niri}"; shift 2
    if env -u DBUS_SESSION_BUS_ADDRESS HOME="$TMP/home" NIRI_SOCKET='' HYPRLAND_INSTANCE_SIGNATURE='' SWAYSOCK='' \
      XDG_CONFIG_HOME='' XDG_CACHE_HOME='' XDG_STATE_HOME='' XDG_DATA_HOME='' YAMI_WM="$wm" \
      timeout 60 "$ROOT/install.sh" --yes --dry-run --no-anim --lang en "$@" >"$TMP/dry.log" 2>&1; then
      ok "install.sh --dry-run $label"
    else
      tail -20 "$TMP/dry.log"
      bad "install.sh --dry-run $label"
    fi
  }
  dry_run "--no-sudo (niri)" niri --no-sudo
  dry_run "default (niri)" niri
  dry_run "--update (niri)" niri --update
  dry_run "--full (niri)" niri --full
  dry_run "--apply files shot connect" niri --apply "files shot connect"
  dry_run "--lang pt-BR --no-sudo" niri --lang pt-BR --no-sudo
  dry_run "--lang de --full" niri --lang de --full
  dry_run "Hyprland (--no-sudo)" hyprland --no-sudo
  dry_run "sway (--no-sudo)" sway --no-sudo
fi

echo
if ((fail)); then
  printf '\e[31mcheck: FAILED\e[0m\n'
  exit 1
fi
printf '\e[32mcheck: all good\e[0m\n'
