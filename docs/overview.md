# Spectrata - Overview

> **Audience:** agents or contributors using this repository as a plugin project
> with a vendored NIH-plug framework underneath it.

This repository uses a plugin-first layout. The shipped crate is `plugin/`, and
the supporting NIH-plug crates live under `framework/`.

## What It Is

Spectrata is an FFT-based, per-bin spectral compressor built with
NIH-plug and VIZIA. The current plugin is intentionally focused on the original
compressor feature set with a static spectral EQ, dark GUI, sidechain support, freeze, and IR
export.

## Documentation routes

| Task | Document |
| --- | --- |
| GUI behavior and settings | [GUI](gui.md) |
| User themes, format and synchronization | [Theming](theming.md) |
| Audio and detector behavior | [DSP pipeline](dsp-pipeline.md) |
| Host parameters | [Parameters](params.md) |
| Recurring issues | [Development notes](DEV-NOTES.md) |

## Key Features

| Feature | Detail |
| --- | --- |
| Per-bin compression | Upwards and downwards compression on each FFT bin |
| Pink Noise mode | Threshold curve includes the pink-noise slope offset |
| Sidechain Matching | Thresholds follow the sidechain spectrum |
| Sidechain Compression | Main input is compressed from sidechain activity |
| Signal Focus | [Noise / All / Tonal selection](dsp-pipeline.md#signal-focus) for both compressor banks |
| Transient Focus | [Sustain / All / Transients selection](dsp-pipeline.md#transient-focus) for both compressor banks |
| Curve Match | [Manual start/stop with live learning and eight logarithmically spaced nodes](gui.md#threshold-curve-learning) |
| Static EQ | [Eight bands with bell, notch, cut and shelf responses](gui.md#static-eq-editing) |
| Freeze | Captures and reuses the current per-bin gain curve |
| IR Export | Exports the frozen compressor curve as an impulse response |
| Real-time analyzer | Live spectrum, gain-reduction overlay, and threshold display |
| Variable window sizes | FFT windows from 64 to 32,768 samples |
| Dry/wet mix | Latency-compensated dry signal blending |
| Delta monitoring | Audition only the processed difference |
| User color themes | [Portable JSON themes and per-plugin global colors](theming.md) |
| CSS hot reload | Tweak the GUI theme from disk during development |

## Cargo Setup

The root `Cargo.toml` is a virtual workspace manifest. The plugin crate lives at
`plugin/Cargo.toml` and depends on vendored framework crates by local path.

## Feature Flags

| Flag | Source | Effect |
| --- | --- | --- |
| `assert_process_allocs` | `nih_plug` | Panics on allocations inside `process()` in debug builds |
| `standalone` | `nih_plug` | Enables standalone export support |
| `hot-reload` | `polarity_spectrata` | Reads `plugin/src/editor/theme.css` from disk at runtime |

## Architecture Sketch

```text
AudioIn
  -> DryWetMixer::write_dry()
  -> StftHelper::process_overlap_add[_sidechain]()
  -> process_stft_main()
     1. Window input
     2. FFT to complex domain
     3. Run CompressorBank
     4. Publish analyzer data when the editor is open
     5. Inverse FFT
     6. Window output
  -> DryWetMixer::mix_in_dry()
  -> AudioOut
```

Analyzer and frozen IR data are published from the audio thread through triple
buffers and read by the GUI without blocking the processing path.

## Design Choices Worth Keeping

1. Pre-allocate DSP buffers and FFT plans up front.
2. Use atomics for simple audio-thread-to-GUI shared state.
3. Use triple buffers for analyzer and frozen IR snapshots.
4. Keep GUI theming split between CSS (`theme.css`) and NanoVG constants (`theme.rs`).
5. Preserve the plugin-first repo layout when adding project docs or tooling.
