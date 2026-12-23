# Spectrata - Improvement Notes

This file tracks current technical improvement ideas for the trimmed
compressor-only plugin. Keep historical debugging notes in `DEV_NOTES.md`.

## Current Baseline

- One shipped plugin crate: `plugin/`.
- One threshold enum with three serialized IDs: `"internal"`, `"sidechain"`,
  and `"sidechain_compress"`.
- One DSP processor family: `CompressorBank`.
- Freeze and IR export are part of the compressor workflow and should remain
  supported by all current modes.

## Candidate Improvements

### Parameter ID Regression Checks

Structural parameter changes can break saved DAW sessions. Add a lightweight
test or generated snapshot that records the public parameter IDs exposed by
`SpectralCompressorParams`.

Acceptance target:

- The snapshot includes global, threshold, upwards, and downwards compressor IDs.
- The snapshot confirms the mode enum only exposes the three current serialized
  IDs.
- Intentional ID changes require updating the snapshot in the same commit.

### Editor Helper Cleanup

`editor.rs` still uses repeated `GenericUi::new_custom()` patterns for rows and
labels. Extracting small helpers for labeled rows could reduce noise without
changing the GUI layout.

Acceptance target:

- Keep the same visible layout and CSS classes.
- Keep the current `ParamSlider` / `GenericUi` behavior.
- Avoid introducing dynamic section rebuilds for slider-heavy UI.

### Analyzer Data Size

`AnalyzerData` uses fixed inline arrays sized to `MAX_WINDOW_SIZE / 2 + 1`.
This avoids audio-thread allocation, but every triple-buffer slot is large.
Consider whether a compact fixed-capacity wrapper would reduce copying while
preserving allocation-free processing.

Acceptance target:

- No heap allocation in the audio callback.
- Analyzer reads remain simple and lock scope stays short.
- Window size changes remain allocation-free during processing.

### Freeze Export UX

The export button depends on a valid frozen compressor snapshot. Consider making
the disabled/ready state more explicit in the GUI copy.

Acceptance target:

- Freeze still controls snapshot lifetime.
- Export remains unavailable until a valid frozen snapshot exists.
- Error and success messages stay short enough for the existing layout.

## Maintenance Checks

After structural edits, run:

```shell
cargo metadata --no-deps --format-version 1
cargo xtask known-packages
cargo build -p polarity_spectrata
```
