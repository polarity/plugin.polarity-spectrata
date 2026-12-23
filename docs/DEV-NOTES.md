# Development Notes

## Repeatable Windows CLAP screenshot - 2026-12-23

A fixed delay after processing the same audio sometimes changed one meter LED.
The editor releases peaks using elapsed wall time. The Windows host in
`scripts/capture_clap.py` now waits for both output meters to reach 13 lit
segments after processing identical left and right input. The screenshot
feature redirects presets and theme settings to a temporary directory.
`scripts/screenshots.ps1` and two subsequent `-Check` runs produced six
identical 1360 x 736 images at native desktop density and 100% editor zoom.

## macOS CI could not find Spectrata in auval - 2026-12-23

The first universal build passed the signature and export checks but
`auval -a` omitted Spectrata. Validation then failed with error -50.
The packaging script assumed an unprivileged registrar restart and a single
listing were enough. In `scripts/bundle-auv2.py`, refresh the registrar with
sudo on the isolated runner, poll for `aufx Sptr Pola` with a deadline, and
refresh again after cleanup. Keep the executable mode explicit.
All six packaging tests passed, including delayed registration. The macOS
job in [run 51358518821](https://github.com/polarity/plugin.polarity-spectrata/actions/runs/51358518821)
listed Spectrata and passed strict validation. Its subsequent architecture
check failed because `lipo -verify_arch` consumed the filename as an architecture.
In `.github/workflows/build.yml`, place the filename before that flag.

## FL Studio 26 CLAP crash when changing FFT bins — 2026-07-22
- Context: Polarity-SC-Dark 0.5.4 CLAP in FL Studio 26.1.2.5557 on Windows; VST3 was unaffected.
- Symptom: Changing FFT Window/bins aborted FL Studio with `0xc0000409`; first-chance dumps showed `already mutably borrowed` and, under rapid changes, `real-time forward FFT failed; buffer sizes are expected to match`.
- Root cause: FL reactivated CLAP immediately after latency changes while `process()` held NIH-plug's `AtomicRefCell<BufferManager>`. The process and activation paths used inconsistent plugin-lock/buffer-manager ordering. The DSP also read `window_size_order` twice, allowing buffers to use one size while selecting an FFT plan for a newer concurrent value.
- Fix: In `framework/nih_plug/src/wrapper/clap/wrapper.rs`, acquire the plugin lock before borrowing the buffer manager and retain it until that borrow is released. In `plugin/src/lib.rs`, select the FFT plan from the callback's captured `window_size` instead of rereading the parameter.
- Files/paths: `framework/nih_plug/src/wrapper/clap/wrapper.rs`, `plugin/src/lib.rs`.
- Validation: 53 unit tests passed; release CLAP built and installed; repeated aggressive FFT-bin switching in FL Studio remained stable.
- Notes: Capture the original Rust panic with ProcDump first-chance filter `rust_panic`; the final fast-fail dump only shows the abort wrapper.


## BG-010 CLAP GUI edits delayed until REAPER playback resumes

**Affected**: CLAP builds in REAPER on Windows when transport is stopped.
VST3 already had the equivalent direct local parameter write.

**Symptom**: GUI controls can appear unresponsive while playback is stopped.
Dragging a fader changes the queued target, but the visible control may not
update until playback resumes, at which point it jumps to the attempted value.

### Root cause

`framework/nih_plug/src/wrapper/clap/context.rs` queued GUI-originated
parameter changes for the host and relied on the CLAP output-event flush path
to write the new value into local parameter storage. REAPER can delay that
flush while transport is stopped, so the editor reads stale local values until
audio processing or a host flush resumes.

### The fix

`raw_set_parameter_normalized()` now mirrors the VST3 wrapper: it writes the
new value to local atomic parameter storage immediately, then still queues the
CLAP parameter event so the host can record automation and observe the change
during the next process or flush callback. This does not change parameter IDs,
automation semantics, or DSP behavior.

## GUI freeze when clicking empty space and dragging outside the window (Win32)

**Affected**: All VIZIA-based plugins on Windows (baseview Win32 backend).

**Symptom**: Clicking empty space in the plugin GUI and dragging outside the
window makes the entire GUI unresponsive. Sliders, knobs, and buttons stop
responding until the editor window is closed and reopened.

### Root cause

Three independent bugs combine to create this problem:

1. **baseview calls `SetCapture(hwnd)` on every `WM_LBUTTONDOWN)`**, even when
   no widget has requested mouse capture. That keeps mouse-move delivery active
   after the cursor leaves the window.
2. **VIZIA clears root hover state too aggressively** when out-of-bounds mouse
   moves arrive while capture is active. Once that happens, hover routing never
   recovers on its own.
3. **baseview's Win32 backend does not emit `CursorEntered` / `CursorLeft`**
   events because it does not use `TrackMouseEvent` or handle `WM_MOUSELEAVE`.

### The fix (`framework/nih_plug_vizia/src/editor.rs`)

A global listener is registered at editor creation and runs on every
`WindowEvent::MouseMove`. If the root entity's `OVER` flag is cleared while the
cursor is inside the root bounds, it emits a synthetic `WindowEvent::MouseEnter`
to restore hover tracking.

Because the listener lives in `framework/nih_plug_vizia`, every VIZIA-based
plugin in this repository benefits from the fix automatically.

### Related defense-in-depth fixes

- **`framework/nih_plug_vizia/src/widgets/param_slider.rs`** - recovers from a
  stale drag if a new `MouseDown` arrives while `drag_active` is still true.
- **`framework/nih_plug_vizia/src/widgets/resize_handle.rs`** - applies the same
  stale-drag recovery pattern to the resize handle.
- **`plugin/src/editor.rs`** - keeps mode-dependent UI sections alive and toggles
  display state instead of destructively rebuilding slider-containing trees.

### Upstream bugs not fixed here

- **baseview**: No `WM_CAPTURECHANGED` handler, which can leave internal mouse
  button tracking out of sync if capture is stolen by another window.
- **baseview**: No `TrackMouseEvent` / `WM_MOUSELEAVE` handling on Win32, so
  cursor leave and re-enter events are never generated.
- **VIZIA**: Root hover state should be tied to explicit leave/enter events
  rather than only coordinate hit-testing during drag capture.

## Pitch correction sounded like a spectral resonator

**Affected**: `PitchCorrection` mode in `plugin/src/pitch_quantizer.rs`.

**Symptom**: Vocal material picked up static resonances and a synthetic,
comb-like tone. The result behaved more like a tuned spectral resonator than a
musical pitch corrector.

### Root cause

The original processor redistributed independent FFT bins to the nearest scale
bins. That creates fixed spectral attractions across the whole spectrum, does
not distinguish harmonic content from residual/noise energy, and can inject new
target energy without preserving note-level continuity.

### The fix

Pitch correction was redesigned as a monophonic vocal retuner that still uses
the STFT pipeline but now:

- tracks one voiced F0 per frame on channel 0 and reuses that control state for
  both channels
- applies deadband, glide, vibrato preservation, and transient protection before
  deciding the corrected F0
- retunes only detected harmonic lobes, leaving residual/noise bins in place
- shifts harmonic regions as groups while carrying phase relative to the source
  peak, instead of injecting zero-phase energy into arbitrary target bins

### Important compatibility detail

`pq_density` is retained only for preset compatibility and is intentionally no
longer used by the DSP. The editor hides it and exposes the new tracking /
expression controls instead.

## Pitch correction / resonator implementation lessons - 2026-03-20

**Affected**: `plugin/src/pitch_quantizer.rs`, `plugin/src/lib.rs`,
`plugin/src/compressor_bank.rs`, and `plugin/src/editor.rs`.

### What mattered technically

- A spectrum/analyzer view can look "correct" while the audio is still wrong.
  We hit multiple cases where detected F0, target note, and retuned harmonic
  overlays looked plausible, but the output still sounded dry or only weakly
  changed. The main causes were synthesis-state mistakes, not tracking mistakes.
- In STFT pitch shifting, moving energy to a new bin is not enough. The
  resynthesis phase must advance according to the **target** frequency over the
  hop size, while carrying only the residual deviation from the source peak.
  If target phases follow source phase deltas, the graph can show a shifted
  harmonic pattern while the heard pitch barely changes.
- "Correction amount" and "harmonic replacement amount" must be separate
  concepts. When the same parameter only partially moves each harmonic lobe,
  the result sounds like dry+wet/chorus instead of one corrected voice. The
  better behavior was:
  1. choose how far to move the detected note center toward the target note
  2. fully rebuild the voiced harmonic lobe at that corrected pitch
- Running phase state must be wrapped every frame. Leaving target phases
  unbounded can eventually destabilize the plugin and was a likely contributor
  to long-running crashes.

### State / control-path lessons

- Root/scale changes must invalidate the latched target note immediately.
  Hysteresis is useful for vibrato and note stability, but if the old target is
  allowed to survive a scale/root change then those controls appear broken.
- The tracker must be updated before computing any per-frame correction strength.
  Using stale voicing/confidence state from the previous frame can make root,
  scale, or retune behavior feel inconsistent or dead.
- If the analyzer shows tracked pitch but no audible change, add a fallback or a
  debug counter for "harmonics actually moved this frame". Tracking and
  retuning are separate stages and both need independent validation.

### Product / architecture lesson

- The old resonator and the new vocal retuner should not share one behavior
  behind the same mode. They solve different problems:
  - **Pitch Correction**: monophonic vocal retuning with note tracking,
    deadband, glide, vibrato preservation, and harmonic-only retargeting
  - **Resonator**: the older scale-constrained spectral attraction effect,
    which is musically interesting precisely because it is more artificial
- Bringing the old sound back as a separate `Resonator` mode was cleaner than
  trying to make one processor morph between both identities.

## Compressor freeze snapshot and GUI-unload safety - 2026-03-20

**Affected**: Compressor modes in `plugin/src/compressor_bank.rs`, global GUI
controls in `plugin/src/editor.rs`, and the VIZIA editor teardown path in
`framework/nih_plug_vizia/src/editor.rs`.

**Symptom**: The new Freeze feature worked musically, but removing the plugin
from a DAW chain while the editor was open could crash the plugin or the host.

### What we learned

- The correct musical interpretation of Freeze is to hold the **final applied
  per-bin gain curve**, not just the sidechain thresholds or envelopes. That
  produces the expected "static EQ curve" behavior in both `SidechainCompress`
  and `SidechainMatch`.
- Freeze state needs explicit lifecycle handling. Snapshot buffers must be
  invalidated on reset, resize, and when entering non-compressor modes, or the
  plugin can reuse stale gain curves after configuration changes.
- This was safest to implement inside `CompressorBank` by storing per-channel
  frozen gain-difference snapshots and feeding the analyzer with the applied
  frozen gains so the overlay stays visually locked too.

### Root cause of the unload crash

The editor handle in `framework/nih_plug_vizia/src/editor.rs` always called
`window.close()` during drop. On some hosts, the parented editor window had
already been destroyed by the time the handle dropped, so `baseview` could post
a close message to a stale Win32 HWND.

### The fix

- Added `compressor_freeze` as a global bool param and implemented frozen
  per-channel gain snapshots in `plugin/src/compressor_bank.rs`.
- Reworked the globals section in `plugin/src/editor.rs` so the Freeze button
  lives under `Release` and the old warning text is gone.
- Guarded `window.close()` with `window.is_open()` in
  `framework/nih_plug_vizia/src/editor.rs` to avoid closing an already-destroyed
  parented window during plugin removal.

### Validation

- `cargo metadata --no-deps`
- `cargo xtask known-packages`
- `cargo test -p polarity_sc_dark compressor_bank::tests -- --nocapture`
- `cargo build -p polarity_sc_dark`

## Frozen IR export integration and GUI lessons — 2026-03-20

- Context: `Freeze` was extended so the frozen compressor curve can be exported
  as a WAV impulse response from the editor.
- Symptom: The feature looked straightforward, but the hard parts were not the
  WAV write itself. Most time went into snapshot ownership/lifecycle,
  validating what an exported IR can realistically match, dialog stability in a
  plugin window, and keeping the VIZIA layout aligned with NIH-plug's stock
  `GenericUi` rows.
- Root cause:
  - Analyzer display data was not a safe source for export. The exporter needed
    the exact frozen per-bin `gain_difference_db` snapshot, plus window size,
    overlap, sample rate, channel count, and mode validity.
  - Freeze state has multiple invalidation paths. It is not enough to clear the
    snapshot when the user turns freeze off; it must also clear on reset,
    window resize, and mode switches where compressor freeze/export is not
    meaningful.
  - Rendering a WAV IR from the STFT path is only an approximation of the
    frozen spectral response. The plugin's Hann-window + overlap-add path is
    phase/hop dependent, so tests that assumed "ideal per-bin FFT gain" or
    "single FIR exactly matches direct frozen STFT processing for any input"
    were too strict and produced false failures.
  - Opening `rfd::FileDialog::save_file()` directly from the VIZIA click event
    was unstable in the plugin editor on Windows and could crash the plugin
    when the native dialog opened.
  - Custom GUI rows outside the normal `GenericUi` flow were easy to place
    visually but produced subtle alignment drift compared to stock rows
    (`Release`, `Window Overlap`, `SC Channel Link`, etc.).
- Fix:
  - Added a dedicated frozen export snapshot (`FrozenIrData`) shared through a
    triple buffer instead of reusing analyzer data.
  - Published that snapshot only after freeze capture is valid, and explicitly
    published an unavailable snapshot on freeze disable, reset, resize, and
    unsupported mode transitions.
  - Added an offline IR renderer that reuses the same STFT/WOLA path,
    windowing, DC-bin suppression, and overlap compensation as the live wet
    compressor, then exports 32-bit float WAV via `hound`.
  - Adjusted tests to verify realistic invariants: lifecycle validity/clearing,
    unity-ish response, smooth shaped response over stable bins, and stereo
    channel preservation. Avoid tests that demand exact arbitrary-input FIR
    equivalence from the WOLA process.
  - Moved the save dialog and WAV write off the editor event callback into a
    worker thread and routed status text back through a shared polled editor
    message.
  - Reworked `Freeze` and `Export IR...` to live in the same `GenericUi` row
    system as the normal controls instead of special standalone rows, then used
    CSS-only spacing tweaks from there.
- Files/paths:
  - `plugin/src/frozen_ir.rs`
  - `plugin/src/compressor_bank.rs`
  - `plugin/src/lib.rs`
  - `plugin/src/editor.rs`
  - `plugin/src/editor/export_ir_button.rs`
  - `plugin/src/editor/theme.css`
  - `framework/nih_plug/src/util.rs`
- Validation:
  - `cargo test -p polarity_sc_dark`
  - `cargo metadata --no-deps`
  - `cargo xtask known-packages`
  - `cargo build -p polarity_sc_dark`
- Notes:
  - For future spectral export features, define the DSP snapshot contract first
    and treat UI/analyzer state as presentation data only.
  - In plugin editors, avoid blocking native dialogs directly inside widget
    event callbacks unless the backend is already proven safe in-host.
  - Theme settings follow-up (2026-10-21): a direct VIZIA save-dialog callback
    reproduced a non-unwinding abort in the Windows standalone. Theme import and
    export now use an integrated directory/JSON browser; enumeration and atomic
    file writes run on the joined theme I/O worker. Standalone export and re-import
    passed. Keep this route independent of the older IR-export implementation.

  - For VIZIA/NIH-plug alignment work, prefer inserting controls into existing
    `GenericUi` rows before inventing parallel layout structures.

## GitHub Actions bundle CI setup - 2026-04-17

- Context: Added cross-platform GitHub Actions packaging for the single
  `polarity_sc_dark` plugin workspace using NIH-plug's upstream build workflow
  as the model.
- Symptom: A local `cargo xtask bundle -p polarity_sc_dark --release` on
  Windows built successfully but failed while replacing an existing generated
  bundle file: `Could not remove file before reflinking` /
  `Zugriff verweigert (os error 5)`.
- Root cause: The existing generated
  `target/bundled/Polarity-SC-Dark.clap` was not removable in the local
  workspace, likely because something outside Cargo had a handle or permission
  lock on it. The failure was in stale generated output, not in compiling the
  plugin.
- Fix: The workflow removes `target/bundled` before packaging so cached target
  directories on Linux/macOS keep build artifacts without carrying stale plugin
  bundles into the upload step.
- Files/paths:
  - `.github/workflows/build.yml`
  - `.github/workflows/readme-Linux.txt`
  - `.github/workflows/readme-macOS.txt`
  - `.github/workflows/readme-Windows.txt`
- Validation:
  - `cargo metadata --no-deps --format-version 1`
  - `cargo xtask known-packages`
  - `cargo build -p polarity_sc_dark`
  - `CARGO_TARGET_DIR=.codex-tmp/ci-target cargo xtask bundle -p polarity_sc_dark --release`
- Notes: The local default `target/bundled/Polarity-SC-Dark.clap` remained
  locked during this session. A clean target directory produced both CLAP and
  VST3 bundles successfully.

## Threshold curve edits invisible in Cubase (VST3)

**Affected**: VST3 builds running under Cubase. CLAP builds and other VST3
hosts (REAPER, Bitwig, FL Studio, Ableton Live) were not affected.

**Symptom**: In Cubase only, dragging curve points on the threshold curve,
applying a curve preset, or matching an external curve had no visible effect.
The `Threshold` slider and `Curve Slope` knob still moved the curve, but the
curve shape (`curve_curve`, all eight `curve_points` sub-parameters) refused
to change. Other DAWs handled the exact same build correctly.

### Root cause

In `framework/nih_plug/src/wrapper/vst3/context.rs`, the VST3 implementation
of `GuiContext::raw_set_parameter_normalized` only wrote the new value into
the plugin's own atomic parameter storage when `is_processing == false`.
While the audio thread was running, it called `IComponentHandler::performEdit`
and **relied on the host to echo the change back** through the next process
call's input parameter changes queue. The comment block in the original code
acknowledged this is unreliable on REAPER (it stops processing while
bypassed) but a time-based workaround was never implemented.

Cubase exhibits the same problem for a subset of parameters: it accepts the
`performEdit` notification for automation recording but does **not** push the
new value back through the next process block's `IParameterChanges`. The
result is that the plugin's internal parameter values stay at whatever
Cubase last sent, and the editor view (which reads from those same atomic
params) keeps drawing the stale curve.

`threshold_db` and `curve_slope` happened to look like they worked because
Cubase's own slider gestures *do* push their values back through the input
queue; only edits originating purely from the plugin's GUI thread were lost.

### The fix

Removed the `if !is_processing` gate so the GUI thread always writes the new
value into the plugin's atomic parameter storage *in addition to* calling
`performEdit` on the host. All built-in nih-plug parameter types use atomic
storage, so a concurrent read on the audio thread is safe and free of tearing.

The host still records automation through `performEdit`. Hosts that *do*
echo changes back (Bitwig, Ableton, FL Studio) now simply rewrite the same
value they would have written anyway - effectively a no-op.

### Files changed

- `framework/nih_plug/src/wrapper/vst3/context.rs` - `raw_set_parameter_normalized`
  now unconditionally updates the local atomic value before notifying the host.
  This is the only change required. No plugin-side code (compressor bank,
  editor, analyzer) needed to be touched.

### Why the earlier Codex attempts didn't work alone

Two earlier sessions tried plugin-side workarounds:

1. **Removing `.hide()` from the curve-point sub-parameters** so they would
   show up as `kCanAutomate` instead of `kIsReadOnly|kIsHidden`. This didn't
   help because the framework still skipped the local write and Cubase
   still didn't echo back - the flag change only affects how the params
   appear in the host's automation list.
2. **Drawing the threshold curve from live parameter values in
   `editor/analyzer.rs` plus extra `cx.needs_redraw()` calls.** With the
   framework bug still in place, the live parameter values themselves were
   stale, so drawing from them yielded the same stale curve. With the
   framework fix in place, the audio thread already publishes up-to-date
   curve params into `AnalyzerData` each block, and Vizia's
   `ParametersChanged` event already triggers a redraw - so neither change
   was actually necessary.

Both attempts were reverted once the framework fix was confirmed sufficient.

### Validation

- `cargo check` clean.
- `cargo xtask bundle polarity_sc_dark --release` produced fresh VST3/CLAP
  bundles.
- Manual test in Cubase: dragging curve points, applying presets, and using
  the Match Curve workflow all update the editor immediately.

## Delta mode project recall — 2026-05-23
- Context: User report from Laury Chanty "Zartan" after a new SC update.
- Symptom: Enabling Delta mode, saving a simple test project, and reloading the project did not recall the Delta button state.
- Root cause: Delta was stored in an editor/DSP `Arc<AtomicBool>` outside `SpectralCompressorParams`, so host project state had no parameter or persisted field to serialize.
- Fix: Added `GlobalParams::delta_active` as a `BoolParam`, rendered the header Delta control with `ParamButton`, read the parameter in the audio path, and made Match/Match Curve clear Delta through `ParamWidgetBase`.
- Files/paths: `plugin/src/lib.rs`, `plugin/src/editor.rs`, `plugin/src/editor/match_button.rs`, `plugin/src/editor/match_curve_button.rs`, removed `plugin/src/editor/delta_button.rs`.
- Validation: `rustup run stable cargo check -p polarity_sc_dark` passes.
- Notes: Still needs manual DAW verification that a saved project reopens with Delta enabled. Future project-persistent UI toggles should be parameters or explicitly persisted state, not editor-only atomics.

## Clean master build still showed removed Match EQ — 2026-10-20
- Context: Windows system installation after deleting the experimental Match EQ branch and rebuilding `master` at `67f91a2`.
- Symptom: Bitwig still showed the removed Match EQ tab even though the repository was clean and the source contained no Match EQ identifiers.
- Root cause: `cargo xtask bundle` only refreshed `target/bundled`; Bitwig loaded the older system CLAP from `C:\Program Files\Common Files\CLAP\Polarity-SC-Dark.clap` dated 2026-08-19. No SC-Dark VST3 was installed.
- Fix: Copied the fresh CLAP and complete VST3 bundle from `target/bundled` into the system-wide Common Files plugin directories.
- Files/paths: `target/bundled/Polarity-SC-Dark.clap`, `target/bundled/Polarity-SC-Dark.vst3`, `C:\Program Files\Common Files\CLAP\Polarity-SC-Dark.clap`, `C:\Program Files\Common Files\VST3\Polarity-SC-Dark.vst3`.
- Validation: Installed CLAP and VST3 binary hashes both match the clean build: SHA-256 `C7187BDFE737B5687011210A72C0DD29142B8353089A50A9612ED00BF70D20FE`.
- Notes: Close/reopen Bitwig or rescan plugins after replacement; building and installing are intentionally separate operations.

## First GUI test: footer zoom and contained hover help — 2026-10-20
- Context: Reorganizing the VIZIA editor into Global / Timing, Threshold Curve, Detection, Compression, and Upwards Gate.
- Symptom: Bottom-row tooltips extended outside the window; scheduled help never appeared. The first zoom menu retained mouse capture, and changing zoom resized the embedded child without scaling text or reliably resizing the standalone parent.
- Root cause: Default tooltips are positioned below their controls without viewport containment. The pinned VIZIA Baseview frame loop did not drain scheduled events and relied on a Win32 child resize notification to update effective density. Capture-based menu buttons retained the opening control as the press target during the popup transition.
- Fix: Use one window-contained help panel and a single-line footer explanation. Use non-capturing, keyboard-navigable menu labels. Vendor the same pinned `vizia_baseview` revision and drain scheduled events per frame; update native-DPI × user-zoom density and root bounds on zoom. Notify NIH-plug of geometry changes when requesting zoom.
- Files/paths: `plugin/src/editor/layout.rs`, `plugin/src/editor/theme.css`, `framework/vizia_baseview/src/application.rs`, workspace `Cargo.toml` and `Cargo.lock`. Upstream provenance and license are retained under `framework/vizia_baseview/`.
- Validation: Windows dummy-backend standalone screenshots inspected at 75%, 100%, and 125%; delayed Gate Threshold help stays within the editor. 200% scales proportionally but exceeds the available desktop width, so its right edge could not be fully inspected.
- Notes: No DSP or parameter IDs changed. Separate personal zoom persistence, continuous edge resizing, DAW resize rejection/recall, fractional native DPI, and full 200% desktop acceptance remain follow-up checks. Do not infer release readiness from this GUI-only test.


## Curve Match distribution and manual live learning - 2026-10-20
- Context: Improving threshold learning without changing existing parameter IDs or preset formats.
- Symptom: The five-second match placed residual nodes around the largest peaks, often clustering in the bass; it also changed a hidden quadratic Bend parameter. Repeated clicks launched separate polling threads.
- Root cause: The fitter selected strongest residuals globally after a bin-weighted quadratic fit. The DSP completion fit allocated temporary vectors, and the editor only received a final result.
- Fix: Use eight fixed logarithmic bands/nodes, cumulative magnitude averages and an equally weighted bounded base fit. Publish complete session/revision snapshots at up to 10 Hz through a triple buffer. Replace per-click workers/timeouts with one cancellable editor timer, expose Bend and balance session-long host gestures on Stop, Clear, cancellation and editor teardown. Guard preset/node editing and detect mode/FFT changes even with suspended audio.
- Files/paths: `plugin/src/match_curve.rs`, `plugin/src/compressor_bank.rs`, `plugin/src/editor.rs`, `plugin/src/editor/{layout.rs,analyzer.rs,match_curve_button.rs,theme.css}`. Behavior and algorithm are documented in `gui.md`, `params.md` and `dsp-pipeline.md`.
- Validation: `rustup run stable cargo test -p polarity_sc_dark --lib`: 70 passed, 1 existing manual timing test ignored. Tests include allocation guards over full Mono/Stereo processing in all three modes, source selection, Pink Noise slope, duration/rate limits, fixed node spacing, sparse FFT/low sample rates, silence, clamped residuals, stale sessions, Stop without another audio callback, Clear, editor destruction and mode/FFT changes while audio is suspended. `rustup run stable cargo build -p polarity_sc_dark` passed with existing vendored-framework macro/import warnings.
- GUI validation: Windows dummy-backend debug standalone at 100%; learning remained active beyond five seconds (79.0 s screenshot), Stop reported no valid signal for silence, editing/preset controls were disabled during learning, button geometry stayed fixed, and positive/negative Bend visibly curved the analyzer. Final unit text and control fit were inspected. Screenshots are ignored local files under `.tmp/curve-match-*.png`.
- Limits: Dummy input is silent; no audible music/live-learning audition, Bitwig host automation recording, old DAW-project recall, non-AVX release gate or other-platform GUI checks were performed. Existing curve-preset tests pass. This is a local debug build; installed plugin bundles were not replaced.

## Factory curve profile intent and level jumps — 2026-10-20

- Context: Review of the seven factory threshold curve presets.
- Symptom: Master Warm protected highs rather than favoring their control; every factory selection reset Level to -12 dB, complicating comparisons.
- Cause: Positive high-frequency node offsets raise thresholds. Factory loading unconditionally restored Level, while intentionally preserving Center/Slope; authored nonzero Slope values in Warm/Pads never applied.
- Fix: Preserve Level together with Center/Slope for factory loading; keep complete user-preset recall. Put factory shapes entirely in nodes with zero Bend. Correct Warm's high-frequency direction, soften Bass Bus, add Pads upper-mid control and focus Lead near 3.5 kHz. Rename the artistic Equal Loudness weighting to Perceptual; it is not a calibrated ISO contour. Balanced and Drum Bus shapes remain unchanged.
- Files/paths: `plugin/src/curve_preset.rs`, `plugin/src/editor.rs`, `plugin/src/editor/layout.rs`; behavior and profile intent in `docs/gui.md#threshold-curve-presets`.
- Validation: `cargo test -p polarity_sc_dark --lib` passed 73 tests, 1 timing benchmark ignored. Added audible-range interpolation bounds, seven regional-contrast checks and host-gesture tests for factory/user parameter writes. `cargo build -p polarity_sc_dark` passed; existing vendored CLAP/VST3 warnings remain.
- Limits: No listening audition or host GUI validation. No bundle installation/public release. Existing project parameters and user JSON format remain unchanged; factory revisions apply on reselection.

## Upwards Gate controls touching footer — 2026-10-20

- Context: The 1360 × 620 editor at 100% zoom.
- Symptom: Gate Threshold and Knee reached the footer and their bottom edges were clipped.
- Cause: The fixed 226-point top-sections allocation left insufficient height for the lower control groups.
- Fix: Reduce that allocation to 210 points and reserve 12 points of bottom padding in the control column.
- Files/paths: `plugin/src/editor/theme.css`; layout contract in `docs/gui.md`.
- Validation: `rustup run stable cargo build -p polarity_sc_dark` passed with existing framework warnings. Windows dummy-backend standalone at 100% visually confirmed both complete gate sliders with approximately 15 points of clearance above the footer (`.tmp/gate-spacing.png`). `git diff --check` passed.
- Limits: Installed DAW plugin bundles were not replaced; host and other zoom levels were not rechecked.


## Signal Focus truncated release and misclassified moving pitch - 2026-10-20

- Context: Noise / All / Tonal focus in the existing spectral compressor, including all three threshold modes.
- Symptom: Attack/Release appeared ineffective away from All, and moving pitches leaked into the Noise selection.
- Root cause: A post-compressor confidence mask had its own fixed 20 ms decay. Silence reset tonal confidence toward Noise, truncating gain tails. Fixed +/-2-bin peak exclusions missed broader swept lobes, and per-bin confidence restarted as tones crossed bins.
- Fix: Track tonal, noise and full detector magnitude with the compressor's Attack/Release times and startup scale; normalize each component against the full detector, retaining classification in silence. Follow bounded spectral shoulders (up to 32 bins per side), and carry an already smoothed classification from the nearest moving peak within eight bins. Keep focus application after spectral smoothing and before Freeze capture. No new control or parameter ID; All retains its exact legacy gain path.
- Files/paths: `plugin/src/signal_focus.rs`, `plugin/src/compressor_bank.rs`, `plugin/src/editor/layout.rs`, `docs/dsp-pipeline.md`, `docs/params.md`.
- Validation: `rustup run stable cargo test -p polarity_sc_dark --lib --config 'profile.test.package.polarity_sc_dark.debug=0'`: 81 passed, one manual benchmark ignored. Coverage includes both focus endpoints, zero/long Attack and Release, silence tails, 48/96 kHz hop invariance, continuous glides, +/-24-bin sweeps, 6 Hz vibrato, changing noise, all-mode compressor release integration, All regression, Freeze/IR snapshots, and debug allocation guards. Release CLAP/VST3 bundles built successfully; existing vendored macro/import warnings remain. Both bundles were installed in the system Common Files CLAP/VST3 directories and verified against the built binaries with SHA-256.
- Performance: Release detector microbenchmark at 48 kHz stereo/16x overlap: 43.12 us per 2048-sample hop (1.62% of one core), 816.68 us per 32768-sample hop (1.91%). All: 0.05 us per stereo hop. These measure detector updates only, not total host/plugin CPU. Command: `rustup run stable cargo test -p polarity_sc_dark --release --lib signal_focus::tests::measure_detector_cost -- --ignored --nocapture`.
- Limits: Synthetic-signal validation; no listening audition of the user's material or DAW project-recall test. Very wide/weak/dense tonal regions can still have intermediate confidence. Do not normalize by the sum of independently timed components: that can cancel slow Attack when the opposite component reaches zero.

## Per-window events and input for live themes — 2026-10-21
- Context: NIH-plug/VIZIA theme preferences shared between open SC editors.
- Symptom/cause: the adapter used one process-global proxy queue despite entity
  IDs being local to each window. Background messages could reach another editor.
  The pinned Win32 child also did not focus itself for keyboard input.
- Fix: own and close a proxy inbox per ApplicationRunner; focus the clicked
  Win32 child and recover logical editing codes when hardware codes are absent.
  Settings actions explicitly release capture before changing view state; the
  custom hue/plane controls also clean up capture after release or cancellation.
- Paths: framework/vizia_baseview/src/{proxy,application,window}.rs,
  plugin/src/editor/settings.rs; see docs/theming.md for the feature contract.
- Validation: two adapter regression tests, 100 plugin tests, two running
  standalone processes synchronized, Escape and Tab navigation inspected.
- Limits: automation clipboard chords arrived as literal a/v; physical clipboard
  shortcuts, host recall and non-Windows integration still need manual QA.

## Pointer-local delayed hover help — 2026-10-21
- Context: Follow-up to the first GUI test's contained help panel.
- Symptom: Help appeared at a fixed bottom position, and hovering/manipulating controls could cancel or restart it unexpectedly.
- Cause: CSS fixed the overlay at top=500; the timer started on row entry rather than stationary hover. Consumed widget input bypassed the model. MouseOver for a new row can precede MouseOut for the old row, whose unconditional Clear erased the new help. Duplicate stationary pointer events also restarted the delay.
- Fix: Position a 420-point wrapped panel near the pointer, clamp horizontally and flip above using measured height. Observe input globally, cancel stale timers, require two seconds of quiet, ignore duplicate motion/two-point jitter, and suppress help during held-button gestures. Scope leave events to the owning row; Settings explicitly clears all help.
- Paths: `plugin/src/editor/{layout.rs,settings.rs,theme.css}`, `docs/gui.md`.
- Validation: Windows debug standalone build passed. Two focused regression tests passed for row ownership/stale timers/click cancellation/duplicate motion and edge positioning. Live dummy-backend checks at 100% confirmed delayed display, row switching, bottom-edge wrapping above the pointer, disappearance on dragging and reappearance after release. Screenshots are local ignored `.tmp/tooltip-*.png` files.
- Limits: Installed CLAP/VST3 bundles were not replaced. DAW integration, fractional DPI and other zoom/platform combinations were not rechecked.

## Full F: drive interrupted Rust linking — 2026-10-21
- Context: default debug standalone build for theme settings on Windows/MSVC.
- Symptom: LNK1106 / exit 1140, unable to seek while writing the standalone EXE.
- Cause: F: had about 49 KiB free; this project's debug incremental cache alone
  occupied about 6.6 GiB.
- Fix: `rustup run stable cargo clean -p polarity_sc_dark --profile dev` removed
  generated product artifacts (reported 8.8 GiB). Subsequent builds used
  `CARGO_INCREMENTAL=0` for this session, without changing repository profiles.
- Paths: target/debug/, .tmp/theme-*-build.log.
- Validation: default standalone and hot-reload builds succeeded after cleanup;
  source and installed plugin bundles were preserved.
- Recurrence (2026-10-23): the header layout build hit OS error 112 while
  archiving `libpolarity_sc_dark.rlib` with about 68 MiB free on F:. The same
  package-scoped dev cleanup reclaimed 6.2 GiB; rebuilt with `CARGO_INCREMENTAL=0`.

## Hover latency after pointer-local help — 2026-10-21
- Follow-up: this input-path cleanup did not resolve Robert's delayed highlighting. Actual frame timing identified the remaining debug-build stall; see the next entry.
- Context: Follow-up to the pointer-local tooltip change; Robert reported delayed parameter highlighting.
- Cause: The global observer forwarded every mouse move through an additional model event; real motion cancelled/rebuilt the scheduled-event heap. Live event tracing also found VIZIA's synthetic `MouseMove(NaN, NaN)` hit-test refreshes entering the help path and dismissing newly displayed help, causing repeated updates. The revised motion test initially treated NaN as movement; explicit finite-coordinate rejection is required.
- Fix: Keep raw motion in editor-local non-reactive cells. Hidden help only updates its activity timestamp; a single outstanding timer checks the deadline when it fires. Visible help emits one dismissal on real movement. Ignore synthetic non-finite motion and internal widget focus changes.
- Paths: `plugin/src/editor/layout.rs`, `docs/gui.md`.
- Validation: Three focused tests pass, including 10,000 motion updates without model-generation/timer churn, deferred display, one-shot dismissal, jitter/NaN/infinity rejection, stale row ownership and edge positioning. Windows debug standalone builds successfully; existing vendored warnings remain. Final 100% dummy-backend inspection confirmed help remains visible at rest and disappears on dragging while the slider highlights/updates; screenshots: `.tmp/tooltip-lag-verified*.png`.
- Limits: No quantitative end-to-end highlight-latency measurement or DAW/DPI matrix. Installed plugin bundles remain unchanged.

## Measured debug hover stall in VIZIA styling — 2026-10-21
- Context: Robert still observed roughly 200 ms before parameter highlighting after the help-input cleanup.
- Cause: Instrumenting events, bindings, graphics-context activation, styling and presentation reproduced ~170–180 ms in styling and ~190–215 ms affected frames in the unoptimized dev build. Events were sub-millisecond. Partial VIZIA-only optimization still left ~100 ms in styling; dependencies must be optimized together. An inherited 100 ms CSS fade was investigated and ruled out by testing the actual stylesheet cascade.
- Fix: Optimize external dev dependencies and the workspace GUI adapters, and use light product optimization while retaining product debug symbols/assertions. Keep `assert_no_alloc` debug assertions explicitly enabled: NIH-plug references its debug-only allocator type, so disabling that dependency's guards breaks compilation. Release settings and tooltip delay are unchanged.
- Paths: root `Cargo.toml`; behavior/scope in `docs/gui.md`. Temporary frame instrumentation was removed from `framework/vizia_baseview/src/{application,window}.rs` after measurement.
- Measurement: Windows standalone, dummy audio backend, 1360 × 654 design canvas at 100%, same drag path across controls. Final styling ~4–5 ms and affected frames ~6–8 ms. Local logs: `.tmp/hover-frame-profile.log` and `.tmp/hover-frame-final.log`; these measure editor phases, not OS/monitor end-to-end latency.
- Validation: Final standalone build without diagnostic instrumentation succeeded; three focused hover-help tests passed and `git diff --check` passed. Opened the rebuilt normal standalone for Robert to compare directly.
- Limits: No DAW/fractional-DPI/cross-platform latency matrix; installed CLAP/VST3 bundles were not replaced. Debug dependencies omit symbols, while product code retains them. Do not infer release acceptance from this local responsiveness check.

## Explicit label color for analyzer edit tabs - 2026-10-23

- Context: new Threshold/EQ buttons in the existing VIZIA analyzer toolbar.
- Symptom: button labels rendered almost black on the dark surface, although
  nearby ParamButton labels remained readable.
- Cause: the plain Button label did not inherit the same text styling as the
  existing parameter widgets.
- Fix: explicit semantic text color on `.curve-edit-tab label`, plus a fixed-width
  border and visible checked state; palette token replacement remains in use.
- Paths: `plugin/src/editor.rs`, `plugin/src/editor/theme.css`.
- Validation: final Windows debug standalone at 100% with dummy backend shows
  readable labels and a selected Threshold tab (`.tmp/eq-final.png`). Earlier
  live checks verified EQ creation, gain/frequency dragging, wheel Q and removal.
- DSP validation: final library suite passed 112 tests (one existing manual
  benchmark ignored); build passed with existing vendored warnings. New tests
  cover bell response, Q, additive bands, signal-level independence, stereo,
  all threshold modes, Focus/Smoothing independence, Freeze/IR and no allocations.
- Limits: audio-active DAW listening, host project recall and other zoom levels
  were not tested during this change. Installed CLAP/VST3 files were not replaced.
## Rust build warnings in CLAP and VST3 wrappers - 2026-10-23

- Context: Windows stable Rust release bundling.
- Symptom: unused `unsafe_clap_call` import and future-incompatible trailing
  semicolons reported at VST3 wrapper/export macro invocations.
- Cause: CLAP already imports macros through `#[macro_use]`; the extra re-export
  was unused. The pinned `vst3-com::vtable!` emitted an expression with a semicolon.
- Fix: remove the redundant CLAP re-export and patch `vst3-com` locally from
  original commit `b3ff4d775940f5b476b9d1cca02a90e07e1922a2`, removing that semicolon.
  Keep the existing locked VST3 bindings and procedural macro revisions.
- Paths: `framework/nih_plug/src/wrapper/clap/util.rs`, `framework/vst3-com/`,
  root `Cargo.toml` and `Cargo.lock`; provenance in `framework/vst3-com/PATCHES.md`.
- Validation: `rustup run stable cargo xtask bundle polarity_sc_dark --release`
  and the same command with `--locked` succeeded without compiler warnings,
  producing CLAP/VST3 bundles. Release library tests: 111 passed, one ignored.
- Limits: bundles were built locally; system-wide installation and DAW testing
  were not performed.


## Consistent editor control edges after rearrangement - 2026-10-23

- Context: alignment follow-up for the reorganized VIZIA editor.
- Symptom: inconsistent slider starts/ends, inset Dynamics rows, off-center
  Advanced text and a shorter preset dropdown made the layout look uneven.
- Cause: mixed inline-label and label-above layouts, a fractional 36% column,
  inherited `scroll_content` padding, differently sized inner dropdowns and
  inherited Button `.inner` alignment.
- Fix: use one paired-control component and integer 488-point column; explicitly
  remove inherited scroll padding; give both preset PickList/dropdown a 28-point
  height; align Advanced title/summary explicitly. Keep slider widgets mounted.
- Paths: `plugin/src/editor/layout.rs`, `plugin/src/editor/theme.css`, `docs/gui.md`.
- Validation: hot-reload library suite 113 passed/one ignored; hot-reload build
  passed. Framebuffer sampling confirmed all 14 main sliders at 226 x 26 pixels
  with identical column edges. Live 75%/100%, expanded Gate and preset-menu
  inspection passed; see `.tmp/spacing-*.png` and `spacing-geometry.json`.
- Limits: no DAW, fractional-DPI or non-Windows verification; no installed bundles
  replaced. In this pinned VIZIA version the content selector is `scroll_content`,
  not `.scroll-content`; Button contents also inherit the `.inner` class.

## Prototype-style slider controls — 2026-10-23

- Context: the rearranged GUI still used full-width filled value sliders instead
  of the prototype's thin tracks, light thumbs and separate numeric fields.
- Fix: `plugin/src/editor/strip_slider.rs` composes the existing NIH slider with
  a separate click-to-edit value. `layout.rs` uses it in the left panels;
  `theme.css` defines panel borders, compact Dynamics rows, stable mode-button
  geometry and centered Delta text. Advanced labels reserve extra width.
- The track has a 26-point hit area around its 14-point rail. Both track and
  text entry retain host gestures; parameter identities and DSP are unchanged.
- Validation: Windows dummy-backend preview at 100% confirmed mode selection,
  dragging, right-click reset, numeric keyboard submission, invalid-text
  rejection and expanded/scrolled Advanced layout. Screenshots are in ignored
  `.tmp/prototype-*.png`. Other hosts, platforms and fractional DPI are unverified.
- Test tooling: Computer Use `type_text` inserted the literal `v` in this native
  text field, so a rejected invalid input initially looked like a stale value.
  Actual `press_key` number input and Enter confirmed the accepted value and
  thumb update. Do not add refresh timers to compensate for failed paste input.
- The pinned VIZIA parser rejects `:focus-within`; use supported `:focus`.

## Advanced overlay and direct IR export — 2026-10-23

- Symptom: expanding Advanced required scrolling across wheel-sensitive sound
  parameters; a single-item export menu added an unnecessary interaction.
- Fix: `editor/layout.rs` keeps the main column fixed and mounts all six advanced
  controls in one centered overlay. Close, Escape and backdrop clicks dismiss it.
  The backdrop is a plain element with explicit full-parent dimensions, avoiding
  inherited button states and stretch sizing that only covered half the window.
- The analyzer toolbar has short separators between edit modes, curve actions
  and presets. Export IR is directly beside Freeze, with its snapshot guard intact.
- `editor.rs` waits for the asynchronous frozen snapshot at 250 ms intervals only
  while Freeze is active and export is unavailable; the timer stops once ready or
  unfreezing. Parameter events alone can arrive before the audio snapshot exists,
  leaving the previous export-availability flag stale.
- Validation: normal Windows build and 114 library tests passed (one existing
  manual benchmark ignored), including a delayed-host-application regression.
  Dummy-backend GUI at 100% confirmed complete overlay geometry, Escape and
  backdrop dismissal without triggering Freeze underneath, automatic export
  enablement and the direct Save dialog (cancelled without writing a file).
  Captures: `.tmp/overlay-final-open.png`, `overlay-ready.png`.
  DAW integration, other platforms and other zoom levels remain unverified for
  this overlay. Installed CLAP/VST3 binaries were not replaced.

## Mix drag accumulation and standalone native resizing — 2026-10-23

- Symptoms: Mix needed excessive dragging; enlarging the standalone frame left
  its embedded editor at the old size with black unused space.
- Causes: Mix restarted every pointer delta from the asynchronously confirmed
  parameter. The standalone ignored parent resize events. The VIZIA adapter's
  idle callback ran only on child input, delaying queued resize notifications.
- Fix: accumulate/clamp Mix gesture values locally, with a 100-logical-point
  sweep and tenfold Shift precision. Forward standalone logical dimensions to
  the editor, coalesce them, negotiate uniform 75–200% zoom/aspect bounds using
  the existing WindowModel, and refresh the footer from geometry. Invoke idle
  before each child frame; ignore native rounding echoes to avoid resize loops.
- Paths: `plugin/src/editor/{mix_knob,layout}.rs`, `framework/nih_plug/src/editor.rs`,
  `framework/nih_plug/src/wrapper/standalone/wrapper.rs`,
  `framework/nih_plug_vizia/src/{lib,editor,widgets}.rs`,
  `framework/vizia_baseview/src/window.rs`.
- Validation: Windows dev build passed; plugin 115 passed/one ignored, VIZIA
  integration three passed, adapter two passed. Tests cover no-input event
  dispatch, host rejection rollback, boundaries and fractional-DPI rounding.
  Dummy-backend GUI confirmed one short 100-point Mix drag to 0%; capture
  `.tmp/mix-resize-drag.png`. `git diff --check` passed.
- Limits: final native edge/maximize/menu interactions unverified after Computer
  Use returned `coordinate input geometry is unavailable` following rebuild.
  The pre-idle-fix maximize capture reproduces the original empty-area symptom
  and is not acceptance evidence. No DAW, other platform or installed-bundle test.
- Build pitfall: close running standalone processes before relinking the EXE;
  otherwise Windows returns access denied when Cargo replaces it.

## Musical timing shortcuts and ratio travel — 2026-10-27

- Context: note buttons above Attack/Release and improved low-ratio mouse precision.
- Symptom: the new 66-point timing row displaced Advanced below the footer on
  the original 654-point canvas. Changing the parameter skew itself would also
  alter existing normalized host automation.
- Fix: raise the design height to 694; map ratio travel only inside StripSlider
  with `ratio = 500^(position²)`, converting to the original host normalization
  when sending gestures. Keep the parameter declarations untouched.
- Tempo: publish optional transport BPM with a lock-free atomic store; read it
  in the editor at 4 Hz and at click time. Persist only the manual fallback.
- Paths: `plugin/src/tempo.rs`, `plugin/src/editor/{tempo_controls,strip_slider,layout}.rs`,
  `plugin/src/editor.rs`, `plugin/src/editor/theme.css`, `plugin/src/lib.rs`.
- Validation: stable Windows build; 119 library tests passed, one existing manual
  benchmark ignored. Coverage includes note calculations, balanced host gestures,
  host/manual switching, fallback state roundtrip, legacy state and unchanged ratio
  normalization. Dummy-backend GUI at 100% confirmed HOST/MANUAL displays, manual
  100 BPM entry, eighth-note Release at 250 ms (120 BPM) / 300 ms (100 BPM), ratio
  dragging and complete Advanced/footer clearance. Captures: `.tmp/tempo-*.png`.
- Limits: direct Bitwig tempo/automation/recall, other platforms and fractional
  DPI were not tested. Installed plugin bundles were not replaced.

## Standalone BPM locked to synthetic host tempo — 2026-10-27

- Symptom: a normal standalone launch showed HOST / 120 BPM and prevented manual input.
- Cause: the standalone wrapper supplies its own transport tempo (default 120),
  which the new editor incorrectly treated as DAW project data. Earlier manual
  fallback GUI verification used `--tempo 0` and missed the normal launch path.
- Fix: `TempoModel::read_host_bpm` ignores transport tempo for `PluginApi::Standalone`
  during initial model creation, polling and shortcut clicks. CLAP/VST3 still
  use host tempo when supplied. No vendored wrapper or DSP change is required.
- Paths: `plugin/src/editor/tempo_controls.rs`, `docs/gui.md`.
- Validation: stable Windows build passed; 120 library tests passed, one existing
  benchmark ignored. Regression coverage supplies standalone 120 BPM and checks
  manual edits/shortcut timing, with CLAP/VST3 host selection retained. Normal
  `--backend dummy` launch (no tempo override) showed MANUAL; GUI entry from 120
  to 90 BPM succeeded. Captures: `.tmp/tempo-standalone-{default,focus,90}.png`.

## Low-frequency analyzer clipping and FFT frequency mapping — 2026-10-27

- Context: FFT window size 2048 with upwards compression.
- Symptom: A blue gain sliver appeared at the left edge without a matching spectrum line.
- Root cause: The 30 Hz plot boundary hid the first non-DC bin center at 44.1/48 kHz, while its gain rectangle extended into view. Both drawing paths also divided by the bin count instead of the number of intervals between DC and Nyquist.
- Fix: Start the axis and first guide at 20 Hz; share the corrected bin-frequency mapping between spectrum lines and gain rectangles. Audio processing and parameter ranges are unchanged.
- Files: `plugin/src/editor/analyzer.rs`, `docs/gui.md`.
- Validation: All five analyzer unit tests passed, including bin centers, half-bin edges, Nyquist and first-bin visibility at FFT size 2048. `rustup run stable cargo build -p polarity_sc_dark` passed; `git diff --check` passed. Live DAW rendering was not inspected and installed plugin bundles were not replaced.
