# Spectrata

Spectrata is an FFT-based spectral compressor built on top of a
vendored NIH-plug snapshot. The repository is organized as a plugin project
first: the product crate lives in `plugin/`, and the framework crates it
depends on live in `framework/`.

The current plugin feature set is intentionally focused on three compressor
modes:

- Pink Noise
- Sidechain Matching
- Sidechain Compression

An additional [static spectral EQ](docs/gui.md#static-eq-editing) provides eight
bands with bell, notch, low/high cut and low/high shelf filters. Freeze and IR export
include the combined compressor and EQ response.

Spectrata is a separate product derived from Polarity SC Dark. Install both
side by side. Keep SC Dark installed for existing sessions. Spectrata uses
separate preset and theme folders and does not migrate old settings.

| Format | Stable identifier |
| --- | --- |
| CLAP | `de.polarity-music.spectrata` |
| VST3 | `7BAD6DBC353940BBBEEFDF2BCCB5ECB8` (canonical class ID) |
| AUv2 | `aufx:Sptr:Pola` |

[Interface design](docs/design/Spectrata.figcraft) · [Preview](docs/design/spectrata-threshold.png)
The Studio Glass editor includes output metering, optional automatic gain
compensation and clipping, and peak-checked MAX-S normalization.

## Downloads

Open the [Spectrata builds](https://github.com/polarity/plugin.polarity-spectrata/actions/workflows/build.yml)
while signed in to GitHub. Select a successful run and download your platform
under **Artifacts**. Extract the archive and follow the included README.

Each build includes CLAP, VST3 and a standalone app for Windows x86-64,
Linux x86-64 or universal macOS (Intel and Apple Silicon). macOS also includes
AUv2. These development builds are unsigned on Windows and ad-hoc signed
on macOS, without notarization.

## Repository Layout

| Path | Purpose |
| --- | --- |
| `plugin/` | Spectrata crate: DSP, GUI, entry points, assets |
| `framework/nih_plug/` | Vendored NIH-plug core framework crate |
| `framework/nih_plug_derive/` | Vendored NIH-plug derive macros |
| `framework/nih_plug_vizia/` | Vendored VIZIA integration used by the plugin |
| `framework/nih_plug_xtask/` | Vendored bundling/tooling library |
| `framework/xtask/` | `cargo xtask` entry point |
| `framework/cargo_nih_plug/` | Optional `cargo nih-plug` wrapper |
| `docs/` | Project-specific technical notes |


## Build

After installing [Rust](https://rustup.rs/), bundle the plugin with:

```shell
rustup run stable cargo xtask bundle polarity_spectrata --release
```

Artifacts are written to `target/bundled/`.

macOS builds can also package a self-contained AUv2 `.component` through the
CLAP wrapper. See [AUv2 build and validation](docs/au-v2.md) for local commands
and current verification limits. The macOS CI job includes universal AUv2
packaging and `auval` validation before uploading artifacts.

### Build and install on Windows

Close your DAW and the standalone, open **PowerShell as Administrator**, and run
this command from the repository root:

```powershell
.\build-install.ps1
```

If your PowerShell execution policy blocks local scripts, use:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\build-install.ps1
```

The [installer script](build-install.ps1) builds with the stable Rust toolchain
in release mode, then overwrites the system-wide CLAP file and complete VST3
bundle under `C:\Program Files\Common Files\CLAP` and
`C:\Program Files\Common Files\VST3`. It stops on build errors or missing
artifacts and verifies both installed binaries with SHA-256 hashes. Restart
your DAW afterward. Rust/rustup and the Windows C++ build tools must already be
installed.

Use `.\build-install.ps1 -WhatIf` to preview the action without building or
installing. The script also works when invoked by its full path from another
directory.

To build just the plugin crate:

```shell
rustup run stable cargo build -p polarity_spectrata
```

To run the standalone binary:

```shell
rustup run stable cargo run -p polarity_spectrata --bin polarity_spectrata_standalone --release
```

## Color Themes

Open Settings using the gear in the header to customize eight color roles.
Preview changes locally, confirm with OK, or use Load theme…, Save theme as…
and Reset colors. Confirmed colors apply to every instance of this plugin.
See [Theming](docs/theming.md) for the portable JSON format and configuration path.

## GUI Development

The plugin theme lives at `plugin/src/editor/theme.css`. Run the standalone
with the `hot-reload` feature to load this CSS from disk and automatically
reload it when the file changes:

```shell
rustup run stable cargo run -p polarity_spectrata --bin polarity_spectrata_standalone --features hot-reload
```

## Notes

- All vendored NIH-plug crates live under `framework/` because I like it.
- `bundler.toml` is intentionally scoped to this single plugin.
