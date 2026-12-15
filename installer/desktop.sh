# The steps that put the desktop into the home folder: the fonts, niri's config, the palette and what is
# made from it (only the programs chosen to restyle, restyle.sh), the app theme, then the install
# record, the counter and the shell restarted in place. One root step: the system services the
# desktop needs (bluetooth, power profiles, NetworkManager when nothing else runs the network).
# shellcheck shell=bash

plan_services() {
  on core && ((SUDO)) && add "$(t "службы: bluetooth, профили питания, сеть" "services: bluetooth, power profiles, network" "serviços: bluetooth, perfis de energia e rede")" do_services
  return 0
}
# the home folder: a first install writes the settings it was given, an update only regenerates
plan_desktop() {
  if ((UPDATE || REPAIR)); then
    add "$(t "шрифты" "fonts" "fontes")" do_fonts
    add "$(t "{}: конфиг" "{}: config" "{}: configuração" "$(wm_name)")" do_niri_config
    add "$(t "палитра: всё, что из неё выводится" "palette: everything derived from it" "paleta: tudo deriva dela")" do_refresh
    return 0
  fi
  add "$(t "шрифты: Tiny5, DotGothic16, Terminess" "fonts: Tiny5, DotGothic16, Terminess" "fontes: Tiny5, DotGothic16 e Terminess")" do_fonts
  add "$(t "{}: конфиг" "{}: config" "{}: configuração" "$(wm_name)")" do_niri_config
  add "$(t "палитра «{}»: шелл, обои и выбранные программы" "palette «{}»: the shell, wallpaper and the chosen programs" "paleta «{}»: o shell, o papel de parede e os programas escolhidos" "$(pal_name "$pal")")" do_dotfiles
  on look && add "$(t "тема программ: Qt, KDE, GTK" "app theme: Qt, KDE, GTK" "tema dos aplicativos: Qt, KDE e GTK")" do_look
  return 0
}
# the first-run setup chose what to restyle: do_refresh writes it into the settings and repaints
plan_apply_look() {
  add "$(t "шрифты" "fonts" "fontes")" do_fonts
  add "$(t "палитра: всё, что из неё выводится" "palette: everything derived from it" "paleta: tudo deriva dela")" do_refresh
  on look && add "$(t "тема программ: Qt, KDE, GTK" "app theme: Qt, KDE, GTK" "tema dos aplicativos: Qt, KDE e GTK")" do_look
  return 0
}

# last: what was installed, what the chosen components still miss (an update has no sudo: the
# shell offers one command for it), the counter, the running shell restarted
plan_record() {
  add "$(t "запись об установке (для yami update)" "install record (for yami update)" "registro de instalação (para yami update)")" do_stamp
  add "$(t "каких пакетов ещё не хватает" "packages still missing" "pacotes ainda ausentes")" do_need_pkgs
  count_wanted && add "$(t "счётчик установок (один анонимный запрос; --no-count — без него)" "install counter (one anonymous request; --no-count skips it)" "contador de instalações (uma requisição anônima; --no-count desativa)")" do_count
  ((RUNNING_WM && !APPLY)) && add "$(t "перезапуск шелла" "restart the shell" "reiniciar o shell")" do_restart_shell
  return 0
}

# ── fonts ───────────────────────────────────────────────────────────────────
do_fonts() {
  local dir="${XDG_DATA_HOME:-$HOME/.local/share}/fonts/yami"
  install -Dm644 -t "$dir" "$ROOT"/fonts/*.ttf "$ROOT"/fonts/OFL-*.txt || return 1
  # Monocraft is 31 MB, the terminal's default font: --no-monocraft leaves it out (a marker keeps
  # updates from bringing it back), recolor then picks Terminess
  local mono="$dir/Monocraft-nerd-fonts-patched.ttc" skip="$STATE/no-monocraft"
  if [[ $MONO == 0 ]]; then mkdir -p "$STATE" && : >"$skip"; elif [[ $MONO == 1 ]]; then rm -f -- "$skip"; fi
  if ! t_on kitty && [[ $MONO != 1 ]]; then
    echo "Monocraft: kitty is not restyled, not downloaded"
  elif [[ -e $skip ]]; then
    rm -f -- "$mono"
    echo "Monocraft skipped (--no-monocraft): the terminal uses Terminess; --monocraft brings it back"
  elif [[ ! -s $mono ]]; then
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 -o "$CACHE/monocraft.ttc" "$MONOCRAFT_URL" &&
      echo "$MONOCRAFT_SHA256  $CACHE/monocraft.ttc" | sha256sum -c - >/dev/null 2>&1 &&
      install -m644 "$CACHE/monocraft.ttc" "$mono" ||
      echo "Monocraft download failed or did not match its checksum, kitty falls back to Terminess"
    rm -f "$CACHE/monocraft.ttc"
  fi
  # crisp text in GTK and Qt apps (greyscale smoothing, pixel fonts at their own sizes): with them only
  if t_any gtk qt; then
    install -Dm644 "$ROOT/config/fontconfig/50-yami-pixel.conf" "$CFG/fontconfig/conf.d/50-yami-pixel.conf"
  else
    rm -f -- "$CFG/fontconfig/conf.d/50-yami-pixel.conf"
  fi
  fc-cache -f "$dir"
}

# ── niri config ─────────────────────────────────────────────────────────────
# niri's config stays the person's: yami's part lives in ~/.config/yami/niri and comes in through one
# include line at the top of config.kdl (everything below it wins). No config yet, or niri's own
# starting one: yami's starting config instead, the old file kept next to it. niri validates the
# result, and a config it rejects is put back as it was (niricfg.rs)
do_niri_config() {
  local how=(); ((UPDATE || REPAIR)) && how=(--unless-off)
  # ~/.local/bin в PATH пользовательских служб systemd (порталы, D-Bus-активация) — под любым композитором
  if ((SYSTEMD)); then
    mkdir -p "$CFG/environment.d"
    printf '# YAMI: the shell lives in ~/.local/bin\nPATH=${HOME}/.local/bin:${PATH}\n' >"$CFG/environment.d/60-yami-path.conf"
  fi
  # Hyprland: the same, one line at the top of hyprland.lua (hyprcfg.rs); Hyprland finds ~/.local/bin itself
  # (yami.lua puts it into its PATH)
  if [[ $WM == hyprland ]]; then
    "$BIN/yami-shell" hypr connect "${how[@]}" || return 1
    ((SYSTEMD)) && systemctl --user daemon-reload 2>/dev/null
    return 0
  fi
  if [[ $WM == sway ]]; then
    ((SYSTEMD)) && systemctl --user daemon-reload 2>/dev/null
    return 0
  fi
  "$BIN/yami-shell" niri connect "${how[@]}" || return 1
  # niri spawns `yami-shell` by name: make ~/.local/bin visible to the systemd session.
  # environment.d alone is not enough: niri-session imports the login shell's PATH over it (bash on
  # Arch has no ~/.local/bin, fish on CachyOS adds it), so niri.service puts it back right before niri
  # starts; the manager's environment changed in ExecStartPre is what ExecStart gets
  if ((SYSTEMD)); then
    mkdir -p "$CFG/systemd/user/niri.service.d"
    printf '%s\n' "# yami: ~/.local/bin in niri's PATH even when niri-session imported a PATH without it" "[Service]" \
      "ExecStartPre=/bin/sh -c 'case \":\$PATH:\" in *\":\$HOME/.local/bin:\"*) ;; *) systemctl --user set-environment PATH=\"\$HOME/.local/bin:\$PATH\";; esac'" \
      >"$CFG/systemd/user/niri.service.d/60-yami-path.conf"
    systemctl --user daemon-reload 2>/dev/null
  fi
}

do_dotfiles() {
  mkdir -p "$STATE" "$HOME/Pictures/Screenshots"
  # shell settings: palette, language and, when chosen, the panel look
  local lk=""
  ((LOOK_SET)) && lk="${LOOK_GLASS[$look]} ${LOOK_LIFT[$look]} ${LOOK_INNER[$look]} ${LOOK_DIM[$look]}"
  local fe="" th=""
  ((FETCH_SET)) && fe="${FETCH_ID[$fetch]}"
  ((THEME_SET)) && th="${THEME_ID[$theme]}"
  "$BIN/yami-shell" config seed palette="${PAL_ID[$pal]}" accent= lang="$L" \
    fontUi="$([[ ${FONT_ID[$font]} == pixel ]] || echo sans)" ${fe:+fetchFull="$([[ $fe == full ]] && echo true || echo false)"} \
    ${th:+light="$([[ $th == light ]] && echo true || echo false)"} ${lk:+look="$lk"} || return 1
  # what to restyle (themeApps, the cursor): recolor below and every later run keep to it
  restyle_json || return 1
  # capture original Qt/GTK configs and gsettings BEFORE the first recolor touches them
  local _keep
  for _keep in "$CFG/kdeglobals" "$CFG/qt6ct/qt6ct.conf" "$CFG/gtk-3.0/settings.ini" "$CFG/gtk-4.0/settings.ini"; do
    [[ -e $_keep && ! -e "$_keep.bak-yami" ]] && cp -a -- "$_keep" "$_keep.bak-yami" 2>/dev/null || true
  done
  "$BIN/yami-shell" recolor --save-gsettings >/dev/null 2>&1 || true
  # wallpaper, niri borders and what is chosen to restyle (kitty, fastfetch, GTK, Qt, the cursor…)
  local lt=()
  ((theme == 1)) && lt=(--light)
  "$BIN/yami-shell" recolor --accent "#${PAL_HEX[$pal]}" "${lt[@]}"
  # Use the same ownership check and include handling as the settings page.
  t_on kitty && "$BIN/yami-shell" recolor --kitty
  # a weak or virtual machine (old laptop, VM, no GPU acceleration) starts in lite mode: no blur,
  # no animations; settings → look turns it off. A file that already says `lite` is left alone
  "$BIN/yami-shell" config lite-auto
  # yami's part of niri or Hyprland (keys, window rules, its look), before the first login; the shell keeps it current
  if [[ $WM == hyprland ]]; then
    "$BIN/yami-shell" hypr write || return 1
  elif [[ $WM == niri ]]; then
    "$BIN/yami-shell" niri write || return 1
  fi
}

# the first Qt/GTK setup, only for the ones chosen to restyle
do_look() { YAMI_RESTYLE="$(t_list)" YAMI_BIN="$BIN/yami-shell" "$ROOT/tools/apply-theme.sh"; }

# update: everything generated from the palette again (new recolor outputs), settings untouched
do_refresh() {
  # an older settings file (appThemes) gets themeApps; a --restyle flag lands here too
  restyle_json || return 1
  "$BIN/yami-shell" recolor || return 1
  t_on kitty && "$BIN/yami-shell" recolor --kitty
  if [[ $WM == hyprland ]]; then
    "$BIN/yami-shell" hypr write || return 1
  elif [[ $WM == niri ]]; then
    "$BIN/yami-shell" niri write || return 1
  fi
}

# the install counter: one GET of a one-line file at a fixed address, once per machine, only after a
# finished install. GitHub counts downloads of release files; the request says nothing about the machine
# (no id, no version, a fixed User-Agent) and the answer is thrown away. It runs in the background and
# can neither delay nor fail anything. --no-count, YAMI_NO_COUNT=1, DO_NOT_TRACK=1 or CI: no request at all
COUNT_URL="${YAMI_COUNT_URL:-https://github.com/Trendorin/yami/releases/download/installs/yami-installs.txt}"
count_wanted() { ((COUNT && !DRY)) && [[ -z ${YAMI_NO_COUNT:-} && -z ${DO_NOT_TRACK:-} && -z ${CI:-} && ! -e $STATE/counted ]] && command -v curl >/dev/null; }
do_count() {
  count_wanted || return 99
  local mark="$STATE/counted"
  mkdir -p "$STATE"
  ( curl -fsSL --proto '=https' --proto-redir '=https' -A yami --connect-timeout 4 --max-time 8 -o /dev/null "$COUNT_URL" && : >"$mark" ) >/dev/null 2>&1 &
  return 0
}
# what is installed and from where: `yami update` compares against it
do_stamp() {
  local c="" i
  # the choice, not what this run could do: an update without sudo skips root components, the
  # choice itself stays (a component added in this version comes in at its default)
  for i in "${!C_ID[@]}"; do ((C_WANT[i])) && c+="${C_ID[$i]} "; done
  "$BIN/yami-shell" update stamp "$ROOT" --components "${c% }" || return 1
  printf '%s\n' "${C_ID[*]}" >"$KNOWN_F"
  # откуда ставить модули потом (первая настройка); первый вход откроет её
  printf '%s\n' "$ROOT" >"$STATE/source"
  ((UPDATE || APPLY || FULL || REPAIR)) || : >"$STATE/first-run"
}

# services the desktop needs; NetworkManager only when nothing else manages the network
do_services() {
  ((SYSTEMD)) || return 99
  local u
  for u in bluetooth power-profiles-daemon; do
    systemctl list-unit-files "$u.service" >/dev/null 2>&1 && $SU systemctl enable --now "$u.service" 2>/dev/null
  done
  if systemctl list-unit-files NetworkManager.service >/dev/null 2>&1 && ! systemctl is-enabled -q NetworkManager 2>/dev/null; then
    if systemctl is-active -q systemd-networkd || systemctl is-active -q connman || systemctl is-active -q netctl 2>/dev/null; then
      echo "another network manager is active: NetworkManager left disabled"
    else
      $SU systemctl enable --now NetworkManager.service
    fi
  fi
  return 0
}

# the compositor yami joins, for people
wm_name() {
  case ${WM:-niri} in
    hyprland) echo Hyprland ;;
    sway) echo sway ;;
    *) echo niri ;;
  esac
}
# a game or any fullscreen window in focus: the restart would flash panels over it
game_focused() {
  local f out_j tw th ow oh
  if ((RUNNING_HYPR)); then
    f="$(hyprctl -j activewindow 2>/dev/null)" || return 1
    grep -qiE '"class": *"(steam_app_[0-9]+|gamescope[^"]*|org\.vinegarhq\.Sober|[^"]*\.exe)"' <<<"$f" || grep -qE '"fullscreen": *[23]\b' <<<"$f"
    return
  fi
  if ((RUNNING_SWAY)); then
    f="$(swaymsg -t get_tree 2>/dev/null)" || return 1
    if command -v jq >/dev/null 2>&1; then
      jq -e '.. | objects | select(.focused == true and (.pid != null or .window != null)) | ((.fullscreen_mode // 0) > 0) or ((.app_id // .window_properties.class // "") | test("^(steam_app_[0-9]+|gamescope|org\\.vinegarhq\\.Sober|.*\\.exe)$"; "i"))' <<<"$f" >/dev/null 2>&1
    else
      f="$(grep -B35 -A35 '"focused": true' <<<"$f" || true)"
      grep -qiE '"(app_id|class)": *"(steam_app_[0-9]+|gamescope[^"]*|org\.vinegarhq\.Sober|[^"]*\.exe)"' <<<"$f" || grep -qE '"fullscreen_mode": *[12]\b' <<<"$f"
    fi
    return
  fi
  f="$(niri msg --json focused-window 2>/dev/null)" || return 1
  if grep -qiE '"app_id":"(steam_app_[0-9]+|gamescope[^"]*|org\.vinegarhq\.Sober|[^"]*\.exe)"' <<<"$f" || grep -q '"is_fullscreen":true' <<<"$f"; then
    return 0
  fi
  if [[ $f == *'"tile_size":['* ]]; then
    out_j="$(niri msg --json focused-output 2>/dev/null || true)"
    IFS=' ' read -r tw th < <(sed -nE 's/.*"tile_size":\[([0-9]+)(\.[0-9]+)?,([0-9]+)(\.[0-9]+)?\].*/\1 \3/p' <<<"$f")
    IFS=' ' read -r ow oh < <(sed -nE 's/.*"logical":\{[^}]*"width":([0-9]+)[^}]*"height":([0-9]+).*/\1 \2/p' <<<"$out_j")
    [[ -n ${tw:-} && -n ${ow:-} && $tw -ge $ow && $th -ge $oh && $ow -gt 0 && $oh -gt 0 ]] && return 0
  fi
  return 1
}
# run a command line by the compositor (not as the installer's child); Hyprland ≥ 0.55 takes a Lua
# expression, older ones `exec`
wm_spawn() {
  if ((RUNNING_HYPR)); then
    local q="${1//\\/\\\\}"
    q="${q//\"/\\\"}"
    hyprctl dispatch "hl.dsp.exec_cmd(\"$q\")" 2>/dev/null | grep -qx ok || hyprctl dispatch exec "$1" >/dev/null
    return
  fi
  if ((RUNNING_SWAY)); then
    local q="${1//\\/\\\\}"
    q="${q//\"/\\\"}"
    swaymsg -q -- "exec \"$q\"" >/dev/null
    return
  fi
  niri msg action spawn-sh -- "$1" >/dev/null
}
do_restart_shell() {
  if game_focused; then
    echo "a game has focus: the shell restarts at the next login (or: yami restart)"
    return 99
  fi
  # under a locked screen the restart takes the lock away for a moment: Hyprland (without
  # misc:allow_session_lock_restore) then keeps a «lockscreen app died» screen up until a tty fixes it
  if [[ -f ${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/yami-locked ]]; then
    echo "the screen is locked: the shell restarts at the next login (or: yami restart)"
    return 99
  fi
  local me_uid
  me_uid="$(id -u)"
  pkill -u "$me_uid" -x qs 2>/dev/null
  # the shell is the polkit agent now: a running Qt/GTK agent would keep the session's slot
  pkill -u "$me_uid" -x polkit-kde-auth 2>/dev/null
  pkill -u "$me_uid" -x polkit-gnome-au 2>/dev/null
  # alive = answers on its socket. Not pgrep: `yami update apply` runs as a process named
  # yami-shell too, and the shell would look alive while it is already gone
  if "$BIN/yami-shell" msg ping >/dev/null 2>&1; then
    # exec of the new binary in place: same process, niri's autostart loop stays; the new one
    # binds its socket anew, so wait for another inode before trusting a ping
    local ino
    ino="$(shell_sock_ino)"
    "$BIN/yami-shell" msg restart >/dev/null 2>&1
    shell_up "$ino" && return 0
  fi
  # no shell, or it did not come back: start one by the compositor (a second copy exits by itself).
  # The path goes into a line `sh` reads: quoted, so a home folder with a space or a quote still works
  local sh_bin="${BIN//\'/\'\\\'\'}"
  wm_spawn "until '$sh_bin/yami-shell'; do sleep 1; done" || return 1
  shell_up || { echo "the shell did not start: run yami run in a terminal to see why"; return 1; }
}
shell_sock_ino() { stat -c %i "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/yami-shell.sock" 2>/dev/null || echo none; }
# the shell answers on its socket within ~8 s (with an inode: a socket other than that one)
shell_up() {
  local i old=${1:-}
  for i in $(seq 1 80); do
    sleep 0.1
    [[ -n $old && $(shell_sock_ino) == "$old" ]] && continue
    "$BIN/yami-shell" msg ping >/dev/null 2>&1 && return 0
  done
  return 1
}
