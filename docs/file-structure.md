# Spectrata - File Structure

## Source Tree

```text
plugin/
|-- Cargo.toml
`-- src/
    |-- main.rs
    |-- lib.rs
    |-- analyzer.rs
    |-- compressor_bank.rs
    |-- curve.rs
    |-- dry_wet_mixer.rs
    |-- frozen_ir.rs
    |-- editor.rs
    `-- editor/
        |-- analyzer.rs
        |-- export_ir_button.rs
        |-- theme.css
        `-- theme.rs
```

The repository is plugin-first. Vendored NIH-plug support crates live in
`framework/`, but this document focuses on the shipped plugin crate in
`plugin/`.

## Per-File Roles

| File | Role | Key public types | Imported by |
| --- | --- | --- | --- |
| `main.rs` | Standalone binary entry | - | - |
| `lib.rs` | Core plugin, params, `Plugin` impl, STFT callbacks | `SpectralCompressor`, `SpectralCompressorParams`, `GlobalParams` | `main.rs`, `editor.rs` |
| `analyzer.rs` | Audio-to-GUI analyzer transfer container | `AnalyzerData` | `lib.rs`, `compressor_bank.rs`, `editor/analyzer.rs` |
| `compressor_bank.rs` | Per-bin compression, threshold modes, freeze snapshots | `CompressorBank`, `CompressorBankParams`, `ThresholdParams`, `ThresholdMode`, `CompressorParams` | `lib.rs`, `editor.rs` |
| `curve.rs` | Quadratic threshold curve plus editable node offsets | `CurveParams`, `Curve` | `compressor_bank.rs`, `editor/analyzer.rs` |
| `match_curve.rs` | Cumulative allocation-free learning and revisioned snapshot handoff | `MatchCurveRuntime`, `MatchCurveMeter`, `MatchCurveFit` | `compressor_bank.rs`, `editor.rs` |
| `signal_focus.rs` | Spectral prominence and tonal/noise gain selection | `SignalFocus`, `FocusTiming` | `lib.rs`, `compressor_bank.rs`, `transient_focus.rs` |
| `transient_focus.rs` | Temporal onset detection and sustain/transient gain selection | `TransientFocus` | `lib.rs`, `compressor_bank.rs` |
| `dry_wet_mixer.rs` | Latency-compensated dry/wet blend | `DryWetMixer`, `MixingStyle` | `lib.rs` |
| `frozen_ir.rs` | Frozen compressor curve to WAV impulse response export | `FrozenIrData` | `lib.rs`, `editor.rs`, `editor/export_ir_button.rs` |
| `editor.rs` | VIZIA editor entry point and layout | `Data`, `default_state()`, `create()` | `lib.rs` |
| `editor/layout.rs` | Explicit control groups, footer, zoom menu and contained hover help | `build()` | `editor.rs` |
| `editor/mix_knob.rs` | Host-backed rotary and numeric controls | `Dial` | `editor.rs` |
| `editor/studio.rs` | Logo, output controls, normalization, meters and analyzer legend | `header()`, `legend()` | `editor.rs` |
| `editor/bands.rs` | EQ band selection, filters and capture controls | `deck()`, `tools()` | `editor.rs` |
| `output.rs` | Output processing and editor telemetry | `Output`, `AutoGain` | `lib.rs` |
| `editor/strip_slider.rs` | Thin track, thumb and separate numeric entry using host gestures | `StripSlider` | `editor/layout.rs` |
| `editor/analyzer.rs` | Spectrum and gain-reduction canvas widget | `Analyzer` | `editor.rs` |
| `editor/export_ir_button.rs` | Save dialog and IR export button | `ExportIrButton` | `editor.rs` |
| `editor/theme.rs` | NanoVG analyzer colors derived from the live palette | - | `editor/analyzer.rs` |
| `editor/palette.rs` | Portable theme data, validation and color derivation | `Palette`, `ThemeFile` | GUI modules |
| `editor/settings.rs` | Color settings overlay, picker and live styles | - | `editor.rs`, `layout.rs` |
| `editor/theme_service.rs` | Editor-owned theme I/O, notifications and synchronization | - | `settings.rs` |
| `editor/theme.css` | VIZIA CSS theme | - | `editor.rs` |

## Module Dependency Graph

```mermaid
graph TD
    main["main.rs"] --> lib["lib.rs"]
    lib --> analyzer["analyzer.rs"]
    lib --> compressor_bank["compressor_bank.rs"]
    lib --> curve["curve.rs"]
    lib --> dry_wet_mixer["dry_wet_mixer.rs"]
    lib --> frozen_ir["frozen_ir.rs"]
    lib --> editor["editor.rs"]
    compressor_bank --> analyzer
    compressor_bank --> curve
    compressor_bank --> frozen_ir
    editor --> lib
    editor --> compressor_bank
    editor --> frozen_ir
    editor --> editor_analyzer["editor/analyzer.rs"]
    editor --> export_ir_button["editor/export_ir_button.rs"]
    editor_analyzer --> analyzer
    editor_analyzer --> curve
    editor_analyzer --> theme_rs["editor/theme.rs"]
    export_ir_button --> frozen_ir
    editor -.->|include_style!| theme_css["editor/theme.css"]
```

## Key Structural Notes

### `editor/` is declared from `editor.rs`

`plugin/src/editor.rs` declares submodules with `mod analyzer;`,
`mod export_ir_button;`, and `pub mod theme;`. Rust
resolves those to `plugin/src/editor/*.rs`; there is no `editor/mod.rs`.

### `lib.rs` is the library crate root

`plugin/src/main.rs` imports `SpectralCompressor` from the library target, so
the plugin type and its parameter types remain defined in `plugin/src/lib.rs`.

### `AnalyzerData` is intentionally large

`AnalyzerData` stores inline arrays sized to `MAX_WINDOW_SIZE / 2 + 1`. That
makes triple-buffer swaps relatively large, but it avoids heap allocation in the
audio thread.

### Parameter construction depends on `CompressorBank`

`SpectralCompressorParams::new()` takes a `&CompressorBank` because several
parameter callbacks capture dirty flags owned by the bank. The bank must exist
before the params are created.
