# The package names of every distro family, the package manager (a refresh,
# an install that drops names a release lacks and goes on) and what the chosen components still miss
# (packages-needed: an update has no sudo, the shell offers one command for it). NixOS has no lists:
# flake.nix with its NixOS and Home Manager modules is the way there.
# shellcheck shell=bash

# niri — the compositor; base — what the shell and the session use at runtime (git and ssh-keygen:
# sources and their signatures); build — to compile the shell; apps — the terminal and the everyday
# tools, with the base; drives — udisks2 and gvfs (drives, phones, network shares), with yami-files or
# the shell (its automount, yami-agents); files — yami-files' thumbnails and archives; play — libmpv for yami-play; shot — text
# and QR from screenshots; connect — sshfs for the phone's files; look — the Qt/GTK theme; games — GameMode, MangoHud; login — greetd for
# yami-greet (agreety: the text fallback); nirisrc — to build niri itself (and xwayland-satellite with it:
# a distribution without a recent niri usually lacks it too; families whose names are not checked yet leave it out:
# checked on Arch, Fedora and Debian)
packages_for_family() {
case "$FAM" in
  arch)
    P_niri=(niri xwayland-satellite xdg-desktop-portal-gnome xdg-desktop-portal-gtk)
    P_base=(polkit gnome-keyring pipewire pipewire-pulse wireplumber libpulse networkmanager bluez bluez-utils
      cliphist wl-clipboard grim brightnessctl playerctl git openssh noto-fonts noto-fonts-cjk noto-fonts-emoji
      power-profiles-daemon libxkbcommon pam fontconfig curl)
    P_build=(rust gcc pkgconf libxkbcommon pam)
    P_apps=(kitty fastfetch btop wlsunset)
    P_drives=(udisks2 gvfs gvfs-mtp gvfs-gphoto2 gvfs-afc gvfs-smb)
    P_files=(ffmpegthumbnailer libarchive)
    P_play=(mpv)
    P_look=(qt6ct adw-gtk-theme)
    P_games=(gamemode mangohud)
    P_shot=(tesseract tesseract-data-eng tesseract-data-rus zbar)
    P_connect=(sshfs)
    P_login=(greetd greetd-agreety)
    P_nirisrc=(git clang pkgconf libinput libxkbcommon mesa libdisplay-info seatd pango cairo pipewire systemd-libs
      libxcb xcb-util-cursor xorg-xwayland) ;;
  fedora)
    P_niri=(niri xwayland-satellite xdg-desktop-portal-gnome xdg-desktop-portal-gtk)
    P_base=(polkit gnome-keyring pipewire pipewire-pulseaudio wireplumber pulseaudio-utils NetworkManager bluez
      cliphist wl-clipboard grim brightnessctl playerctl git openssh-clients google-noto-sans-fonts google-noto-sans-cjk-fonts
      google-noto-color-emoji-fonts tuned-ppd libxkbcommon pam fontconfig curl)
    P_build=(rust cargo gcc pkgconf-pkg-config libxkbcommon-devel pam-devel)
    P_apps=(kitty fastfetch btop wlsunset)
    P_drives=(udisks2 gvfs gvfs-mtp gvfs-gphoto2 gvfs-afc gvfs-smb gvfs-fuse)
    P_files=(ffmpegthumbnailer bsdtar)
    P_play=(mpv-libs)
    P_look=(qt6ct adw-gtk3-theme)
    P_games=(gamemode mangohud)
    P_shot=(tesseract tesseract-langpack-eng tesseract-langpack-rus zbar)
    P_connect=(fuse-sshfs)
    P_login=(greetd)
    P_nirisrc=(git clang libudev-devel libgbm-devel libxkbcommon-devel wayland-devel libinput-devel dbus-devel systemd-devel
      libseat-devel pipewire-devel pango-devel cairo-gobject-devel libdisplay-info-devel libxcb-devel xcb-util-cursor-devel
      xorg-x11-server-Xwayland) ;;
  debian)
    P_niri=(niri xwayland-satellite xdg-desktop-portal-gnome xdg-desktop-portal-gtk)
    P_base=(polkitd gnome-keyring pipewire pipewire-pulse wireplumber pulseaudio-utils network-manager bluez
      cliphist wl-clipboard grim brightnessctl playerctl git openssh-client fonts-noto-core fonts-noto-cjk fonts-noto-color-emoji
      power-profiles-daemon libxkbcommon0 libpam0g fontconfig curl)
    P_build=(cargo rustc gcc pkg-config libxkbcommon-dev libpam0g-dev)
    P_apps=(kitty fastfetch btop wlsunset)
    P_drives=(udisks2 gvfs gvfs-backends gvfs-fuse)
    P_files=(ffmpegthumbnailer libarchive-tools)
    P_play=(libmpv2)
    P_look=(qt6ct adw-gtk3)
    P_games=(gamemode mangohud)
    P_shot=(tesseract-ocr tesseract-ocr-eng tesseract-ocr-rus zbar-tools)
    P_connect=(sshfs)
    P_login=(greetd)
    P_nirisrc=(git clang libudev-dev libgbm-dev libxkbcommon-dev libegl1-mesa-dev libwayland-dev libinput-dev libdbus-1-dev
      libsystemd-dev libseat-dev libpipewire-0.3-dev libpango1.0-dev libdisplay-info-dev libxcb1-dev libxcb-cursor-dev xwayland) ;;
  suse)
    P_niri=(niri xwayland-satellite xdg-desktop-portal-gnome xdg-desktop-portal-gtk)
    P_base=(polkit gnome-keyring pipewire pipewire-pulseaudio wireplumber pulseaudio-utils NetworkManager bluez
      cliphist wl-clipboard grim brightnessctl playerctl git openssh-clients google-noto-sans-fonts google-noto-sans-cjk-fonts
      noto-coloremoji-fonts power-profiles-daemon libxkbcommon0 pam fontconfig curl)
    P_build=(rust cargo gcc pkgconf libxkbcommon-devel pam-devel)
    P_apps=(kitty fastfetch btop wlsunset)
    P_drives=(udisks2 gvfs gvfs-backends gvfs-backend-afc gvfs-fuse)
    P_files=(ffmpegthumbnailer bsdtar)
    P_play=(libmpv2)
    P_look=(qt6ct gtk3-metatheme-adwaita)
    P_games=(gamemode mangohud)
    P_shot=(tesseract-ocr tesseract-ocr-traineddata-eng tesseract-ocr-traineddata-rus zbar)
    P_connect=(sshfs)
    P_login=(greetd)
    P_nirisrc=(git clang libudev-devel libgbm-devel libxkbcommon-devel wayland-devel libinput-devel dbus-1-devel systemd-devel
      libseat-devel pipewire-devel pango-devel cairo-devel libdisplay-info-devel) ;;
  void)
    P_niri=(niri xwayland-satellite xdg-desktop-portal-gnome xdg-desktop-portal-gtk)
    P_base=(polkit gnome-keyring pipewire wireplumber pulseaudio-utils NetworkManager bluez
      cliphist wl-clipboard grim brightnessctl playerctl git openssh noto-fonts-ttf noto-fonts-cjk noto-fonts-emoji
      power-profiles-daemon libxkbcommon pam fontconfig curl)
    P_build=(rust cargo gcc pkg-config libxkbcommon-devel pam-devel)
    P_apps=(kitty fastfetch btop wlsunset)
    P_drives=(udisks2 gvfs gvfs-mtp gvfs-gphoto2 gvfs-afc gvfs-smb)
    P_files=(ffmpegthumbnailer bsdtar)
    P_play=(mpv)
    P_look=(qt6ct adw-gtk3)
    P_games=(gamemode MangoHud)
    P_shot=(tesseract-ocr tesseract-ocr-eng tesseract-ocr-rus zbar)
    P_connect=(fuse-sshfs)
    P_login=(greetd)
    P_nirisrc=(git clang eudev-libudev-devel libgbm-devel libxkbcommon-devel wayland-devel libinput-devel dbus-devel
      libseat-devel pipewire-devel pango-devel libdisplay-info-devel) ;;
  alpine)
    P_niri=(niri xwayland-satellite xdg-desktop-portal-gnome xdg-desktop-portal-gtk)
    P_base=(polkit gnome-keyring pipewire pipewire-pulse wireplumber pulseaudio-utils networkmanager networkmanager-cli bluez
      cliphist wl-clipboard grim brightnessctl playerctl git openssh-keygen font-noto font-noto-cjk font-noto-emoji
      power-profiles-daemon libxkbcommon linux-pam fontconfig curl)
    P_build=(rust cargo gcc musl-dev pkgconf libxkbcommon-dev linux-pam-dev)
    P_apps=(kitty fastfetch btop wlsunset)
    P_drives=(udisks2 gvfs gvfs-mtp gvfs-gphoto2 gvfs-afc gvfs-smb gvfs-fuse)
    P_files=(ffmpegthumbnailer libarchive-tools)
    P_play=(mpv-libs)
    P_look=(qt6ct adw-gtk3)
    P_games=(gamemode mangohud)
    P_shot=(tesseract-ocr tesseract-ocr-data-rus zbar)
    P_connect=(sshfs)
    P_login=(greetd greetd-agreety)
    P_nirisrc=(git clang eudev-dev mesa-dev libxkbcommon-dev wayland-dev libinput-dev dbus-dev libseat-dev pipewire-dev
      pango-dev libdisplay-info-dev) ;;
  gentoo)
    P_niri=(gui-wm/niri gui-apps/xwayland-satellite sys-apps/xdg-desktop-portal-gnome sys-apps/xdg-desktop-portal-gtk)
    P_base=(sys-auth/polkit gnome-base/gnome-keyring media-video/pipewire media-video/wireplumber
      net-misc/networkmanager net-wireless/bluez gui-apps/cliphist gui-apps/wl-clipboard gui-apps/grim
      app-misc/brightnessctl media-sound/playerctl dev-vcs/git net-misc/openssh media-fonts/noto media-fonts/noto-cjk media-fonts/noto-emoji
      sys-power/power-profiles-daemon x11-libs/libxkbcommon sys-libs/pam net-misc/curl)
    P_build=(virtual/rust virtual/pkgconfig)
    P_apps=(x11-terms/kitty app-misc/fastfetch sys-process/btop gui-apps/wlsunset)
    P_drives=(sys-fs/udisks gnome-base/gvfs)
    P_files=(media-video/ffmpegthumbnailer app-arch/libarchive)
    P_play=(media-video/mpv)
    P_look=(gui-apps/qt6ct x11-themes/adw-gtk3)
    P_games=(games-util/gamemode games-util/mangohud)
    P_shot=(app-text/tesseract media-gfx/zbar)
    P_connect=(net-fs/sshfs)
    P_login=(gui-libs/greetd)
    P_nirisrc=(dev-vcs/git llvm-core/clang dev-libs/libinput sys-auth/seatd media-libs/mesa x11-libs/pango media-libs/libdisplay-info) ;;
  *)
    P_niri=() P_base=() P_build=() P_apps=() P_drives=() P_files=() P_play=() P_look=() P_games=() P_shot=() P_connect=() P_login=() P_nirisrc=() ;;
esac
# Hyprland or sway instead of niri (detect.sh WM): their own portal shares the screen, GTK's draws
# dialogs; niri stays only as the login screen's own compositor (yami-greet runs inside it)
if [[ ${WM:-niri} == hyprland && ${#P_niri[@]} -gt 0 ]]; then
  local greeter="${P_niri[0]}" gtk="${P_niri[${#P_niri[@]}-1]}" hp=xdg-desktop-portal-hyprland
  [[ $FAM == gentoo ]] && hp=gui-libs/xdg-desktop-portal-hyprland
  P_niri=("$hp" "$gtk")
  P_login+=("$greeter")
  P_nirisrc=()
elif [[ ${WM:-niri} == sway && ${#P_niri[@]} -gt 0 ]]; then
  local greeter="${P_niri[0]}" gtk="${P_niri[${#P_niri[@]}-1]}" wp=xdg-desktop-portal-wlr
  [[ $FAM == gentoo ]] && wp=gui-libs/xdg-desktop-portal-wlr
  P_niri=("$wp" "$gtk")
  P_login+=("$greeter")
  P_nirisrc=()
fi
}
# name: packages, one list per line: tools/ci-distro.sh checks that each exists in the repositories
print_packages() {
  local a
  printf 'family: %s\n' "$FAM"
  for a in P_niri P_base P_build P_apps P_drives P_files P_play P_shot P_connect P_look P_games P_login P_nirisrc; do
    declare -n arr=$a
    printf '%s: %s\n' "$a" "${arr[*]}"
  done
}

# ── the packages of the chosen components, one step, one transaction (root: it comes first) ───
wanted_packages() {
  local p
  if ((!APPLY)) && on core; then printf '%s\n' "${P_niri[@]}" "${P_base[@]}" "${P_apps[@]}"; fi
  # a working toolchain (rustup included) is kept: only the libraries and pkg-config are added.
  # Ready binaries: nothing is compiled, no compiler needed
  if needs_compiler; then
    for p in "${P_build[@]}"; do
      case "$p" in rust | rustc | cargo | virtual/rust) rust_ok && continue ;; esac
      printf '%s\n' "$p"
    done
  fi
  { on files || on core; } && printf '%s\n' "${P_drives[@]}"
  on files && printf '%s\n' "${P_files[@]}"
  on play && printf '%s\n' "${P_play[@]}"
  on shot && printf '%s\n' "${P_shot[@]}"
  on connect && printf '%s\n' "${P_connect[@]}"
  on look && printf '%s\n' "${P_look[@]}"
  on games && printf '%s\n' "${P_games[@]}"
  on login && printf '%s\n' "${P_login[@]}"
  # niri's build libraries: for yami-niri, or for upstream niri when the packaged one is too old
  if on fork || { [[ ${WM:-niri} == niri ]] && ((!APPLY)) && on core && ! niri_will_do && ((!DRY)); }; then printf '%s\n' "${P_nirisrc[@]}"; fi
  return 0
}
plan_packages() {
  ((SUDO)) || return 0
  local list=() p
  while IFS= read -r p; do [[ -n $p ]] && list+=("$p"); done < <(wanted_packages | awk '!seen[$0]++')
  ((${#list[@]})) || return 0
  add "$(t "пакеты: обновить списки" "packages: refresh index" "pacotes: atualizar índice")" pm_refresh
  add "$(t "пакеты системы:" "system packages:" "pacotes do sistema:") ${#list[@]}" pkgs "${list[@]}"
  return 0
}

# ── package manager ─────────────────────────────────────────────────────────
pm_refresh() {
  case $PM in
    apt) $SU apt-get update ;;
    zypper) $SU zypper --non-interactive refresh ;;
    xbps) $SU xbps-install -Sy ;;
    apk) $SU apk update ;;
    *) true ;;
  esac
}
pm_install() {
  case $PM in
    pacman) $SU pacman -S --needed --noconfirm "$@" ;;
    dnf) $SU dnf install -y "$@" ;;
    rpm-ostree) $SU rpm-ostree install --idempotent --allow-inactive "$@" ;;
    apt) $SU env DEBIAN_FRONTEND=noninteractive apt-get install -y "$@" ;;
    zypper) $SU zypper --non-interactive install --no-recommends "$@" ;;
    xbps) $SU xbps-install -y "$@" ;;
    apk) $SU apk add "$@" ;;
    emerge) $SU emerge --noreplace --quiet-build "$@" ;;
    *) return 1 ;;
  esac
}
# whole list at once; if the batch fails (a name this distro lacks), one by one. A step that could
# not install a single package failed: the package manager itself is in trouble (see explain)
pkgs() {
  (($#)) || return 0
  local n0
  rm -f -- "$CACHE/packages-stale"
  n0="$(wc -l <"$LOG" 2>/dev/null || echo 0)"
  pm_install "$@" && return 0
  # the mirrors no longer have the files this index names: it is older than they are (Arch and CachyOS
  # sync it only with a full upgrade, which is the user's to run). One by one would fail the same way
  # for many minutes and leave half a desktop: stop here, nothing is installed (explain says what to do)
  if tail -n +"$((n0 + 1))" "$LOG" 2>/dev/null | grep -qE 'failed retrieving file|404 +Not Found|Failed to fetch|Status code: 404'; then
    : >"$CACHE/packages-stale"
    echo "the package index is out of date"
    return 1
  fi
  # usually one name this release does not have (Alpine: cliphist, qt6ct): drop what the
  # repositories lack and try the rest at once again; one by one only if that fails too
  local p have=() good=0
  if pkg_avail_known; then
    for p; do
      if pkg_avail "$p"; then have+=("$p"); else echo "$p" >>"$MISSING_F"; echo "not in the repositories: $p"; fi
    done
    ((${#have[@]})) || return 1
    pm_install "${have[@]}" && return 0
  else
    have=("$@")
  fi
  echo "batch failed, installing one by one"
  for p in "${have[@]}"; do
    if pm_install "$p"; then good=$((good + 1)); else echo "$p" >>"$MISSING_F"; fi
  done
  ((good > 0))
}

# ── packages the chosen components want but the system lacks ───────────────
# An update runs without sudo: it cannot install what a new version needs (night light, OCR,
# GameMode…). It writes the package manager and the names to $STATE/packages-needed; `yami doctor`
# and settings → updates show one command and run it in a terminal (the password stays there).
# Only names the repositories have: one that is not packaged here is no use in the command.
pkg_has() {
  case $PM in
    pacman) pacman -T "$1" >/dev/null 2>&1 ;;
    dnf | rpm-ostree | zypper) rpm -q --whatprovides "$1" >/dev/null 2>&1 ;;
    apt) dpkg-query -W -f='${Status}' "$1" 2>/dev/null | grep -q "install ok installed" ;;
    xbps) xbps-query "$1" >/dev/null 2>&1 ;;
    apk) apk info -e "$1" >/dev/null 2>&1 ;;
    *) return 0 ;;
  esac
}
# pkg_avail can answer for this package manager (Gentoo and atomic Fedora: not without root/network)
pkg_avail_known() { [[ $PM == pacman || $PM == dnf || $PM == apt || $PM == zypper || $PM == xbps || $PM == apk ]]; }
pkg_avail() {
  case $PM in
    pacman) pacman -Si "$1" >/dev/null 2>&1 ;;
    dnf) dnf -q -C info "$1" >/dev/null 2>&1 || dnf -q info "$1" >/dev/null 2>&1 ;;
    apt) [[ -n "$(apt-cache policy "$1" 2>/dev/null | sed -n 's/^ *Candidate: //p' | grep -v '(none)')" ]] ;;
    zypper) zypper --no-refresh -q se -x "$1" >/dev/null 2>&1 ;;
    xbps) xbps-query -R "$1" >/dev/null 2>&1 ;;
    apk) [[ -n "$(apk search -e "$1" 2>/dev/null)" ]] ;;
    rpm-ostree) return 0 ;;
    *) return 1 ;;
  esac
}
do_need_pkgs() {
  local f="$STATE/packages-needed" want=() need=() p
  if [[ $WM == niri || $WM == hyprland || $WM == sway ]] && wants core; then
    for p in "${P_niri[@]}"; do
      [[ $p == niri ]] && niri_ok && continue
      [[ $p == xwayland-satellite ]] && command -v xwayland-satellite >/dev/null 2>&1 && continue
      want+=("$p")
    done
  fi
  wants core && want+=("${P_base[@]}")
  # the terminal and the everyday tools came with the first install; an update does not bring them back
  wants core && ((!UPDATE)) && want+=("${P_apps[@]}")
  { wants files || wants core; } && want+=("${P_drives[@]}")
  wants files && want+=("${P_files[@]}")
  wants play && want+=("${P_play[@]}")
  wants shot && want+=("${P_shot[@]}")
  wants connect && want+=("${P_connect[@]}")
  wants games && want+=("${P_games[@]}")
  wants look && want+=("${P_look[@]}")
  [[ -n $PM && $PM != nix && $PM != emerge ]] || { rm -f "$f"; return 99; }
  for p in "${want[@]}"; do
    pkg_has "$p" && continue
    grep -qx -- "$p" "$MISSING_F" 2>/dev/null && continue
    pkg_avail "$p" && need+=("$p")
  done
  if ((${#need[@]})); then
    mkdir -p "$STATE"
    printf 'pm %s\npkgs %s\n' "$PM" "${need[*]}" >"$f"
    echo "missing: ${need[*]}"
  else
    rm -f "$f"
  fi
}
