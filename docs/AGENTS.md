# Agents Guide

This repository is organized as a plugin project with a vendored NIH-plug
framework underneath it. Treat `plugin/` as the main product and `framework/`
as supporting infrastructure.

## Project overview

Spectrata is an FFT-based spectral compressor with additional spectral
effects and a dark VIZIA GUI. The repo vendors only the NIH-plug crates needed
to build and package this plugin.

## Repository structure

| Directory | Description |
| --- | --- |
| `plugin/` | The Spectrata crate |
| `framework/nih_plug/` | Core NIH-plug framework crate |
| `framework/nih_plug_derive/` | Derive macros for `Params`, `Enum`, and related traits |
| `framework/nih_plug_vizia/` | VIZIA GUI integration |
| `framework/nih_plug_xtask/` | Bundling/tooling library |
| `framework/xtask/` | `cargo xtask` entry point |
| `framework/cargo_nih_plug/` | Optional cargo subcommand wrapper |
| `docs/` | Project-specific technical documentation |

## Workspace rules

- The root `Cargo.toml` is a virtual workspace manifest.
- The active plugin crate is `plugin/` with package name `polarity_spectrata`.
- Keep local path dependencies pointing at `framework/...`.
- `bundler.toml` should contain only this plugin unless the repository is
  intentionally expanded again.

## Common commands

Bundle the plugin:

```shell
cargo xtask bundle polarity_spectrata --release
```

List known packages:

```shell
cargo xtask known-packages
```

Build the plugin crate:

```shell
cargo build -p polarity_spectrata
```

Run standalone with CSS hot reload:

```shell
cargo run -p polarity_spectrata --bin polarity_spectrata_standalone --features hot-reload
```

The plugin CSS file is `plugin/src/editor/theme.css`.

## Development notes

- Changes under `framework/` affect vendored NIH-plug behavior for the plugin.
- Shared VIZIA assets live in `framework/nih_plug_vizia/assets/`.
- After structural changes, run `cargo metadata --no-deps`,
  `cargo xtask known-packages`, and `cargo build -p polarity_spectrata`.
- If a debugging session uncovers a non-trivial issue, record it in
  `DEV_NOTES.md` at the repository root.

## Licensing

- Vendored NIH-plug framework crates are ISC-licensed.
- VST3 bindings are GPLv3, so VST3 builds must comply with GPLv3.
- Spectrata is GPL-3.0-or-later. See `plugin/Cargo.toml`.
