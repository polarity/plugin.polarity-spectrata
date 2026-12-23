---
applyTo: '**/*.rs'
---
# Rust File Instructions

- Treat `plugin/` as the shipped product and `framework/` as vendored support code.
- Keep local NIH-plug dependencies on `framework/...` paths; do not reintroduce registry or sibling-repo paths.
- Preserve the audio-thread contract: no allocations, locks, file I/O, or other blocking work in `process()` paths.
- Avoid changing serialized parameter IDs or enum variant meaning unless preset compatibility is handled deliberately.
- Keep GUI responsibilities split cleanly: VIZIA layout in `editor.rs`, widget styling in `theme.css`, and NanoVG-only colors in `theme.rs`.
- Prefer small helper functions over repeated `unsafe` UI boilerplate, but do not change stable behavior just to remove `unsafe`.
- For substantive Rust changes, verify with `cargo build -p polarity_spectrata`.
- If debugging uncovers a non-trivial repository-specific problem, add a short note to `DEV_NOTES.md`.
