# Spectrata - Parameters

## Hierarchy

```text
SpectralCompressorParams (#[derive(Params)])
|
|-- #[persist = "editor-state"]
|   Arc<ViziaState>
|
|-- #[nested(group = "global")]
|   Arc<GlobalParams>
|
|-- #[nested(group = "threshold")]
|   Arc<ThresholdParams>
|
`-- #[nested(group = "compressors")]
    CompressorBankParams
    |-- #[nested(id_prefix = "upwards",   group = "upwards")]   Arc<CompressorParams>
    |-- #[nested(id_prefix = "downwards", group = "downwards")] Arc<CompressorParams>
    |-- Upwards Gate Threshold
    `-- Upwards Gate Knee
```

`CompressorBankParams` is constructed directly instead of wrapped in an `Arc`
because its constructor attaches parameter callbacks that clone dirty flags from
the compressor bank.

## GlobalParams

The root parameter object also saves `manual-bpm` as a persistent field (default
120 BPM). It adds no automatable parameter. See
[Musical timing and ratio precision](gui.md#musical-timing-and-ratio-precision)
for tempo fallback, note shortcuts and the editor-only ratio travel curve.

| `#[id]` | Display name | Type | Default | Range | Unit | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| `"sp_auto"` | Auto Gain | Bool | off | on/off | — | Relearn after changes to the processing settings |
| `"sp_clip"` | Output Clip | Bool | off | on/off | — | Hard clip at ±1 after mixing |
| `"sp_target"` | Normalize Target | Float | -14 | -36 to -1 | LUFS | 0.1 LU steps |
| `"output"` | Output Gain | Float | 0 dB | -50 to +50 dB skewed | dB | Stored as linear gain |
| `"bypass"` | Bypass | Bool | false | - | - | Skips compressor processing while keeping Output Gain active |
| `"dry_wet"` | Mix | Float | 100% | 0 to 1 linear | % | Smoothed 15 ms linear |
| `"stft_window"` | Window Size | Int | 2048 | orders 6 to 15 | - | Displayed as power of two |
| `"stft_overlap"` | Window Overlap | Int | 16x | orders 2 to 5 | - | Displayed as power of two |
| `"attack"` | Attack | Float | 150 ms | 0 to 10,000 ms skewed | ms | Applies to both compressor banks |
| `"release"` | Release | Float | 300 ms | 0 to 10,000 ms skewed | ms | Applies to both compressor banks |
| `"compressor_freeze"` | Freeze | Bool | false | - | - | Captures and reuses the current per-bin compressor gain curve |

## ThresholdParams

| `#[id]` | Display name | Type | Range | Notes |
| --- | --- | --- | --- | --- |
| `"tresh_global"` | Global Threshold | Float | dB skewed | Typo in ID is intentional for preset compatibility |
| `"thresh_center_freq"` | Center Frequency | Float | Hz log | Center of the threshold curve polynomial |
| `"thresh_curve_slope"` | Curve Slope | Float | linear | `slope` coefficient in the quadratic |
| `"thresh_curve_curve"` | Threshold Curve (Bend in GUI) | Float | -48 to +48, symmetrical skew | Default 0; dB/oct squared; positive values produce a V-shaped curve; learned by Curve Match |
| `"thresh_mode"` | Mode | Enum | 3 variants | See table below |
| `"thresh_sc_link"` | SC Channel Link | Float | 0 to 1 linear | Sidechain channel mixing |
| `"gain_smoothing"` | Smoothing | Float | 0 to 1 linear | Smooths gain differences across frequency |
| `"signal_focus"` | Signal Focus | Float | -1 to +1 linear | Default 0 (All); -1 Noise, +1 Tonal; both compressor banks |
| `"transient_focus"` | Transient Focus | Float | -1 to +1 linear | Default 0 (All); -1 Sustain, +1 Transients; both compressor banks |

Slope and Bend use dB/oct and dB/oct². For a signed distance of `x` octaves,
the effective slope contributes `slope * x` and Bend contributes `bend * x²`.
Spectrata applies this correction to all states. Earlier development presets
may sound different at the same parameter values.

Bend retains its original ID and persisted value for old projects and presets.
It is exposed in both the custom editor and generic host parameter editors.
The expanded range preserves plain saved values (for example, +24 stays +24),
but existing normalized host automation or modulation may produce different
values. No migration of host automation is performed.
Curve Match learns Level, Bend and all eight existing node parameters; it adds
no persisted parameters. See [Threshold Curve learning](gui.md#threshold-curve-learning).

Signal Focus is host-automatable and saved as a regular parameter. Older projects
without this ID retain the default All behavior. Display values are `All`,
`Noise 0 to 100%`, and `Tonal 0 to 100%`; text entry also accepts `noise`, `tonal`,
or a numeric value in the parameter's -1 to +1 range. Double-click/Ctrl-click
reset follows the standard parameter slider behavior.

The focus follows the main input in Pink Noise and Sidechain Matching, and the
channel-linked sidechain in Sidechain Compression. It scales positive and
negative gain changes after Smoothing. The component selection follows the same
Attack/Release times as the compressor; pitch movement is not a Noise criterion. See [Signal Focus](dsp-pipeline.md#signal-focus)
for detector behavior, timing, and Freeze interaction.

Transient Focus is host-automatable and persisted independently of Signal Focus.
Older projects default to All. Display/text entry uses `All`, `Sustain`,
`Transients`, their percentages, or a numeric -1..+1 value. The default reset is
All. Existing Attack/Release shape component selection and compression; internal
onset detection has fixed time constants. See
[Transient Focus](dsp-pipeline.md#transient-focus) for threshold semantics,
source/link behavior, combined masking and limitations.

## ThresholdMode Variants

| Enum variant | Param `#[id]` | Display name | Behavior |
| --- | --- | --- | --- |
| `Internal` | `"internal"` | Pink Noise | Threshold curve gets the -3 dB/oct pink-noise slope offset |
| `SidechainMatch` | `"sidechain"` | Sidechain Matching | Thresholds and knee values are multiplied by the sidechain spectrum |
| `SidechainCompress` | `"sidechain_compress"` | Sidechain Compression | Main input is compressed using sidechain-derived envelopes |

## CompressorParams

Both `upwards` and `downwards` fields are `Arc<CompressorParams>` nested with an
`id_prefix`. The prefix is prepended with a `:` separator, giving the final
serialization IDs shown below.

| Local `#[id]` | Upwards full ID | Downwards full ID | Display name | Range |
| --- | --- | --- | --- | --- |
| `"threshold_offset"` | `"upwards:threshold_offset"` | `"downwards:threshold_offset"` | Threshold Offset | dB skewed |
| `"ratio"` | `"upwards:ratio"` | `"downwards:ratio"` | Ratio | skewed; 1.0 = bypassed |
| `"high_freq_rolloff"` | `"upwards:high_freq_rolloff"` | `"downwards:high_freq_rolloff"` | High-Freq Rolloff | 0 to 1 linear |
| `"knee"` | `"upwards:knee"` | `"downwards:knee"` | Knee Width | dB linear |

The upwards bank also has two dedicated noise-floor controls on `CompressorBankParams`:

| `#[id]` | Display name | Default | Range | Behavior |
| --- | --- | --- | --- | --- |
| `"upwards_gate_threshold"` | Upwards Gate Threshold | -36 dB | -100 to 0 dB | Suppresses only upward gain below the per-bin detector level |
| `"upwards_gate_knee"` | Upwards Gate Knee | 36 dB | 0 to 36 dB | Smoothly blends upward gain from off to fully active around the gate threshold |

The gate is not an expander and does not mute audio. It leaves the input unchanged below the
threshold, then fades in only the gain that the upwards compressor would add. In Sidechain
Compression mode, the gate follows the same sidechain-derived detector envelope as the compressor.

`high_freq_ratio_rolloff` logarithmically reduces the compression ratio at high
frequencies relative to `HIGH_FREQ_RATIO_ROLLOFF_FREQUENCY = 22,050 Hz`. This
frequency is fixed to prevent ratio values changing with sample rate.

## Mode Identity Cross-Reference

| UI area | Param group | CSS class | Column title color | Analyzer overlay | Analyzer threshold |
| --- | --- | --- | --- | --- | --- |
| Upwards compressor | `"compressors"` / upwards | `upwards-col` | `#6ac8d8` | `ANALYZER_GR_UPWARDS` | `ANALYZER_THRESHOLD_UPWARDS` |
| Downwards compressor | `"compressors"` / downwards | `downwards-col` | `#e6b23a` | `ANALYZER_GR_DOWNWARDS` | `ANALYZER_THRESHOLD_DOWNWARDS` |

## Common Formatter Patterns

```rust
// Float stored as linear gain, displayed as dB
.with_value_to_string(formatters::v2s_f32_gain_to_db(2))
.with_string_to_value(formatters::s2v_f32_gain_to_db())

// Percentage [0, 1] -> "0%" .. "100%"
.with_value_to_string(formatters::v2s_f32_percentage(0))
.with_string_to_value(formatters::s2v_f32_percentage())

// Integer power-of-two, e.g. order 11 -> "2048"
.with_value_to_string(formatters::v2s_i32_power_of_two())
.with_string_to_value(formatters::s2v_i32_power_of_two())
```

## Attribute Summary

| Attribute | Purpose |
| --- | --- |
| `#[persist = "key"]` | Serializes a non-param field such as `Arc<ViziaState>` alongside params |
| `#[nested(group = "name")]` | Groups a sub-`Params` struct and prefixes all serialized param IDs with `"name:"` |
| `#[nested(id_prefix = "pfx", group = "grp")]` | Also prefixes nested `#[id]` values with `"pfx:"`; used to reuse `CompressorParams` for upwards and downwards compression |

## Static EQ node parameters

`ThresholdParams.eq_points` adds eight nested parameter slots with suffixes
`_1` through `_8`. Existing IDs and threshold curve preset serialization are
unchanged. Missing EQ parameters in older host states default to disabled.
Like threshold nodes, these parameters are persisted but hidden from generic
parameter lists and the host automation list.

| ID stem | Default | Range |
| --- | --- | --- |
| `eq_shape` | Bell | Bell, Notch, Low Cut, High Cut, Low Shelf, High Shelf |
| `eq_order` | 2 | 1–4 in multiples of 12 dB/oct |
| `eq_mute` | false | boolean |
| `eq_enabled` | false | boolean |
| `eq_frequency` | 1000 Hz | 30-22000 Hz |
| `eq_gain` | 0 dB | -30 to +30 dB |
| `eq_q` | 1 | 0.1-40 |

The editor uses balanced host parameter gestures for node creation, dragging,
removal and Q wheel edits. The Threshold/EQ edit tab is not a host parameter.
