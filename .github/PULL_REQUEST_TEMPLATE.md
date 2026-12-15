## Summary
- What changed and why?
- Related issue (if any): Closes #

## Visual verification (if UI changed)
Attach `yami-shell shot <target>` before/after PNGs if applicable.

## Checklist
- [ ] `tools/check.sh --fast` passes (zero warnings, unit tests, `check-i18n`, `check-docs`, `shot --fit` across all 8 languages)
- [ ] `cargo clippy --workspace --all-targets --manifest-path shell/Cargo.toml -- -D warnings` is clean
- [ ] Any new user-facing text has translations in `shell/src/i18n.rs` and `i18n_*.rs`
- [ ] Any user-facing docs (`README`, `CHANGELOG`, `docs/*`) updated in both English and Russian (`*.ru.md`)
