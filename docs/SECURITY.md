# Security notes

English · [Русский](SECURITY.ru.md)

What yami trusts, what it exposes, and what was checked (audits of 2026-11-03, 2026-11-04, 2026-11-07 and 2026-11-09).

## Reporting a vulnerability

Please do not post it in public issues: send a [private report on GitHub](https://github.com/Trendorin/yami/security/advisories/new). Only the maintainer sees it, the answer comes there, and the details are published once the fix is released.

## The repository

- `main` and the `stats` branch cannot be rewritten or deleted, release tags `v*` cannot be moved or deleted (repository rules with no exceptions, the owner included): a release's tag keeps pointing at the commit that was signed.
- CI runs with a read-only token and sees no secrets on pull requests; a first pull request from someone new runs no workflow until the maintainer approves it. Third-party CI steps are pinned to a commit; Dependabot bumps them and reports vulnerable crates.
- Before a release `tools/audit.sh` checks the lock files of the workspace and of every module against the RustSec advisory database (`cargo audit`); Dependabot sees each repository alone.
- This guards the repository; what you install is still checked by the release signature (see «Updates»).

## Surfaces

| Surface | Who can reach it | Protection |
|---|---|---|
| `$XDG_RUNTIME_DIR/yami-shell.sock` (IPC) | processes of the same user | socket mode 0600, peer UID checked (`SO_PEERCRED`), one line ≤ 4 KB read with a 2 s timeout; the commands only open panels, lock, take screenshots or quit: none runs a program |
| polkit agent (`/org/yami/PolkitAgent`, system bus) | polkitd | calls from anyone but the owner of `org.freedesktop.PolicyKit1` are refused, so no other process can raise a password window; the password goes only to `polkit-agent-helper-1` (polkit's socket, else the setuid wrapper `/run/wrappers/bin` on NixOS, the distribution paths, then `PATH`) and is wiped from memory after use |
| lock screen | the seat | `ext-session-lock`: if the shell dies or restarts (an update), niri keeps the screen locked and the shell takes the lock back; under Hyprland yami's part turns on `misc:allow_session_lock_restore` for the same (without it Hyprland keeps its «lockscreen app died» screen until a tty clears it), and the installer, the updater and `tools/deploy.sh` do not restart the shell while the screen is locked. Password checked by PAM (`pam_unix` only, own service file in `~/.local/state/yami/pam`, so faillock never locks the account over typos; a user not in `/etc/passwd` — LDAP, SSSD, systemd-homed — goes through the system's `system-local-login` or `login` service instead), copies wiped after the check; a monitor plugged in while locked gets its own lock surface |
| login screen (yami-greet) | the seat; the installing user (its look folder) | greetd (root) runs PAM and the session; yami-greet runs as greetd's unprivileged greeter user inside its own niri, root-owned in `/usr/local/bin`, and hands the password only to greetd (`$GREETD_SOCK`), built into the request by hand and wiped after sending. The look folder `/var/lib/yami-greet/look` is the user's: `look.json` and `wall.png` are parsed as untrusted data (size and image limits), and the niri config of the login screen takes from it only monitor and layout values that pass a character whitelist, never commands or binds. Sessions come only from `wayland-sessions` in the system data dirs. yami-greet is not dumpable, gets no new privileges and writes no core file; the look files are opened only as regular files of bounded size, never through a symlink (a FIFO or a device there cannot stall it, a link cannot make it read a file the user cannot); without a runtime folder from logind it makes a private one (`mktemp`, 0700), never a guessable name. The hand-over to the session ends on a black frame, nothing is printed to the terminal. A niri or yami-greet that cannot start hands one login to greetd's text greeter (`greet-session`); its log `/var/lib/yami-greet/log` holds no passwords or names typed |
| privacy curtain (Mod+Shift+H) | xdg-desktop-portal screencasts (OBS PipeWire, Discord, browsers) | on yami-niri ≥ `.4` a layer only screencasts draw (`show-only-in`) covers the screen with a frozen frame, blurred (or in 24 px pixels, or the wallpaper); shell panels opened meanwhile get a new curtain above them; from `.5` a single shared window is covered too (its part of the curtain). niri's Alt+Tab switcher draws above every layer and is not covered; wlr-screencopy capture (grim, OBS wlrobs) is not covered. On other niri the windows are blocked out instead |
| portal backends (FileChooser, ScreenCast, FileManager1) | xdg-desktop-portal, same-user apps on the session bus | sandboxed apps only reach them through the portal frontend; the screen picker is the window of yami-agents; file names an app suggests or asks for (`current_name`, «save several files») are reduced to a bare name, so the paths the frontend grants never leave the folder the user chose |
| apps' global keys (GlobalShortcuts portal, yami-agents) | apps through xdg-desktop-portal | an app gets a key only after «allow» in a notification (once per app, the list in `~/.config/yami/shortcuts.json`, «forget» in settings → services); a typing key (a letter, digit, sign, space, Enter, Tab, Backspace or the keypad, alone or with Shift) asks every time it is new to the app, and an app holds at most three of them over all its sessions, so a key once allowed cannot grow into the whole keyboard; the app's own text in the notification is one plain line of at most 60 characters; it learns only that its own key went down or up, never other keys; under niri yami-agents watches the keyboard (niri's `org.freedesktop.a11y.KeyboardMonitor`) only while some app holds a key, under Hyprland Hyprland itself reports only the bound keys; the key still reaches the window in focus; nothing goes out while the screen is locked |
| notifications, tray | same-user apps | rendered as text and decoded images (pure Rust decoders); raw pictures are size-checked before allocation (≤ 1024², no integer overflow), files named by an app (`image-path`, cover `file://`) are read only if regular and ≤ 16 MB, decoders run with a 64 MB cap; at most 64 tray items; summary, body and actions are capped (512 B, 8 KB, 8); replies, actions and `NotificationClosed` go only to the connection that sent the notification, which alone may replace or close it; nothing is executed except an action the user clicks; each service can be turned off (settings → services) |
| album covers | the player (MPRIS `artUrl`) | `curl -q` (no user curlrc), http(s) only, https after redirects, ≤ 3 redirects, ≤ 16 MB, 8 s; `mediaArtNet` off keeps the shell offline |
| lyrics | the player (MPRIS `xesam:asText`, `xesam:url`), lrclib.net | the player's text and a `.lrc`/`.txt` next to a local track are read as text (regular files, ≤ 256 KB); lrclib.net gets artist, title and length over `curl -q`, https only, 8 s, ≤ 2 MB, parsed as JSON and shown as text; asked only while the music popup shows lyrics; `lyricsNet` off keeps it offline |
| weather | open-meteo.com | only the city (or the coordinates) from `weatherCity` and the units go out, over `curl -q`, https only (redirects too), 10 s, ≤ 1 MB; the answer is parsed as JSON and shown as numbers and text; asked only while the `weather` module or widget is shown, and not at all with `weatherCity` empty |
| file manager | removable media | a trash folder on a removable disk counts only when it and its `files` are real folders of your own, never links: a disk whose trash points at the home folder is neither shown nor emptied; a `.trashinfo` there cannot point outside that disk (`..` and absolute paths elsewhere are refused); archives go through `bsdtar`, which refuses absolute paths and `..` (file names to compress follow `--`, never read as options); FileManager1 opens at most 16 folders per call |
| automount (`automount`) | whoever plugs a device in | only volumes udisks/gvfs mark for automounting (removable disks, phones, cameras; never internal partitions), mounted by them with their own options (`nosuid`, `nodev`); nothing is mounted while the screen is locked (the yami shell's mark, or logind's `LockedHint` for other lockers): the drives plugged then wait for the unlock; encrypted drives only ask for the password in yami-agents, which hands it to `udisksctl` over a pipe and never stores it |
| image viewer | files you open | animations are capped at 600 frames and 1 GB of decoded frames |
| wallpaper picker | pictures in the wallpaper folder | only regular, not hidden png/jpg/webp files, at most 500 per folder; decoded in a background thread of the shell with the same limits as yami-files (nothing over 40 Mpx, a 256 MB decode cap), thumbnails cached in `~/.cache/yami/thumbs`; only the rows on screen stay in memory and everything is freed when it closes |
| opening files | the user's clicks | `Exec=` lines are split into argv without a shell, file names are never interpolated into a command line |
| custom keybindings | the user (settings → keys) | run with `sh -c` by niri, like any niri `spawn-sh` |
| bar scripts (`~/.config/yami/scripts`) | the user's own executables | run only while their module is on the bar, each in its own process group led by a small `sh`: the whole group (the script and what it started) gets SIGTERM when the module leaves the bar or the shell dies (`PR_SET_PDEATHSIG` on the leader); output read line by line (a line over 4 KB is skipped); a module's `click` runs with `sh -c` like a custom key |
| launcher `>` and `/` | what the user types | `>` runs the typed command in a terminal (like typing it there); `/` only walks the home folder (no hidden folders, no symlinked folders, ≤ 8 levels, ≤ 60 000 entries) and opens the choice with `xdg-open` |
| inline reply | the notifying app | the text goes back only as `NotificationReplied` to that notification; the field is wiped after sending, nothing is stored or copied |
| `yami theme import` | a file or an https link from anyone | a link is fetched with `curl -q`, https only (redirects too), ≤ 3 redirects, ≤ 64 MB, 30 s, into a fresh 0700 folder, and must be a theme (`kind: theme`), never a full file; only look keys (palette, effects, fonts, bar, widgets, dock look, gaps, cursor) and the wallpaper picture (saved as a plain file under `~/.local/share/yami/wallpapers`, name stripped of any path); never keybindings, commands, scripts or the update source. Before any import everything it may replace is copied to `~/.local/state/yami/before-import-*.json` (the same format, the last five kept; `yami import FILE --yes` puts it back) |
| `yami import` | your own backup | as above plus every other setting; custom keybindings, `niri/user.kdl` and bar scripts are listed and written only with `--yes`; paths must be plain and relative inside `~/.config` (`..` and absolute paths refused); `updateRepo` and `updateVerify` are never imported |
| `yami report` | you, for an issue | nothing is sent; lines with password, token, secret or key names are blanked, the home path, user and host name replaced, where you live (night light, weather), your servers and device names hidden; the archive is meant to be read before it is attached |
| phone (yami-connect: UDP 1716, TCP 1716–1764, files on 1739–1764) | devices on the same network | only private addresses (home and office ranges, link-local, Tailscale's 100.64/10); one connection per address in half a second; at most 16 handshakes at once each way; the first line ≤ 8 KB and within 5 s; TLS 1.2 or newer with a certificate on both sides (the system OpenSSL), no renegotiation or compression inside a connection; a device that is not paired can only ask to pair (its lines are capped at 64 KB, a paired one's at 4 MB): anything else is answered «not paired»; at most two such requests are on screen at once, and an address that was refused or let the request expire waits a minute. Names and types from devices lose control and direction characters before they are shown or printed. Pairing needs your «accept» and the same 8-character code on both screens (SHA-256 of both public keys and the time); after that the device is known by its certificate only, and one coming with another certificate is refused, file connections included. A paired phone can send files into the download folder (path parts, control and direction characters stripped, nothing overwritten, `.part` until complete, refused when it would not fit, data only from the transfer ports; opened by themselves only when `openReceived` is on and they are pictures, video, music or PDF, and «open» on a shortcut, script, program, web page or a file without an extension shows it in its folder instead), text and links (a link opens only when it is http or https on one line: never `mailto:`, whose `attach=` some mail programs follow, nor `file:` or an app's scheme), the clipboard, control the players and the volume (an output name that looks like an option of `pactl` is refused), mount its files over sshfs (user, path and port checked before they reach the command), run the commands listed in `connect.json` and play the «find me» sound, each only while its switch is on; nothing else runs |
| `$XDG_RUNTIME_DIR/yami-connect.sock` | processes of the same user | socket mode 0600, peer UID checked (`SO_PEERCRED`); the keys and the paired devices live in `~/.local/share/yami/connect` (0700, the key 0600) |
| backups | your own files, a file you pick | `~/.local/share/yami/backups` (0700, files 0600); a restore first saves the current state as «before import», so it can be undone; a copy from that folder (or a «before import» one) comes back whole, a file picked from elsewhere (settings → backups → «restore from a file…», `yami backup restore PATH`) comes back without custom keybindings, `niri/user.kdl` and bar scripts, and the message names what was left out (`yami import FILE --yes` after reading the file brings them); the phone's keys and passwords never go into a backup |
| shell-owned processes | the user's settings | wlsunset (night light) is started with fixed arguments; it and the music, sound and visualizer helpers (playerctl, pactl, parec) carry `PR_SET_PDEATHSIG`, so none outlives the shell or a restart |

## Installer

- Runs as the user; `sudo`/`doas` only for packages, services and the login screen. Nothing else of
  the system: no driver environment, module
  options or initramfs, no capability on a binary (yami-niri's realtime priority is the user's
  call, `yami-niri.sh status` says how).
- Modules: each one is fetched at the tag named in `modules.lock`, and its signature is checked
  against `keys/allowed_signers` of the installed version before anything is built. The tag is taken by
  its full name and the build runs from the commit the checked tag points at, so a branch of the
  same name cannot stand in for it.
- Downloads: the repository itself (git over HTTPS), rustup when the distro's Rust is too old
  (`https` only, TLS 1.2+), Monocraft at a pinned version checked against its SHA-256. niri and
  smithay are fetched at pinned commits, the patches come from this repository.
- One root shell for all root steps (one password); its pipes are reachable by the user's own
  processes through `/proc`, so it lives only through those steps, which all come before the build:
  it is closed before cargo runs the build scripts of the crates.
- `bash <(curl …)` runs code from the network: read `install.sh` first if you do not trust the
  source; `--dry-run` shows the plan.

## Updates

- The updater works in its own clone (`~/.local/share/yami/src`), runs git without prompts
  (`GIT_TERMINAL_PROMPT=0`, hooks off) and with a stall timeout; tags are fetched without
  `--force`, so a tag rewritten on the server does not replace one already seen.
- Signatures: the trusted keys are `keys/allowed_signers` of the version that is already
  installed, built into the program itself (trust on first install, like the install itself), so
  they do not depend on what the updater's clone holds. Once that file holds keys, a
  release whose tag is unsigned or signed by another key is refused (`updateVerify` `auto`), so
  someone who gains push access to the repository still cannot ship an update. A signature only
  counts with a matching principal (`gpg.minTrustLevel=fully`, and «No principal matched» is
  refused even where an old git would exit 0). Releases are cut
  with `tools/release.sh`, which signs every tag it makes (the shell's, each module's, yami-px's) and
  the checksums, and stops when one of the signatures does not check out against that file.
- Ready binaries: a release's archive is used only when `SHA256SUMS.sig` checks out against
  `keys/allowed_signers` of the tag being installed (namespace `yami-release`) and the archive
  matches its own line in `SHA256SUMS`; a missing or foreign signature stops the install before anything changes.
- Installing: `install.sh --update` from the new tree as the user, no sudo; the previous binaries
  are kept for `yami update rollback`. A game in focus postpones the shell restart.
- Private or public repository: the same HTTPS URL. While it is private, git uses the user's
  credential helper (`gh auth login`); publishing the repository needs no change on clients.

## Known trade-offs

- The login screen's look folder `/var/lib/yami-greet/look` belongs to the installing user so the
  palette and wallpaper can follow the shell; what it holds only changes how the login screen
  looks. On a machine shared with untrusted users, make it root-owned: the login screen then keeps
  the look it has.
- The lock screen's PAM service file lives in the user's state directory: a process running as
  the user could weaken it, but such a process already controls the session.
- Clipboard history (cliphist) skips entries password managers mark as secret
  (`x-kde-passwordManagerHint`, wl-clipboard's `CLIPBOARD_STATE=sensitive`); anything else copied
  is stored until deleted (`Mod+V`, `Del`). Pinned entries are copies in `~/.local/share/yami-clip`
  (0700); image previews are decoded in memory only.

## Install count

yami has no telemetry: the shell never reports anything, and updates are a `git fetch` of the
public repository. The «installs» badge in the README counts one thing: after an install has finished, the
installer asks GitHub for a one-line file, `yami-installs.txt`, on the fixed `installs` release, **once per machine**,
and throws the answer away. GitHub counts downloads of release files; `.github/workflows/stats.yml` adds those
counts up daily and writes the badge to the `stats` branch.

- The request carries nothing about you or the machine: no id, no version, no settings, a fixed
  User-Agent `yami`. GitHub sees what it sees on any download (your IP address), as with the `git clone`
  the installer already does.
- It runs in the background with a short timeout: it cannot delay the install or make it fail.
- Once means once: a marker `~/.local/state/yami/counted` keeps later updates silent. Machines
  installed before the counter are counted once, on their next update. A failed install is not counted.
- Opt out: `install.sh --no-count`, `YAMI_NO_COUNT=1` or the common `DO_NOT_TRACK=1` in the environment: no request is
  made at all (also skipped in CI and `--dry-run`). Creating the marker file by hand does the same.
- It counts installs, not people and not active machines: a reinstall after deleting
  `~/.local/state/yami` counts again, an uninstall does not subtract.
