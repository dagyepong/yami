# Contributing to yami

Thanks for taking an interest in **yami**!

## Philosophy

- **Zero toolkits, native pixels.** The shell and its services render directly in Rust to Wayland shared memory (`yami-px`). Avoid launching external GTK/Qt windows when the feature belongs natively inside the shell.
- **Minimal dependencies and low RAM.** Keep `shell/Cargo.lock` lean and avoid background polling when event-driven APIs (`pactl subscribe`, D-Bus signals, `inotify`, compositor IPC) exist.
- **Compositor-friendly.** niri is yami's primary home, Hyprland joins with one line, and sway/wlroots work cleanly with the compositor's own windows.

## Building & Checking

Install the pixel fonts locally so offscreen layout tests (`shot --fit`) measure the exact glyphs:

```sh
mkdir -p ~/.local/share/fonts && cp fonts/*.ttf ~/.local/share/fonts/ && fc-cache -f
```

Run the full QA/check suite before opening a PR:

```sh
tools/qa.sh
# or for the full installer dry-run matrix too:
tools/check.sh
```

### Visual verification without Wayland

Render key panels across niri, Hyprland, and `yami-agents` (`yami` + `plain`) with a manifest:

```sh
tools/qa.sh --visual /tmp/yami-qa
```

Or render specific targets offscreen to PNG:

```sh
shell/target/release/yami-shell shot settings:sound settings:net popup:control --lang en -o /tmp/shots
```

Add `--fit` to check for clipped or overlapping text in any language.

## Translations & Documentation

- UI strings in Rust source are written in Russian and mapped to English in `shell/src/i18n.rs` (and to `pt-BR`, `es`, `de`, `fr`, `uk`, `pl` in `shell/src/i18n_*.rs`), or formatted with `tf!(ru, en, pt, args...)`.
- User documentation (`README.md`, `CHANGELOG.md`, `docs/*.md`) has Russian twins (`*.ru.md`) kept in lockstep by `yami-dev check-docs`.
