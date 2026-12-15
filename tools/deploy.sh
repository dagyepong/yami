#!/usr/bin/env bash
# Build yami-shell and its services (yami-agents) and swap them into the running session: ~/.local/bin,
# then restart the shell (the services move over as soon as they are idle).
# Refuses while a game (Steam/Proton, gamescope, Roblox through Sober, a .exe) or any fullscreen window has focus (the restart flashes the bar and
# panels); --force skips the game/fullscreen guard.
#   --modules       also build and install the modules next to this repository (YAMI_MODULES_DIR)
#   --modules-only  only the modules, the shell keeps running
# The login screen needs root: yami-greet/install-system.sh.
# Usage: tools/deploy.sh [--force] [--modules | --modules-only]
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="$HOME/.local/bin/yami-shell"
MODS="${YAMI_MODULES_DIR:-$([[ -d $ROOT/../yami-modules ]] && printf '%s' "$ROOT/../yami-modules" || printf '%s' "$HOME/Documents/yami-modules")}"
FORCE=0 WITH_MODULES=0 ONLY_MODULES=0
for a in "$@"; do
  case $a in
    --force) FORCE=1 ;;
    --modules) WITH_MODULES=1 ;;
    --modules-only) WITH_MODULES=1 ONLY_MODULES=1 ;;
    *) echo "usage: tools/deploy.sh [--force] [--modules | --modules-only]" >&2; exit 2 ;;
  esac
done
# shellcheck source=/dev/null
[[ -f $MODS/env.sh ]] && . "$MODS/env.sh"

# a locked screen or focused game/fullscreen window: checked both before building and right before
# swapping binaries / restarting the shell (closes the TOCTOU window during cargo build)
check_busy() {
  ((ONLY_MODULES)) && return 0
  if [[ -e ${XDG_RUNTIME_DIR:-/run/user/$UID}/yami-locked ]]; then
    echo "deploy: the screen is locked, not restarting the shell" >&2
    exit 3
  fi
  ((FORCE)) && return 0
  if command -v niri >/dev/null && [[ -n ${NIRI_SOCKET:-} ]]; then
    local focus out_j tw th ow oh
    focus="$(niri msg --json focused-window 2>/dev/null || true)"
    if grep -qiE '"app_id":"(steam_app_[0-9]+|gamescope[^"]*|org\.vinegarhq\.Sober|.*\.exe)"' <<<"$focus" ||
      grep -q '"is_fullscreen":true' <<<"$focus"; then
      echo "deploy: a game / fullscreen window has focus, not restarting the shell (use --force)" >&2
      exit 3
    fi
    # niri exposes fullscreen via tile_size matching focused-output logical size
    if [[ $focus == *'"tile_size":['* ]]; then
      out_j="$(niri msg --json focused-output 2>/dev/null || true)"
      IFS=' ' read -r tw th < <(sed -nE 's/.*"tile_size":\[([0-9]+)(\.[0-9]+)?,([0-9]+)(\.[0-9]+)?\].*/\1 \3/p' <<<"$focus")
      IFS=' ' read -r ow oh < <(sed -nE 's/.*"logical":\{[^}]*"width":([0-9]+)[^}]*"height":([0-9]+).*/\1 \2/p' <<<"$out_j")
      if [[ -n ${tw:-} && -n ${ow:-} && $tw -ge $ow && $th -ge $oh && $ow -gt 0 && $oh -gt 0 ]]; then
        echo "deploy: a game / fullscreen window has focus, not restarting the shell (use --force)" >&2
        exit 3
      fi
    fi
  fi
  # the same under Hyprland: its class and fullscreen mode 2 or 3 (fullscreen; 1 = maximized)
  if [[ -n ${HYPRLAND_INSTANCE_SIGNATURE:-} ]] && command -v hyprctl >/dev/null; then
    local focus
    focus="$(hyprctl -j activewindow 2>/dev/null || true)"
    if grep -qiE '"class": *"(steam_app_[0-9]+|gamescope[^"]*|org\.vinegarhq\.Sober|[^"]*\.exe)"' <<<"$focus" ||
      grep -qE '"fullscreen": *[23]\b' <<<"$focus"; then
      echo "deploy: a game / fullscreen window has focus, not restarting the shell (use --force)" >&2
      exit 3
    fi
  fi
  # the same under sway: focused window app_id/class or fullscreen_mode > 0
  if [[ -n ${SWAYSOCK:-} ]] && command -v swaymsg >/dev/null; then
    local focus
    focus="$(swaymsg -t get_tree 2>/dev/null || true)"
    if command -v jq >/dev/null 2>&1; then
      if jq -e '.. | objects | select(.focused == true and (.pid != null or .window != null)) | ((.fullscreen_mode // 0) > 0) or ((.app_id // .window_properties.class // "") | test("^(steam_app_[0-9]+|gamescope|org\\.vinegarhq\\.Sober|.*\\.exe)$"; "i"))' <<<"$focus" >/dev/null 2>&1; then
        echo "deploy: a game / fullscreen window has focus, not restarting the shell (use --force)" >&2
        exit 3
      fi
    else
      focus="$(grep -B35 -A35 '"focused": true' <<<"$focus" || true)"
      if grep -qiE '"(app_id|class)": *"(steam_app_[0-9]+|gamescope[^"]*|org\.vinegarhq\.Sober|[^"]*\.exe)"' <<<"$focus" ||
        grep -qE '"fullscreen_mode": *[12]\b' <<<"$focus"; then
        echo "deploy: a game / fullscreen window has focus, not restarting the shell (use --force)" >&2
        exit 3
      fi
    fi
  fi
}
check_busy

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
LOCK_ORIG="" LOCK_BAK=""
restore_lock() {
  if [[ -n $LOCK_ORIG && -f $LOCK_BAK ]]; then
    mv -f "$LOCK_BAK" "$LOCK_ORIG" 2>/dev/null || true
  fi
  rm -f "$LOCK_BAK"
}
trap restore_lock EXIT INT TERM
build_mod() {
  local d="$1" patch="patch.\"https://github.com/Trendorin/yami\".yami-px.path=\"$ROOT/shell/px\""
  if [[ -f $d/Cargo.lock ]]; then
    LOCK_BAK="$(mktemp)"
    cp -p "$d/Cargo.lock" "$LOCK_BAK"
    LOCK_ORIG="$d/Cargo.lock"
  fi
  (cd "$d" && cargo build --release --config "$patch")
  if [[ -n $LOCK_ORIG ]]; then mv -f "$LOCK_BAK" "$LOCK_ORIG"; LOCK_ORIG=""; LOCK_BAK=""; fi
}

# a copy next to the target, then a rename: a running program keeps its old file, a full disk
# leaves the old binary in place instead of a cut one
put() {
  local name=$1 stage
  mkdir -p -- "$HOME/.local/bin"
  stage="$(mktemp "$HOME/.local/bin/.$name.new.XXXXXXXX")" || return 1
  if ! install -m755 -- "$ROOT/shell/target/release/$name" "$stage" || ! mv -fT -- "$stage" "$HOME/.local/bin/$name"; then
    rm -f -- "$stage"
    return 1
  fi
}
if ((WITH_MODULES)); then
  for m in yami-files yami-view yami-play yami-shot; do
    [[ -f $MODS/$m/Cargo.toml ]] || { echo "deploy: no $MODS/$m" >&2; exit 1; }
    build_mod "$MODS/$m"
    "$MODS/$m/target/release/$m" install --yes --all
  done
  # the phone: its own .desktop only (the shell starts the service; no systemd unit here)
  if [[ -f $MODS/yami-connect/Cargo.toml ]]; then
    build_mod "$MODS/yami-connect"
    # a running service is started again on the new binary (the shell starts it only when it starts itself)
    was=0
    "$HOME/.local/bin/yami-connect" quit >/dev/null 2>&1 && was=1
    "$MODS/yami-connect/target/release/yami-connect" install --yes
    if ((was)); then
      for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -x yami-connect >/dev/null || break; sleep 0.2; done
      setsid -f "$HOME/.local/bin/yami-connect" </dev/null >/dev/null 2>&1 || true
      echo "deploy: yami-connect started again"
    fi
  fi
  # a running file dialog keeps its binary until it closes; D-Bus learns about new service files
  "$HOME/.local/bin/yami-files" --portal-reload || true
  busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig >/dev/null 2>&1 || true
fi
if ((ONLY_MODULES)); then
  echo "deploy: modules installed"
  exit 0
fi
# before 2.8 screen sharing was the yami backend's: the portal frontend reads this file only at start
pc="${XDG_CONFIG_HOME:-$HOME/.config}/xdg-desktop-portal/niri-portals.conf"
old_cast=0
grep -qs 'ScreenCast=yami;' "$pc" && old_cast=1
cargo build --release --locked --workspace --manifest-path "$ROOT/shell/Cargo.toml"
# re-check right before swapping binaries and restarting: the screen could have locked or a game started during build
check_busy
# the separate setup window of the development tree is part of the shell now: `yami setup`
rm -f "$HOME/.local/bin/yami-setup"
put yami-shell
ln -sfn yami-shell "$HOME/.local/bin/yami"
# the shell's services: the binary, its portal and D-Bus files (`install --yes --all` puts both)
"$ROOT/shell/target/release/yami-agents" install --yes --all >/dev/null
# what runs now (`yami update` compares against it); a dirty tree is marked as such
# без env.sh: иначе в запись попадёт локальный адрес вместо настоящего
env -u GIT_CONFIG_COUNT -u GIT_CONFIG_KEY_0 -u GIT_CONFIG_VALUE_0 "$BIN" update stamp "$ROOT" || true
# alive = answers on its socket (not pgrep: `yami update apply` is a yami-shell process too)
# the new shell binds its socket anew: with an inode given, a ping counts only from another one
ino() { stat -c %i "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/yami-shell.sock" 2>/dev/null || echo none; }
up() {
  local i old=${1:-}
  for i in $(seq 1 80); do
    sleep 0.1
    [[ -n $old && $(ino) == "$old" ]] && continue
    "$BIN" msg ping >/dev/null 2>&1 && return 0
  done
  return 1
}
started=0
check_busy
if "$BIN" msg ping >/dev/null 2>&1; then
  # exec of the new binary in place: same process, niri's autostart loop stays
  old="$(ino)"
  "$BIN" msg restart >/dev/null 2>&1 || true
  up "$old" && started=1
fi
if ((!started)); then
  check_busy
fi
if ((!started)) && [[ -n ${NIRI_SOCKET:-} ]]; then
  sh_bin="${BIN//\'/\'\\\'\'}"
  niri msg action spawn-sh -- "until '$sh_bin'; do sleep 1; done"
  up && started=1
elif ((!started)) && [[ -n ${HYPRLAND_INSTANCE_SIGNATURE:-} ]]; then
  sh_bin="${BIN//\'/\'\\\'\'}"
  hyprctl dispatch "hl.dsp.exec_cmd(\"until '$sh_bin'; do sleep 1; done\")" | grep -qx ok || hyprctl dispatch exec "until '$sh_bin'; do sleep 1; done" >/dev/null
  up && started=1
elif ((!started)) && [[ -n ${SWAYSOCK:-} ]]; then
  sh_bin="${BIN//\'/\'\\\'\'}"
  sway_cmd="until '$sh_bin'; do sleep 1; done"
  sway_cmd="${sway_cmd//\\/\\\\}"
  sway_cmd="${sway_cmd//\"/\\\"}"
  swaymsg -q -- "exec \"$sway_cmd\"" >/dev/null
  up && started=1
fi
# after the shell: the old one held the polkit agent's place until it was replaced. A running service
# moves to the new binary as soon as no password window or screen share is open
"$HOME/.local/bin/yami-agents" --reload || true
if ((old_cast)) && ! pgrep -x obs >/dev/null; then
  systemctl --user restart xdg-desktop-portal || true
fi
# these binaries did not come from the installer: the next update must not take them for its own
rm -rf "${XDG_STATE_HOME:-$HOME/.local/state}/yami/built"
# the shell itself: yami-shell without arguments (CLI commands like `update apply` have them)
pid=""
for p in $(pgrep -u "$(id -u)" -x yami-shell 2>/dev/null || true); do
  if [[ -r /proc/$p/cmdline ]] && [[ $(tr '\0' '\n' <"/proc/$p/cmdline" 2>/dev/null | wc -l) -le 1 ]]; then
    pid=$p
    break
  fi
done
if ((started)) && [[ -n $pid ]]; then
  mem="$(awk '/^Pss:/{printf "%.1f MB PSS", $2/1024}' "/proc/$pid/smaps_rollup" 2>/dev/null || true)"
  if [[ -z $mem ]]; then
    rss="$(awk '/^VmRSS:/{print $2}' "/proc/$pid/status" 2>/dev/null || true)"
    mem="${rss:+$((rss / 1024)) MB RSS}"
  fi
  echo "deploy: yami-shell $("$BIN" --version | cut -d' ' -f2) running, pid $pid${mem:+, $mem}"
else
  echo "deploy: installed to $BIN (no Wayland session, not started)"
fi
