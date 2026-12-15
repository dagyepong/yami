#!/usr/bin/env bash
# Unified QA harness for agents and maintainers: runs code quality, security/unit tests, i18n/docs,
# niri + Hyprland + sway validation, offscreen layout checks, and repo cleanliness checks without
# leaving clutter or touching the live session.
# Usage:
#   tools/qa.sh                  fast full QA suite (safe anytime, never disturbs live session)
#   tools/qa.sh --visual [DIR]   also render key UI panels (niri, Hyprland, yami-agents yami/plain)
#                                and print a PNG manifest so an agent can inspect every pixel
#   tools/qa.sh --full           also run installer dry-run matrix and external module checks
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

VISUAL=0 FULL=0 VDIR=""
while (($#)); do
  case $1 in
    --visual)
      VISUAL=1
      if [[ -n ${2:-} && ${2:-} != --* ]]; then VDIR="$2"; shift; fi
      ;;
    --full) FULL=1 ;;
    -h | --help)
      sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "usage: tools/qa.sh [--visual [DIR]] [--full]" >&2; exit 2 ;;
  esac
  shift
done

fail=0
step() { printf '\e[1m── qa: %s\e[0m\n' "$1"; }
bad() { printf '\e[31m✗ %s\e[0m\n' "$1"; fail=1; }
ok() { printf '\e[32m✓ %s\e[0m\n' "$1"; }

# 1. Core check suite (clippy -D warnings, release build, versions, i18n, docs, 8-lang + Hyprland shot --fit, tests, configs)
if ((FULL)); then
  "$ROOT/tools/check.sh" || fail=1
else
  "$ROOT/tools/check.sh" --fast || fail=1
fi

# 2. Repo hygiene check: no stray backups, temp files, or executable bit on markdown/json/rust files
step "repo cleanliness"
junk="$(find "$ROOT" -maxdepth 4 \
  -not -path "$ROOT/.git/*" -not -path "$ROOT/shell/target/*" -not -path "$ROOT/dist/*" \
  \( -name '*.bak' -o -name '*.bak-*' -o -name '*.orig' -o -name '*.rej' -o -name '*.tmp' -o -name '*~' \) 2>/dev/null)"
if [[ -n $junk ]]; then
  echo "$junk"
  bad "stray backup/temp files found in workspace"
else
  ok "no stray backups or temp files"
fi

bad_exec="$(find "$ROOT" -maxdepth 3 \
  -not -path "$ROOT/.git/*" -not -path "$ROOT/shell/target/*" \
  -type f -perm /111 \( -name '*.md' -o -name '*.json' -o -name '*.rs' -o -name '*.toml' -o -name '*.kdl' \) 2>/dev/null)"
if [[ -n $bad_exec ]]; then
  echo "$bad_exec"
  bad "unexpected executable bit on non-script files"
else
  ok "file permissions clean"
fi

# 3. Optional external modules check (--full)
if ((FULL)); then
  MODS="${YAMI_MODULES_DIR:-$([[ -d $ROOT/../yami-modules ]] && printf '%s' "$ROOT/../yami-modules" || printf '%s' "$HOME/Documents/yami-modules")}"
  if [[ -d $MODS/yami-files ]]; then
    step "external modules ($MODS)"
    YAMI_MODULES_DIR="$MODS" "$ROOT/tools/check-modules.sh" || fail=1
  else
    echo "note: external modules not found at $MODS (skipped)"
  fi
fi

# 4. Visual QA pack (--visual [DIR]): render key panels across compositors and looks + manifest
if ((VISUAL)); then
  step "visual QA pack"
  BIN="$ROOT/shell/target/release/yami-shell"
  AG="$ROOT/shell/target/release/yami-agents"
  OUT="${VDIR:-${TMPDIR:-/tmp}/yami-qa-shots}"
  case "$OUT" in "" | / | "$HOME" | "$ROOT") echo "qa: refusing unsafe --visual output dir: $OUT" >&2; exit 2 ;; esac
  rm -rf -- "$OUT"
  mkdir -p "$OUT/niri" "$OUT/hyprland" "$OUT/sway" "$OUT/wlr" "$OUT/agents-yami" "$OUT/agents-plain"
  targets=(bar launcher power popup:control popup:sound popup:net settings:color settings:terminal settings:sound settings:net settings:keys settings:agents welcome:hello welcome:modules lock notif dock)
  if env -u HYPRLAND_INSTANCE_SIGNATURE -u SWAYSOCK -u I3SOCK "$BIN" shot "${targets[@]}" --defaults --fit --lang en -o "$OUT/niri" >"$TMP/vis-niri.log" 2>&1; then
    ok "rendered niri panels (${#targets[@]} targets)"
  else
    tail -15 "$TMP/vis-niri.log"
    bad "visual niri render failed"
  fi
  if env -u NIRI_SOCKET -u SWAYSOCK -u I3SOCK HYPRLAND_INSTANCE_SIGNATURE=qa "$BIN" shot bar settings:keys settings:windows settings:agents settings:screens settings:bar-ws --defaults --fit --lang en -o "$OUT/hyprland" >"$TMP/vis-hypr.log" 2>&1; then
    ok "rendered Hyprland panels"
  else
    tail -15 "$TMP/vis-hypr.log"
    bad "visual Hyprland render failed"
  fi
  if env -u NIRI_SOCKET -u HYPRLAND_INSTANCE_SIGNATURE -u I3SOCK SWAYSOCK=/tmp/sway-qa.sock "$BIN" shot bar settings:keys settings:windows settings:agents settings:screens settings:bar-ws --defaults --fit --lang en -o "$OUT/sway" >"$TMP/vis-sway.log" 2>&1; then
    ok "rendered sway panels"
  else
    tail -15 "$TMP/vis-sway.log"
    bad "visual sway render failed"
  fi
  if env -u NIRI_SOCKET -u HYPRLAND_INSTANCE_SIGNATURE -u SWAYSOCK -u I3SOCK WAYLAND_DISPLAY=wayland-qa XDG_CURRENT_DESKTOP=labwc:wlroots "$BIN" shot bar settings:keys settings:windows settings:agents settings:screens settings:bar-ws --defaults --fit --lang en -o "$OUT/wlr" >"$TMP/vis-wlr.log" 2>&1; then
    ok "rendered wlroots (other compositor) panels"
  else
    tail -15 "$TMP/vis-wlr.log"
    bad "visual wlroots render failed"
  fi
  printf '{"preset":"yami","palette":"ash"}\n' >"$TMP/yami.json"
  printf '{"preset":"plain"}\n' >"$TMP/plain.json"
  if YAMI_STYLE="$TMP/yami.json" "$AG" shot --lang en -o "$OUT/agents-yami" >"$TMP/vis-agy.log" 2>&1 \
    && YAMI_STYLE="$TMP/plain.json" "$AG" shot --lang en -o "$OUT/agents-plain" >"$TMP/vis-agp.log" 2>&1; then
    ok "rendered yami-agents (yami + plain)"
  else
    bad "visual yami-agents render failed"
  fi
  printf '\nVisual QA manifest (%s):\n' "$OUT"
  find "$OUT" -type f -name '*.png' | sort | while IFS= read -r png; do
    sz="$(stat -c %s "$png")"
    printf '  %-44s %7d B\n' "${png#"$OUT"/}" "$sz"
  done
fi

echo
if ((fail)); then
  printf '\e[31mqa: FAILED\e[0m\n'
  exit 1
fi
printf '\e[32mqa: all good\e[0m\n'
