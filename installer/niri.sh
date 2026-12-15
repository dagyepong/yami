# Niri itself. Upstream niri from source when the distro's is older than 26.04 (the one root step
# here), and yami-niri (its own repository): built into ~/.local/lib when its patch series moved, its sources (~4 GB)
# removed after a build unless they hold patch work. Realtime priority is never granted behind your
# back: `yami-niri.sh status` says how (a realtime group or setcap) when the system has no rtprio limit.
# shellcheck shell=bash

plan_niri() {
  on core && add "$(t "niri {}+ из исходников, если пакет старее" "niri {}+ from source if the package is older" "niri {}+ compilado se o pacote for mais antigo" "$NIRI_MIN")" do_niri_source
  # a distribution without a recent niri usually lacks xwayland-satellite too: built with the same tools
  if on core && ((!APPLY)) && ! niri_will_do; then
    add "$(t "xwayland-satellite из исходников, если его нет (программы X11: Steam, игры)" "xwayland-satellite from source if missing (X11 apps: Steam, games)" "xwayland-satellite compilado se faltar (apps X11: Steam, jogos)")" do_xwls_source
  fi
  return 0
}
# X11 programs (Steam, most games) run in niri through xwayland-satellite, which starts Xwayland from the
# distribution. Only where its libraries are installed (packages.sh P_nirisrc): elsewhere the summary says so
do_xwls_source() {
  command -v xwayland-satellite >/dev/null && return 99
  ((SUDO)) || return 99
  pkg-config --exists xcb-cursor 2>/dev/null || { echo "xwayland-satellite: the xcb-cursor library to build it is missing"; return 99; }
  [[ -n $SU || $EUID == 0 ]] || return 1
  local src="$CACHE/xwayland-satellite-$XWLS_TAG"
  # compilation runs without SUDO_ASKPASS or an open root shell
  (
    unset SUDO_ASKPASS
    need_rust || exit 1
    [[ -d $src/.git ]] || git clone --depth 1 --branch "$XWLS_TAG" https://github.com/Supreeeme/xwayland-satellite.git "$src" || exit 1
    cargo build --release --locked --manifest-path "$src/Cargo.toml" --target-dir "$CACHE/target-xwls"
  ) || return 1
  $SU install -Dm755 "$CACHE/target-xwls/release/xwayland-satellite" /usr/local/bin/xwayland-satellite || return 1
  rm -rf -- "$CACHE/target-xwls" "$src"
}
# after the steps: yami-niri is built last (minutes of output, nothing waits on it)
fork_after() {
  on fork || return 0
  if ((DRY)); then
    printf '  %s·%s %s%s%s\n' "$A" "$R" "$T" "$(t "yami-niri: сборка и включение со следующего входа" "yami-niri: build and enable from the next login" "yami-niri: compilar e ativar a partir do próximo login")" "$R"
    return 0
  fi
  ((!BUILD_FAILED)) || return 0
  if ((UPDATE || REPAIR || APPLY)); then
    # an update (and the first-run setup, which lists it again when it is already there) builds it only
    # when it is missing or its patch series moved, and nothing else failed
    ((${#FAILED[@]} == 0)) && fork_stale || return 0
    if [[ -x $HOME/.local/lib/yami-niri/current/niri ]]; then
      say "$(t "yami-niri: новая серия патчей — сборка (5–25 минут)" "yami-niri: a new patch series, building (5–25 minutes)" "yami-niri: nova série de patches, compilando (5–25 minutos)")"
    else
      printf '\n  %s%s%s\n\n' "$T" "$(t "сборка yami-niri — 5–25 минут, вывод прямо здесь:" "building yami-niri takes 5–25 minutes, output below:" "compilar o yami-niri leva de 5 a 25 minutos; saída abaixo:")" "$R"
    fi
  else
    printf '\n  %s%s%s\n\n' "$T" "$(t "сборка yami-niri — 5–25 минут, вывод прямо здесь:" "building yami-niri takes 5–25 minutes, output below:" "compilar o yami-niri leva de 5 a 25 minutos; saída abaixo:")" "$R"
  fi
  fork_build || FAILED+=("yami-niri")
}

niri_ok() {
  local v
  v="$(niri --version 2>/dev/null | awk '{print $2}')"
  [[ -n $v ]] && ver_ge "$v" "$NIRI_MIN"
}
# the version of niri this distribution would install; nothing when it has none
niri_candidate() {
  case $PM in
    pacman) pacman -Si niri 2>/dev/null | awk '/^Version/ { print $3; exit }' ;;
    dnf | rpm-ostree) dnf -q repoquery --qf '%{version}\n' niri 2>/dev/null | sort -V | tail -n1 ;;
    apt) apt-cache policy niri 2>/dev/null | awk '/Candidate:/ { print $2; exit }' | grep -v '(none)' ;;
    zypper) zypper --no-refresh -q info niri 2>/dev/null | awk -F': *' '/^Version/ { print $2; exit }' ;;
    xbps) xbps-query -R -p pkgver niri 2>/dev/null | sed 's/^niri-//' ;;
    apk) apk info niri 2>/dev/null | head -n1 | sed -e 's/^niri-//' -e 's/ .*//' ;;
    emerge) portageq best_visible / gui-wm/niri 2>/dev/null | sed 's/.*niri-//' ;;
    *) ;;
  esac | sed -e 's/^[0-9]*://' -e 's/[-_~+].*//'
}
# a good enough niri is here or the distribution will install one: nothing to compile for it.
# Packages are chosen before they are installed, so «not installed yet» must not mean «too old»
niri_will_do() {
  niri_ok && return 0
  local v
  v="$(niri_candidate)"
  [[ -n $v ]] && ver_ge "$v" "$NIRI_MIN"
}
do_niri_source() {
  niri_ok && return 99
  ((SUDO)) || return 99
  [[ -n $SU || $EUID == 0 ]] || return 1
  local src="$CACHE/niri-$NIRI_TAG"
  # compilation runs without SUDO_ASKPASS or an open root shell
  (
    unset SUDO_ASKPASS
    need_rust || exit 1
    [[ -d $src/.git ]] || git clone --depth 1 --branch "$NIRI_TAG" https://github.com/YaLTeR/niri.git "$src" || exit 1
    cargo build --release --locked --manifest-path "$src/Cargo.toml" --target-dir "$CACHE/target-niri"
  ) || return 1
  local svc=""
  if ((SYSTEMD)); then
    svc="$CACHE/niri.service"
    sed 's|/usr/bin/niri|/usr/local/bin/niri|g' "$src/resources/niri.service" >"$svc" || return 1
  fi
  $SU sh -euc '
    install -Dm755 "$1" /usr/local/bin/niri
    install -Dm755 "$2/resources/niri-session" /usr/local/bin/niri-session
    install -Dm644 "$2/resources/niri.desktop" /usr/share/wayland-sessions/niri.desktop
    install -Dm644 "$2/resources/niri-portals.conf" /usr/local/share/xdg-desktop-portal/niri-portals.conf
    if [ -n "$3" ]; then
      install -Dm644 "$3" /etc/systemd/user/niri.service
      install -Dm644 "$2/resources/niri-shutdown.target" /etc/systemd/user/niri-shutdown.target
    fi
  ' _ "$CACHE/target-niri/release/niri" "$src" "$svc" || { rm -f -- "$svc"; return 1; }
  rm -f -- "$svc"
  # the build is 2 GB in the cache and no use once niri is in place: a newer niri is a build of its own
  [[ -x /usr/local/bin/niri ]] && rm -rf -- "$CACHE/target-niri" "$src"
}

# update: yami-niri only when the patch series moved (5–25 min), else the built one stays
fork_stale() {
  local want have
  want="$(sed -n 's/^VERSION="\(.*\)"/\1/p' "$(m_src yami-niri)/yami-niri.sh")"
  have="$("$HOME/.local/lib/yami-niri/current/niri" --version 2>/dev/null | awk '{print $2}')"
  [[ $want != "$have" ]]
}

# the yami-niri sources and their build cache are ~4 GB and only the next fork build needs them (the
# installed binary does not), so after a successful build they go; the next build clones them again.
# Kept with --keep-build / YAMI_KEEP_BUILD, when this is not the updater's own clone (running from
# any other checkout is development), and when the trees hold work: edits or commits not from the
# patch series (those are made by yami@localhost, `git am` in yami-niri.sh)
# the trees hold only what yami-niri.sh makes (no other folder by mistake via YAMI_NIRI_SRC) and no
# work: no edits, no commits outside the patch series (those are made by yami@localhost, `git am`)
niri_src_plain() {
  local src=$1 d status commits found=0
  [[ -d $src && ! -L $src ]] || return 1
  for d in "$src"/* "$src"/.[!.]* "$src"/..?*; do
    [[ -e $d || -L $d ]] || continue
    case ${d##*/} in yami-niri | yami-smithay) ;; *) return 1 ;; esac
    [[ ! -L $d && -d $d/.git && ! -L $d/.git ]] || return 1
    status="$(git -C "$d" status --porcelain 2>/dev/null)" && [[ -z $status ]] || return 1
    commits="$(git -C "$d" log --format=%ce HEAD --not --remotes 2>/dev/null)" || return 1
    [[ -z $commits ]] || ! grep -qvx 'yami@localhost' <<<"$commits" || return 1
    found=1
  done
  ((found))
}
fork_tidy() {
  ((KEEP_BUILD)) || [[ -n ${YAMI_KEEP_BUILD:-} ]] && return 0
  local src="${YAMI_NIRI_SRC:-$CACHE/niri-src}" sz
  [[ $ROOT == "${XDG_DATA_HOME:-$HOME/.local/share}/yami/src" ]] && niri_src_plain "$src" || return 0
  sz="$(du -sh "$src" 2>/dev/null | cut -f1)"
  rm -rf -- "$src" && note "$(t "исходники yami-niri удалены ({}): бинарник стоит, следующая сборка скачает их заново (--keep-build — оставить)" "yami-niri sources removed ({}): the binary stays, the next build fetches them again (--keep-build keeps them)" "código-fonte do yami-niri removido ({}): o binário permanece; a próxima compilação baixa novamente (--keep-build preserva)" "${sz:-?}")"
}

# yami-niri: build (5–25 min, the output stays on the terminal), then the sources go
fork_build() {
  need_rust && "$(m_src yami-niri)/yami-niri.sh" build 2>&1 | tee -a "$LOG" || return 1
  fork_tidy
}
