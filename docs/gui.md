# Spectrata - GUI

Status: Studio Glass editor, 2026-12-13. Purpose: editor layout,
interaction contracts, and scoped validation.

## Overview

The GUI is built with VIZIA through the vendored
`framework/nih_plug_vizia` integration crate.

- Size: 1360 x 736 logical pixels
- Theme file in the repository: `plugin/src/editor/theme.css`
- Runtime theming mode: `ViziaTheming::Custom`
- Font: bundled JetBrains Mono Regular/Medium in `plugin/assets/fonts/`

## Musical timing and ratio precision

Small buttons above Attack (`1/128`, `1/64`, `1/32`, `1/16`) and Release
(`1/16`, `1/8`, `1/4`, `1/2`) set the existing millisecond parameters once.
The calculation is `240000 / BPM / note denominator`; a half note corresponds
to half a bar in 4/4. Values retain the parameter's 0.1 ms resolution.
Subsequent tempo changes do not retime the parameters. A shortcut outside the
0–10,000 ms range is disabled. These are exponential envelope time constants,
not guaranteed durations until the envelope reaches its endpoint.

The Dynamics panel shows BPM with `HOST` when valid transport tempo is available. When
the host supplies no valid tempo, the field becomes editable (`MANUAL`,
20–400 BPM, default 120). Enter confirms the value. The manual fallback is
saved per instance under the `manual-bpm` persistence key; host tempo is
transient and never overwrites that fallback. Standalone always uses manual BPM;
its wrapper's synthetic transport tempo (120 BPM by default) is ignored by these
controls. Existing projects without the
key start at 120. The audio callback publishes tempo using an atomic store;
the editor checks it every 250 ms and reads it again when a shortcut is used.

Both ratio sliders use an editor-only travel curve, `ratio = 500^(position²)`.
About 47% of the travel covers 1:1–4:1. Shift-drag and Shift-wheel allow finer
changes, arrow keys adjust the slider, and the separate value remains editable.
Reset gestures and CLAP modulation display remain available. The host parameter
IDs, normalized mapping, 1:1–500:1 range, 0.01 steps, saved values and existing
automation are unchanged.

## Static EQ editing

The analyzer toolbar switches between **Threshold** and **EQ** editing. Both
processing layers remain audible in either mode. Threshold editing retains its
existing behavior; EQ mode edits up to eight independent bands. The deck below the
graph lets you select, bypass or delete a band. Choose bell, notch, low/high
shelf or low/high cut. Cuts use 12, 24, 36 or 48 dB/octave. Accumulate holds
the maximum input magnitude per bin until reset or a grid change. The timer
counts processed audio while collecting with the editor open.

Hover near a local maximum of the collected trace to see its frequency.
Drag down to create a bell cut in the first free EQ slot. The frequency
locks to the FFT bin behind the displayed peak. The initial Q follows the
peak bandwidth. Drag distance controls attenuation relative to the gain
axis. A click alone leaves the EQ unchanged. Existing nodes take priority
and a full bank never overwrites a band. Reset capture keeps all EQ edits.

- Away from captured peaks, a left click creates an EQ node. Drag a node to change frequency and gain.
- Right click on a node removes it. The wheel over a node changes Q
  logarithmically (up narrows the band); new nodes start at Q 1.
- EQ nodes use square handles; threshold nodes retain round handles.
- EQ gain uses the existing right-hand Gain dB scale and its Settings range.
  The curve is relative to 0 dB, without the spectrum's visual tilt.
- Each band supports 30 Hz–22 kHz, ±30 dB and Q 0.1–40. Multiple band responses
  add in dB. Display clipping does not limit the actual summed response.
- The inactive EQ curve remains visible when bands exist. Threshold handles
  are hidden during EQ editing. Curve Match only blocks threshold editing.
- Threshold Clear and curve preset files affect the threshold layer only.
  EQ bands are recalled through normal host project/plugin state. The edit tab
  is editor-local and opens on Threshold.

Freeze captures both gain layers; EQ changes become audible after unfreezing.
The gain overlay and frozen IR export include the combined response. Extremely
narrow bands are limited by the current FFT frequency resolution.

## Threshold Curve learning

The Base Shape panel exposes Slope, Center and Bend; the analyzer strip controls
threshold levels. Bend is the
existing bipolar quadratic coefficient, layered underneath the editable nodes.
Its host parameter ID, range, default and saved values are unchanged, and it is
also visible in generic parameter editors.

- **Match** starts cumulative learning and switches to **Stop** with a neutral
  threshold-colored border. The button keeps its size in both states.
- The footer shows `Learning curve` and processed audio time. Learning has no
  automatic duration limit. Paused audio processing leaves the timer waiting.
- New results update the actual parameters, audible processing and analyzer at
  up to 10 Hz. Level, Bend, Center, Slope, node editing and preset actions are
  unavailable during learning. Host automation remains supported.
- **Stop** keeps the last complete result without requiring another audio
  callback. Until the first valid update (at least 100 ms of processed audio),
  the existing curve remains unchanged. Stopping without a valid signal reports
  `Match curve failed: no valid signal.`
- **Clear** ends learning and performs the existing threshold reset. Closing the
  editor, DSP reset, or changing mode, FFT size or sample rate ends learning at
  the last applied result. Stale events cannot overwrite Clear or a new session.
- Each session holds one host automation gesture per learned parameter; Stop,
  Clear, cancellation and editor destruction close every gesture. Learning state
  is transient and is neither saved nor resumed with a project or preset.

A cancellable 100 ms editor event reads revisioned triple-buffer snapshots only
while learning. There is no per-click polling thread. See
[Curve Match analysis](dsp-pipeline.md#curve-match-analysis) for the source and fit.

## Threshold curve presets

Factory presets replace the eight node slots and reset Bend to zero. They
preserve Level, Center and Slope so comparisons retain the user's operating
level and base tilt. User presets restore the complete saved threshold curve,
including these three parameters. Neither type changes mode, ratios, timing,
Signal Focus, Transient Focus or output gain. Previously saved projects retain their parameter
values; revised factory shapes take effect only when selected again.

The profiles are broad threshold offsets relative to the current base curve,
not EQ gains or complete compressor presets. At a given detector level, negative
offsets favor more downward reduction and less upward lift; positive offsets
favor less downward reduction and more upward lift. Ratios, knee, gate, signal
level and mode determine the actual result. Pink Noise adds its existing base
tilt; sidechain modes apply the shape in their existing detector/matching paths.

| Profile | Intended starting point |
| --- | --- |
| Perceptual | Protect sub-bass and extreme highs, with more control around 3.5 kHz. Formerly Equal Loudness; a gentle artistic weighting, not a calibrated ISO 226 contour or listening-level correction. |
| Master Balanced | Subtle broad control; protect low bass and air, slightly favor low-mid and presence control. |
| Master Warm | Protect bass/body and favor downward control of upper mids and highs instead of the old shape's high-frequency protection. |
| Bass Bus | Focus control on roughly 60–220 Hz while protecting the lowest sub-bass and upper harmonics. |
| Drum Bus | Favor control around kick/body and 2.5–6 kHz; protect midrange and air. This does not set transient timing. |
| Pads | Favor low-mid and upper-mid control while preserving air; start with slow timing for sustained material. |
| Lead | Preserve midrange body, focus control near 3.5 kHz and protect air; a starting point for forward synths. |

Set the threshold strip for the source and audition with matched output level. With downward
compression alone, Warm should favor a darker balance than Balanced; with upward
compression active, high-frequency lift is also reduced relative to the old Warm
shape. These are design intentions, not measured listening-test results.
For the scope of calibrated equal-loudness contours, see
[ISO 226:2023](https://www.iso.org/standard/83117.html).

## Entry point

The editor is created from `plugin/src/editor.rs` through
`create_vizia_editor(...)`. That setup:

1. Registers the fonts used by the plugin.
2. Loads `src/editor/theme.css` inside the plugin crate.
3. Installs the live palette model and builds the root layout.

`ViziaState` is persisted with plugin state, so editor size and scaling survive
between sessions.

## Development-build responsiveness

The dev profile optimizes external dependencies and the GUI integration crates,
with light optimization and debug symbols for product code. NIH-plug's debug
allocation guard remains enabled through an explicit `assert_no_alloc` exception.
The test and release behavior must retain their existing audio-safety checks.

VIZIA rematches the editor stylesheet on hover. On Windows at 100% with the dummy
audio backend, an unoptimized dev build spent about 170–180 ms in this step;
the optimized dependency chain takes about 4–5 ms, with affected frames around
6–8 ms in the same instrumented interaction. These are local timings, not a
cross-host input-to-display guarantee. Tooltip timing is independent of highlight
painting. Partial optimization of VIZIA alone still left roughly 100 ms stalls.
Release build settings are unchanged. See the dated hover-latency entry in
[development notes](DEV-NOTES.md) for the measurement and validation scope.

## Layout

The 1360 x 736 editor uses a full-width 80-point header, a 24-point footer
and three equal panels below the analyzer. The header includes the Spectrata
mark, curve presets, Settings, stereo peaks, LUFS-S and output controls.

- **AUTO** learns input versus processed energy for five seconds after
  settling and reapplies compensation when sound-shaping settings change.
  Right-click to relearn. Manual Wet Gain remains independent.
- **CLIP** limits post-mix samples to ±1 during normal processing.
  AUTO and CLIP default to off. Delta and bypass retain their audition paths.
- **NORM MAX-S** sets Wet Gain from the highest measured three-second
  loudness and the target. Keep the editor open during measurement. Right-click
  the meters to reset. Normalization requires 100% wet, a valid measurement
  and sufficient sample peak headroom. It is unavailable during AUTO learning,
  Delta or bypass and after clipping. This is a sample peak check, not true peak.
- **Base Shape, Detection and Dynamics** share the lower row. The EQ tab
  replaces them with band selection, filter type and band parameters.
- **Advanced:** a fixed overlay opens from Dynamics and shows both banks' Knee
  and HF Rolloff plus Upwards Gate Threshold/Knee together, without scrolling.
  Close, Escape or a backdrop click dismisses it. Changes apply immediately;
  all parameter widgets stay mounted while hidden. The main column never scrolls.
- **Analyzer toolbar:** Threshold/EQ editing tabs, Match/Stop, Clear and curve
  preset selection. The adjacent menu contains Save preset and Delete preset;
  deletion asks for confirmation naming the saved preset. Cancel, Escape or an
  outside click dismisses confirmation without changing the current curve.
  Short vertical dividers separate Threshold/EQ, Match/Clear and presets.
  Freeze and the direct Export IR button remain at the right; export is disabled
  until a valid frozen snapshot is available.
- **Settings / Processing:** FFT Size and Overlap use their existing host-aware
  sliders and instance/project state. They are not personal/global preferences.
  Display preferences retain their existing global persistence.

### Alignment and spacing

Three 432-point panels share 16-point gutters and 16-point outer margins.
The full-width analyzer reserves a separate row for frequency labels.

`editor/strip_slider.rs` combines NIH-plug's drag/scroll/reset slider with a
separate value field and a light thumb. Click the value to enter text; Enter
confirms, Escape or leaving the field cancels. The track retains Shift-drag,
wheel and reset gestures. Host parameter IDs and enum values are unchanged.
Mode is a three-button selector (Pink Noise, SC Matching, SC Compression) with
one-click selection and an outlined active state. Full names are retained for
accessibility. The header Delta button has an explicitly centered label.

Panels, tracks, values and selection colors use the existing portable palette.

The Mix field changes the existing `dry_wet` parameter through NIH-plug automation
messages. A 100-logical-point vertical drag covers its full range; Shift provides
tenfold precision. Drag deltas accumulate locally so delayed host/audio parameter
confirmation cannot discard pointer movement. Scroll (Shift for
finer steps). Double-click, right-click or Command/Ctrl-click the field resets to
its declared default. The percentage accepts direct entry: Enter
confirms, Escape or leaving the field cancels; invalid text leaves the parameter
unchanged. Arrow Up/Down adjust the focused control in one-percent steps. Parameter
and theme changes invalidate drawing through bindings; no redraw timer is added.

Advanced overlay and menu state are editor-local, not new audio parameters.
Existing parameter IDs, defaults, curve preset contents and Freeze/IR
semantics are unchanged. In particular, Match still learns Level, Bend and
nodes; moving the controls does not create independent threshold layers.

Validation of this rearrangement is recorded below; historical screenshots for
prior layouts are not acceptance evidence for the current geometry.

The footer follows the shared `polarity-plugin-footer-v1` visual reference:
`#121624` background, `#1F2637` separator, 12/3-point padding, 9-point status
and branding, and a 13-point percentage menu. Font license ships alongside
the fonts. Assets are local; no shared checkout is needed to build.

The pinned [Baseview adapter](../framework/vizia_baseview/README.md) is vendored
for scheduled-event delivery and uniform zoom on Windows. Long help wraps in
a non-interactive, 420-point-wide tooltip near the pointer after two seconds of
stationary hover. The panel stays inside the window and flips above the pointer
near the bottom edge, using its measured height and effective DPI/zoom.
Movement beyond two logical points restarts the delay; duplicate stationary
events and small pointer jitter do not. Clicking, dragging, scrolling, typing,
leaving the control/window or opening Settings dismisses help. Release/scroll
starts a fresh delay when still hovering a help control. Global input observation
also catches gestures consumed by parameter widgets, without intercepting them.
While help is hidden, pointer motion only updates a non-reactive timestamp; it
does not enqueue help-model events or cancel/recreate timers. One pending timer
checks the latest activity and reschedules to the remaining quiet-time deadline.
The first movement dismisses visible help once; further motion stays on the cheap
path. Control hover styling is independent of this tooltip delay.
Synthetic non-finite pointer events used by VIZIA to refresh hit testing are
ignored, as are internal widget focus changes.
Each help source owns its dismissal, so leaving an old row cannot clear a new row.
Hover help appears only in this panel. The footer shows actual operation status
and error messages, remaining empty when there is no message. Footer status
remains single-line, and long text cannot move the branding or zoom.

The editor retains NIH-plug's existing project-persisted `ViziaState` zoom policy.
Standalone native window resizing now uses continuous 75–200% uniform zoom and
requests matching aspect-ratio bounds through the standalone wrapper. The edge
with the largest proportional movement determines zoom. The footer updates from
committed GUI geometry; programmatic resize echoes within one logical pixel are
ignored. Native DPI remains separate. Resize notifications are coalesced and
processed on the child editor's next frame, without requiring pointer input.
Separate personal zoom preferences are not introduced. DAW host sizing and native
fractional-DPI behavior still require platform testing.

## Mix and standalone resize validation (2026-10-23)

Windows development build passed. Library tests: 115 plugin tests, three VIZIA
integration tests and two Baseview adapter tests passed; one existing manual
benchmark remains ignored. Coverage includes drag accumulation, resize rounding,
zoom limits, commit/rejection rollback and same-scale aspect-ratio restoration.
The dummy-backend standalone confirmed a single 100-point drag from 100% to 0%.
Final native edge/maximize and zoom-menu interaction checks remain unverified:
Computer Use lost its coordinate geometry after restarting the test build.
The initial maximize check also exposed the input-only idle-callback bug, fixed
by delivering pending notifications before each child frame. No DAW or other
platform checks were performed; installed bundles were not replaced.

## Advanced overlay validation (2026-10-23)

Normal Windows build and 114 library tests passed (one manual benchmark ignored).
At 100%, the dummy-backend standalone confirmed all six advanced controls fit,
Escape and backdrop dismissal work without click-through, and the direct export
button enables after a snapshot arrives and opens its Save dialog. The dialog was
cancelled without writing a file. `git diff --check` passed. DAW integration,
other platforms and other zoom levels remain unverified for the overlay.

## Earlier prototype controls validation (before the Advanced overlay, 2026-10-23)

- Normal and hot-reload builds passed. Library suite: 113 passed, one existing
  manual benchmark ignored. `git diff --check` passed.
- Windows dummy-backend standalone: inspected 100% and 75% layout, mode selection,
  Delta idle/selected, drag, reset, accepted numeric input, rejected invalid text,
  and expanded/scrolled Advanced controls. Tracks retain full-height hit areas.
- DAW host automation, fractional DPI, maximum zoom and other platforms remain
  unverified. Installed CLAP/VST3 binaries were not replaced.

## Earlier alignment validation (superseded slider geometry, 2026-10-23)

- Hot-reload build and library tests passed: 113 passed, one existing manual
  benchmark ignored. The normal build and `git diff --check` also passed.
- Windows dummy-backend standalone at 100%: all 14 main sliders measured from
  framebuffer border pixels at exactly 226 x 26 pixels, with column starts at
  window-relative x=20 and x=258 (including native window borders). All sampled
  top/bottom and left/right edges matched; results are in ignored
  `.tmp/spacing-geometry.json`.
- Inspected collapsed and expanded/scrolled controls, Gate/footer clearance,
  preset menu alignment and 75% scaling. The expanded controls retain the same
  column edges. Captures: `.tmp/spacing-final.png`, `spacing-75.png`,
  `spacing-advanced-bottom.png` and `spacing-toolbar-menu.png`.
- No DSP, parameters, persistence or processing behavior changed. DAW testing,
  fractional DPI, zoom above 100% and non-Windows rendering remain unverified.
  Installed CLAP/VST3 bundles were not replaced.

## Rearrangement validation (2026-10-23)

- Windows debug plugin/standalone build and library suite passed: 113 tests,
  one existing manual benchmark ignored. `cargo metadata --no-deps`,
  `cargo xtask known-packages` and `git diff --check` passed.
- Visible Windows dummy-backend standalone at 100%: output grouping, Mix dragging,
  numeric entry/Enter commit, Escape cancellation and double-click reset,
  curve menu opening/Escape dismissal, Processing sliders in Settings and
  Advanced expansion/scrolling to both Gate controls inspected.
- 75% layout and return to 100% inspected. Current reference screenshot:
  `.tmp/layout-final.png`; additional ignored captures include `layout-75.png`,
  `layout-settings.png`, `layout-preset-menu.png` and `layout-gate.png`.
- Framebuffer capture was used because Windows Graphics Capture timed out.
  The automation helper does not reliably select all or paste with Ctrl+A/V;
  numeric entry was exercised with double-click word selection and direct keys.
- Limits: audio-active DAW listening, host automation/recall, preset deletion
  confirmation, file-dialog/export actions, fine-drag modifier, zoom above 100%,
  fractional DPI and other platforms were not validated in this pass. Installed
  CLAP/VST3 bundles were not replaced.

## First-test validation

- `cargo build -p polarity_sc_dark` and the `hot-reload` build pass; existing
  upstream VST3 macro/unused-import warnings remain. `cargo metadata --no-deps`,
  `cargo xtask known-packages`, and `git diff --check` pass.
- Windows standalone with the dummy audio backend: layout inspected at 100%,
  then 75% and 125%; text, controls, analyzer, and footer scale together.
- Open zoom menu and selection at 75%, 100%, and 125% inspected. At 200% the
  available desktop width clips the right edge; full maximum-size acceptance
  remains open.
- Initial Lower Gate Threshold help inspection confirmed the short footer
  explanation and delayed, wrapped panel stayed inside the window. The footer
  explanation has since been removed; hover help now appears only in the panel.
- DSP behavior and host automation were not changed. DAW recall, rejected
  resizing, monitor/DPI transitions, audio-active interaction, and an exact
  pixel comparison with the shared Glue footer remain unverified.

The compressor columns stay visible for all three modes. The mode picklist only
changes threshold behavior and sidechain routing; it does not swap in a separate
effect editor.

## Signal Focus validation

The enabled slider was inspected in the Windows release standalone with the
dummy backend at 100% scale. Both sides responded immediately (`Tonal 76%` and
`Noise 96%`), and right-click reset restored All. Existing centered slider fill
and layout remain in use. Windows Graphics Capture timed out for this window;
the framebuffer capture fallback confirmed the visible states. DAW automation,
text-entry interaction, and saved-project recall remain unverified.

## Important rule

Avoid destructive `Binding` swaps for UI sections that contain sliders or other
widgets that capture the mouse. This avoids stale-capture bugs in the VIZIA
event path on Windows.

## Custom widgets

### Analyzer gain scale

The logarithmic frequency axis spans 20 Hz–22 kHz. Spectrum lines mark FFT bin
centers, while gain rectangles extend halfway to adjacent bins and are clipped
at the plot edges. Both use `bin_index * Nyquist / (num_bins - 1)`, accounting
for the real FFT's DC and Nyquist endpoints.

The analyzer uses two independent vertical scales. Spectrum and threshold curves
retain their fixed −80 to +20 dB display range (including the existing visual
frequency tilt). The gain overlay is centered on 0 dB, with increases above and
reductions below. **Settings → Display / Analyzer → Gain range** selects ±3, ±6,
±12 or ±30 dB; ±12 dB is the default, spanning 24 dB from bottom to top.

The right-hand **Gain dB** axis labels the endpoints, half-range values and zero.
A continuous 48-point strip uses the theme panel color, with a separator and
short ticks aligned to the horizontal guides. Spectrum, overlays, curves and
frequency guides share the narrower plot area; labels no longer mask the graph.
Node hit testing and dragging use the same plot bounds. Clicking or scrolling
in the axis strip does not create, delete or adjust nodes.

Axis-strip validation (2026-10-23): Windows debug build and all four analyzer
unit tests passed, including gutter scaling and interaction exclusion at
75%, 100%, 125%, 150% and 200%. Visible dummy-backend standalone inspection
at 100% confirmed the continuous strip, separator, ticks and uncluttered labels
(`.tmp/analyzer-axis-strip.png`, ignored). Audio-active DAW rendering and live
node gestures were not rechecked in this pass.
Horizontal guides follow that scale, with a stronger zero line. Values beyond
the selected range stop visually at the edge; the actual gain is unaffected.
At ±12 dB, −6 dB lies halfway between the center and bottom. This axis describes
the gain overlay, not spectrum magnitude or threshold level.

The choice applies immediately and is saved globally in `display.json`, beside
the personal `theme.json` in the platform configuration directory
(`Polarity/Spectrata`). Its format is
`{"schema_version":1,"gain_range_db":12}`. The editor I/O worker writes atomically
and broadcasts updates; a directory watcher synchronizes other processes.
No audio-thread I/O, host parameter or project-state field is involved.
Theme import, export and Reset colors leave the gain range unchanged.

Missing preferences use ±12 dB. Invalid files use that default at startup and
report an error without overwriting the file; invalid external changes retain
the last valid range. Save errors appear in Settings. An explicit range selection
can replace an invalid file.

Validation (2026-10-21): all 105 enabled library tests passed (one manual timing
benchmark ignored), including display persistence, multi-instance notifications,
external-process updates, theme independence, invalid-file handling and failed
writes. The debug plugin/standalone build passed with existing vendored warnings.
Windows dummy-backend standalone inspection covered the axis and Settings at
75%, 100% and 125%, immediate range selection, Escape/outside dismissal and
threshold node dragging. Screenshots are local ignored files under
`.tmp/gain-*.png`. Gain placement is verified numerically; audio-active DAW
visualization and listening were not tested in this pass.

### Other analyzer controls

- `plugin/src/editor/analyzer.rs` draws the spectrum and overlays with NanoVG.
- Delta monitoring uses a normal `BoolParam` rendered with `ParamButton`, so
  host project state can recall the button state.
- `plugin/src/editor/export_ir_button.rs` exports the current frozen compressor
  curve as a WAV impulse response.
- `plugin/src/editor/theme.rs` derives analyzer colors from the live editor palette.

## Title click behavior

The title click opens the plugin URL on non-Windows platforms. Windows keeps
this disabled to avoid the GUI freeze described in `DEV_NOTES.md`.

## Transient Focus validation (2026-10-20)

- `rustup run stable cargo test -p polarity_sc_dark --lib`: 90 passed,
  one existing manual timing benchmark ignored.
- `rustup run stable cargo build -p polarity_sc_dark`: passed; existing
  vendored CLAP/VST3 warnings remain.
- Windows dummy-backend standalone at 100%: inspected the full 1360 x 654
  canvas, both Focus rows, complete endpoint labels and Gate/footer clearance.
  Local screenshot: `.tmp/transient-focus.png` (ignored).
- DAW listening, automation/recall, other zoom levels and CPU measurements of
  the new detector remain unverified. Installed plugin bundles were not replaced.

## Settings and color themes

The Settings gear sits beside the curve preset controls. Settings is
an overlay above the body with scrolling, dismissal click consumption and focus
containment. It does not resize the host window. The footer remains visible.

Display / Colors provides eight swatches, local live HSV/hex preview, OK/Cancel,
Load theme…, Save theme as… and Reset colors. Confirmed colors are global per
plugin, including independent processes. See [Theming](theming.md) for the
portable JSON contract, role mapping, persistence and failure behavior.


## Threshold strip

The 72-point strip at the analyzer's left edge replaces the Base Shape Level
control and both Dynamics Offset controls. U and D show the underlying upward
and downward threshold levels in dB, using the corresponding graph colors.
Drag either horizontal line to change its offset independently. Drag between
the lines to move the global level, preserving their separation. When the lines
are close together, the left grip controls U, the right grip controls D, and the
center controls both. Double-click the U or D handle to reset only its offset
to 0 dB. Double-click the shared drag area to reset both offsets to 0 dB.
Both actions leave the global level unchanged.
The dashed marker shows their midpoint. The analyzer's
dashed reference remains visible even without curve nodes.

The strip shares the spectrum's -80 to +20 dB display scale; values beyond that
range stay reachable at its edges. Curvature and frequency tilt can make the
analyzer curves differ from these underlying levels. Existing parameter IDs,
ranges and preset state remain unchanged; edits use host automation gestures.
Curve Match disables strip editing while learning.
