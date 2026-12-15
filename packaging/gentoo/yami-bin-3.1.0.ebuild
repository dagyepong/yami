# yami from the release's ready binaries (tools/dist.sh). From source: ./install.sh on Gentoo.
EAPI=8

inherit xdg

DESCRIPTION="Lightweight pixel-art desktop shell for Wayland (niri, Hyprland, sway)"
HOMEPAGE="https://github.com/Trendorin/yami"
SRC_URI="https://github.com/Trendorin/yami/releases/download/v${PV}/yami-${PV}-x86_64-linux.tar.gz"
S="${WORKDIR}/yami-${PV}-x86_64-linux"

LICENSE="MIT OFL-1.1"
SLOT="0"
KEYWORDS="~amd64"
IUSE="+files +view +play +shot connect greet hyprland sway"
RESTRICT="strip"
QA_PREBUILT="usr/bin/* usr/libexec/yami/*"

RDEPEND="
	!hyprland? ( !sway? ( gui-wm/niri ) )
	hyprland? ( gui-wm/hyprland )
	sway? ( gui-wm/sway )
	sys-libs/pam
	sys-auth/polkit
	x11-libs/libxkbcommon
	play? ( media-video/mpv )
	shot? ( gui-apps/grim )
	connect? ( dev-libs/openssl )
	greet? ( gui-libs/greetd gui-wm/niri )
"

src_install() {
	local p
	./stage.sh --prefix /usr --destdir "${D}" --managed --only yami-shell || die
	for p in files view play shot connect greet; do
		use "${p}" && { ./stage.sh --prefix /usr --destdir "${D}" --managed --only "yami-${p}" || die; }
	done
}
