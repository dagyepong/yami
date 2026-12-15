# What this machine is. The distro family and its package manager, sudo or
# doas, memory and threads (how hard to build, whether yami-niri is worth it), systemd,
# a running niri, the login manager in use and Steam. Defaults
# of the components come from here; the flags of install.sh override them.
# shellcheck shell=bash

detect_distro() {
  local id pm
  OS_NAME="Linux" FAM="" ATOMIC=0
  if [[ -r /etc/os-release ]]; then
    # shellcheck disable=SC1091
    OS_NAME="$(. /etc/os-release; printf '%s' "${PRETTY_NAME:-${NAME:-Linux}}")"
    for id in $(. /etc/os-release; printf '%s %s' "${ID:-}" "${ID_LIKE:-}"); do
      case "$id" in
        nixos) FAM=nixos ;;
        arch | archlinux | archarm) FAM=arch ;;
        fedora | rhel | centos) FAM=fedora ;;
        debian | ubuntu) FAM=debian ;;
        suse | opensuse | opensuse-tumbleweed | opensuse-leap | sles) FAM=suse ;;
        void) FAM=void ;;
        alpine | postmarketos) FAM=alpine ;;
        gentoo | funtoo) FAM=gentoo ;;
      esac
      [[ -n $FAM ]] && break
    done
  fi
  if [[ -z $FAM ]]; then
    for pm in pacman:arch dnf:fedora apt-get:debian zypper:suse xbps-install:void apk:alpine emerge:gentoo; do
      command -v "${pm%%:*}" >/dev/null && { FAM=${pm#*:}; break; }
    done
  fi
  [[ $FAM == fedora && -e /run/ostree-booted ]] && ATOMIC=1
  case "$FAM" in
    arch) PM=pacman ;; fedora) PM=$( ((ATOMIC)) && echo rpm-ostree || echo dnf) ;; debian) PM=apt ;;
    suse) PM=zypper ;; void) PM=xbps ;; alpine) PM=apk ;; gentoo) PM=emerge ;; nixos) PM=nix ;; *) PM="" ;;
  esac
  SU=""
  if ((EUID == 0)); then SU=""; elif command -v sudo >/dev/null; then SU=sudo; elif command -v doas >/dev/null; then SU=doas; else SUDO=0; fi
  [[ $SU == sudo && -n $ROOT_ASKPASS ]] && SU=sudo_askpass
  # NixOS: the system is declared (flake.nix: the NixOS and Home Manager modules), never changed here
  [[ -z $PM || $PM == nix ]] && SUDO=0
  return 0
}

detect_machine() {
  local j v
  MEM_GB=$(awk '/^MemTotal:/{printf "%d", $2 / 1048576 + 0.5}' /proc/meminfo 2>/dev/null)
  THREADS=$(nproc 2>/dev/null || echo 2)
  [[ $MEM_GB =~ ^[0-9]+$ ]] || MEM_GB=8
  # a light machine (an old laptop, a small VM): yami-niri (an hour of building there) is off by
  # default, the packaged niri is the same desktop; the shell itself starts in lite mode (see
  # `yami-shell config lite-auto`)
  LIGHT=0
  ((MEM_GB < 6 || THREADS < 4)) && LIGHT=1
  FORK_ON=$((1 - LIGHT))
  # rustc with fat LTO needs up to ~1.3 GB per job: on 4 GB four jobs swap for an hour, two finish
  if [[ -z ${CARGO_BUILD_JOBS:-} ]]; then
    j=$((MEM_GB * 2 / 3))
    ((j < 1)) && j=1
    ((j > THREADS)) && j=$THREADS
    export CARGO_BUILD_JOBS=$j
  fi

  RUNNING_NIRI=0 RUNNING_HYPR=0 RUNNING_SWAY=0 SYSTEMD=0
  [[ -n "${NIRI_SOCKET:-}" ]] && RUNNING_NIRI=1
  [[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]] && RUNNING_HYPR=1
  [[ -n "${SWAYSOCK:-}" ]] && RUNNING_SWAY=1
  [[ -d /run/systemd/system ]] && SYSTEMD=1
  # the compositor yami joins: the running one; from a console Hyprland or sway when installed and niri is
  # not (YAMI_WM=niri|hyprland|sway for tests). Packages, the config line and the shell's restart follow it
  WM=niri
  if ((RUNNING_HYPR)); then
    WM=hyprland
  elif ((RUNNING_SWAY)); then
    WM=sway
  elif ((!RUNNING_NIRI)); then
    # from a TTY: if niri is installed only for yami-greet while Hyprland is connected to yami, keep Hyprland
    if { grep -qs 'yami/hypr/yami\.\(lua\|conf\)' "$CFG/hypr/hyprland.lua" "$CFG/hypr/hyprland.conf" 2>/dev/null; } &&
      ! grep -qs 'yami/niri/yami\.kdl' "$CFG/niri/config.kdl" 2>/dev/null &&
      { command -v Hyprland || command -v hyprland; } >/dev/null 2>&1; then
      WM=hyprland
    elif ! command -v niri >/dev/null && { command -v Hyprland || command -v hyprland; } >/dev/null 2>&1; then
      WM=hyprland
    elif ! command -v niri >/dev/null && command -v sway >/dev/null 2>&1; then
      WM=sway
    fi
  fi
  case ${YAMI_WM:-} in niri | hyprland | sway) WM=$YAMI_WM ;; esac
  # a session the shell can restart in right away
  RUNNING_WM=$((RUNNING_NIRI || RUNNING_HYPR || RUNNING_SWAY))
  return 0
}

# the login screen is on by default only when no other login manager is set; ours is greetd with
# yami-greet, or SDDM with the old yami theme (the login screen before 2.6: an update moves it over)
detect_login() {
  local d m
  OTHER_DM=""
  if [[ -L /etc/systemd/system/display-manager.service ]]; then
    OTHER_DM="$(basename "$(readlink /etc/systemd/system/display-manager.service)" .service)"
  else
    # OpenRC (Alpine, Gentoo) and runit (Void): a login manager in the default runlevel / enabled services
    for d in /etc/runlevels/default /var/service /etc/runit/runsvdir/default; do
      [[ -d $d ]] || continue
      for m in greetd sddm gdm lightdm lxdm ly emptty cosmic-greeter plasmalogin display-manager xdm slim; do
        [[ -e $d/$m ]] && { OTHER_DM=$m; break 2; }
      done
    done
  fi
  # our own login screen counts as nothing to replace
  GREET_OURS=0
  case $OTHER_DM in
    greetd) grep -qs 'yami/greet-session' /etc/greetd/config.toml && { OTHER_DM="" GREET_OURS=1; } ;;
    sddm) [[ -d /usr/share/sddm/themes/yami ]] && { OTHER_DM="" GREET_OURS=1; } ;;
  esac
  LOGIN_ON=1
  [[ -n $OTHER_DM ]] && LOGIN_ON=0
  # no login manager at all: a machine that boots to a console, the session starts by hand
  NO_DM=0
  [[ -z $OTHER_DM ]] && ((!GREET_OURS)) && NO_DM=1
  # games: on by default only when Steam is here (a package, flatpak or its folder)
  GAMES_ON=0
  { command -v steam >/dev/null || [[ -d $HOME/.local/share/Steam || -d $HOME/.steam || -d $HOME/.var/app/com.valvesoftware.Steam ]]; } && GAMES_ON=1
  return 0
}
