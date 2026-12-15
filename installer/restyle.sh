# What yami restyles in other programs: GTK, Qt and KDE, the cursor, kitty, fastfetch, btop, Firefox,
# MangoHud, foot, cava, starship. The choice lives in the shell's settings (themeApps, cursor), so an
# update, a palette change and recolor all keep to it; settings → color → apps changes it later. Off
# means yami leaves that program's files alone (kitty: the include line it added goes). Flags:
# --restyle LIST|all|none, --shell-only. The Qt/GTK theme packages (component look) follow GTK or Qt.
# shellcheck shell=bash

T_ID=(gtk qt cursor kitty fastfetch btop firefox mangohud foot cava starship)
# up to 2.6 the key was appThemes: foot, cava and starship on top of the rest, always restyled
T_OPTIN_OLD="foot cava starship"

t_idx() { local i; for i in "${!T_ID[@]}"; do [[ ${T_ID[$i]} == "$1" ]] && { echo "$i"; return 0; }; done; return 1; }
t_on() { local i; i="$(t_idx "$1")" || return 1; ((T_ON[i])); }
t_all() { local i; for i in "${!T_ID[@]}"; do T_ON[i]=$1; done; }
# themeApps for the settings: the chosen ids without cursor (that one is the `cursor` key)
t_list() { local i o=(); for i in "${!T_ID[@]}"; do ((T_ON[i])) && [[ ${T_ID[$i]} != cursor ]] && o+=("${T_ID[$i]}"); done; printf '%s' "${o[*]}"; }
t_any() { local i; for i; do t_on "$i" && return 0; done; return 1; }

restyle_init() {
  t_all 1
  local cur id
  if [[ -f $SET_JSON ]]; then
    # a second run or an update: what the settings already say
    cur="$(restyle_saved)"
    if [[ -n $cur ]]; then
      t_all 0
      for id in $cur; do t_idx "$id" >/dev/null && T_ON[$(t_idx "$id")]=1; done
    fi
  fi
  ((SHELL_ONLY)) && t_all 0
  case ${RESTYLE:-} in
    "") ;;
    all) t_all 1 ;;
    none) t_all 0 ;;
    *)
      t_all 0
      for id in ${RESTYLE//,/ }; do
        t_idx "$id" >/dev/null || { echo "--restyle: all, none or a list of: ${T_ID[*]}" >&2; exit 2; }
        T_ON[$(t_idx "$id")]=1
      done ;;
  esac
  look_sync
}
# the list the settings keep: themeApps, or the older appThemes (its three on top of the rest), or
# everything; the cursor comes from its own key
restyle_saved() {
  local list="" id legacy=0
  if list="$(json_field "$SET_JSON" themeApps)"; then :
  elif list="$(json_field "$SET_JSON" appThemes)"; then legacy=1
  else list="${T_ID[*]}"; fi
  list=" ${list//$'\n'/ } "
  local out=() c
  c="$(json_field "$SET_JSON" cursor)" || c=yami
  for id in "${T_ID[@]}"; do
    if [[ $id == cursor ]]; then
      [[ $c != system ]] && out+=("$id")
    elif ((legacy)) && [[ " $T_OPTIN_OLD " != *" $id "* ]]; then
      out+=("$id")
    elif [[ $list == *" $id "* ]]; then
      out+=("$id")
    fi
  done
  ((${#out[@]})) && printf '%s' "${out[*]}" || printf -- '-'
}
# the Qt/GTK theme packages and apply-theme.sh: only when GTK or Qt is restyled
look_sync() {
  local v=0
  t_any gtk qt && v=1
  c_set look "$v"
}

# settings → ~/.config/yami/shell.json (do_dotfiles): themeApps and the cursor
restyle_json() { "$BIN/yami-shell" config restyle "$(t_list)" "$(t_on cursor && echo yami || echo system)"; }
