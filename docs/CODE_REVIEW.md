# Plugin Code Review — Polarity-SC-Dark

Scope: everything under [plugin/src](plugin/src). The vendored
`framework/` crates were not reviewed.

Legend:

- **BUG** — observable wrong behavior
- **PERF** — CPU or memory waste
- **DEAD** — unused / obsolete code
- **SMELL** — risky or brittle pattern worth tightening

---

## 1. Real bugs

### 1.1 BUG — channel-count re-allocation uses the old count

[plugin/src/lib.rs](plugin/src/lib.rs#L388-L390)

```rust
if self.stft.num_channels() != num_output_channels {
    self.stft = util::StftHelper::new(self.stft.num_channels(), MAX_WINDOW_SIZE, 0);
}
```

The condition checks for a mismatch but the replacement passes
`self.stft.num_channels()` (the old count). As a result the `StftHelper`
is recreated with the same channel count it already had. If a host
switches the plugin between mono (layout #2) and stereo (layout #1)
without a fresh instantiation, the STFT will silently operate with the
wrong number of ring buffers. Should be `num_output_channels`.

### 1.2 BUG — Match button can race when clicked repeatedly

[plugin/src/editor/match_button.rs](plugin/src/editor/match_button.rs#L70-L94)

Every click spawns a new OS thread that polls `take_finished_result()`
with a 15 s deadline. A previous polling thread remains alive, and
`MatchRuntime::request()` resets the state to `Requested`. Whichever
thread calls `take_finished_result` first wins, so the *older* thread
can consume the result of the *newer* measurement, emitting a
`MatchEvent::Result` for the wrong press. Either serialize with a
single persistent worker, or store/compare a request-id in
`MatchRuntime`.

### 1.3 BUG — `frozen_gain_difference_db` can be smaller than `buffer.len()`

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L1070)

In `compress()` / `compress_sidechain_match()` the assertions cover
every per-bin vector except `frozen_gain_difference_db[channel_idx]`.
`update_capacity()` only reserves capacity (no resize), so if the
audio thread ever calls `compress()` between `update_capacity()` and
`resize()` (e.g. a future code path, or a buggy init), indexing
`frozen_gain_difference_db[bin_idx]` panics or reads stale data.
Add the same `assert!(... == buffer.len())` check for consistency.

---

## 2. Performance / memory

### 2.1 PERF — unnecessary `Mutex` on the analyzer triple-buffer

[plugin/src/editor.rs](plugin/src/editor.rs#L60-L63),
[plugin/src/editor/analyzer.rs](plugin/src/editor/analyzer.rs#L87-L89)

`analyzer_data` and `frozen_ir_data` are both wrapped in `Arc<Mutex<…>>`
even though `triple_buffer::Output` is designed for a single reader and
does not need locking. The draw callback locks the mutex on every
frame. Because the mutex is never contended (only one widget reads),
this is pure overhead. Replace with a single-owner handle passed to
the view, or `Rc<RefCell<…>>` scoped to the GUI thread.

### 2.2 PERF — delta-mode copies the buffer twice

[plugin/src/lib.rs](plugin/src/lib.rs#L556-L584)

The delta path:

1. copies wet into `delta_dry_buffer`,
2. overwrites the buffer with dry via `mix_in_dry(ratio=0)` (another copy),
3. subtracts `delta_dry_buffer` from the buffer.

A single fused pass reading dry directly from the delay line and
writing `dry - wet` into the output buffer halves the memory traffic.
`delta_dry_buffer` can then be dropped entirely.

### 2.3 PERF — `apply_output_gain` re-borrows on every sample

[plugin/src/lib.rs](plugin/src/lib.rs#L781-L789)

Minor, but the inner loop is a good candidate for
`channel.iter_mut().for_each(|s| *s *= output_gain)` and branchless
execution. Also, the `if output_gain == 1.0` early-out compares an
`f32` for exact equality — fine for the default-gain case, but the
smoothed version stored in `FloatParam` means any user move away from
0 dB keeps the multiply active forever. Not a problem, just worth
knowing.

### 2.4 PERF — huge fixed-size arrays copied on the audio thread

[plugin/src/analyzer.rs](plugin/src/analyzer.rs#L43-L48),
[plugin/src/frozen_ir.rs](plugin/src/frozen_ir.rs#L13-L21)

- `AnalyzerData` ≈ 64 kB (two `[f32; 16385]` arrays + params).
- `FrozenIrData` ≈ 132 kB (`[[f32; 16385]; 2]`).

Every `publish()` triple-buffer write swaps one full buffer; no
allocation, but 64–132 kB of cache traffic per STFT tick (analyzer)
and per freeze state change (IR). `publish_frozen_ir_unavailable` also
zeroes the full 132 kB array even when the user never uses freeze.
Consider:

- Only publishing the first `num_bins` entries (needs a different
  layout, e.g. small header + `Vec<f32>` slice length).
- Not republishing an "unavailable" snapshot until the editor actually
  needs it.

The 8 MB `std::thread::Builder` stack in
[plugin/src/main.rs](plugin/src/main.rs#L7-L10) and in the freeze
tests is a direct symptom of these oversized structs occasionally
ending up on the stack (e.g. `.read().clone()` in tests).

### 2.5 PERF — CSS hot-reload leaks the stylesheet on every open

[plugin/src/editor.rs](plugin/src/editor.rs#L162-L168)

`Box::leak(css.into_boxed_str())` accumulates one copy per editor
(re)open. Developer-only feature, but worth a note / cleanup: keep the
CSS in a `static Mutex<Option<&'static str>>` and leak once.

### 2.6 PERF — per-click OS thread for Match polling

[plugin/src/editor/match_button.rs](plugin/src/editor/match_button.rs#L77-L94)

Spawning a full OS thread just to `thread::sleep(100ms)` for up to
15 s is heavy. Cheaper approaches: a single persistent worker woken by
a `Condvar`, or a vizia `Timer` (the comment says it does not fire on
`vizia_baseview`, but a `cx.schedule_emit` / idle callback works and
avoids the thread entirely). Also see Bug 1.2.

### 2.7 PERF — `Ordering::SeqCst` everywhere

Throughout [plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs)
the "should update X" flags use `SeqCst` for both store and
`compare_exchange`. These flags are independent of any other memory
and only need single-flag happens-before, so `Ordering::Relaxed`
(store) + `Ordering::AcqRel` (`compare_exchange`) is sufficient and
faster on ARM/ARM64. Low-impact on x86, measurable on Apple Silicon.

---

## 3. Dead / obsolete code

All of these are currently kept alive only by `#[allow(dead_code)]`
/ `#[allow(unused)]` suppressions.

### 3.1 DEAD — unused constants

[plugin/src/lib.rs](plugin/src/lib.rs#L40-L55)

`MIN_WINDOW_SIZE`, `DEFAULT_WINDOW_SIZE`, `MIN_OVERLAP_TIMES`,
`DEFAULT_OVERLAP_TIMES`, `MAX_OVERLAP_TIMES` are all unused. Either
remove them or drop the `#[allow(dead_code)]` (compile will then tell
you exactly which are referenced elsewhere).

### 3.2 DEAD — `HIGH_FREQ_RATIO_ROLLOFF_FREQUENCY`

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L39-L41)

Only the `_LN` form is used; the raw-Hz constant is `#[allow(unused)]`
and can be removed.

### 3.3 DEAD — analyzer range constants

[plugin/src/editor/analyzer.rs](plugin/src/editor/analyzer.rs#L29-L33)

`FREQ_RANGE_START_HZ` / `FREQ_RANGE_END_HZ` are unused; only the `_LN`
versions are referenced.

### 3.4 DEAD — `MixingStyle::EqualPower`

[plugin/src/dry_wet_mixer.rs](plugin/src/dry_wet_mixer.rs#L32-L37)

Only `MixingStyle::Linear` is ever passed in (lib.rs calls all pass
`Linear`). The whole enum can be removed and `mix_in_dry` simplified,
dropping the `match style { ... }` branch and the `.sqrt()` path.

### 3.5 DEAD — `Curve::evaluate_linear`

[plugin/src/curve.rs](plugin/src/curve.rs#L55-L60)

Marked `#[allow(unused)]`. The `_ln` variant is the only caller.
Remove.

### 3.6 DEAD — commented-out `auto_makeup_gain` parameter

[plugin/src/lib.rs](plugin/src/lib.rs#L144-L148),
[plugin/src/lib.rs](plugin/src/lib.rs#L464)

A `BoolParam` + a TODO in `process()`. Either implement it or delete
the TODO + the commented param. Shipping parameters half-wired up
invites confusion and automation-compatibility regressions.

### 3.7 DEAD — TODOs that are stale

- [plugin/src/analyzer.rs](plugin/src/analyzer.rs#L49) — "Include the threshold curve … omit this and implement it in a nicer way for the premium Spectral Compressor." The premium-SC context is not relevant here; remove.
- [plugin/src/lib.rs](plugin/src/lib.rs#L304) — "still enable per-block smoothing" TODO.
- [plugin/src/editor/analyzer.rs](plugin/src/editor/analyzer.rs#L95) — frequency range overlay.
- [plugin/src/dry_wet_mixer.rs](plugin/src/dry_wet_mixer.rs#L43) — buffer-sizing optimization.

Either file issues for them or drop the comments.

### 3.8 DEAD — `MatchMeter::measured_values`

[plugin/src/match_level.rs](plugin/src/match_level.rs#L104),
[plugin/src/match_level.rs](plugin/src/match_level.rs#L144)

`measured_values` is always `measured_frames * buffer.channels()` and
is only used once when computing the mean. The multiplication can be
inlined at the call site; the field and its updates can be removed.

### 3.9 DEAD — `#[allow(dead_code)] pub mod theme;`

[plugin/src/editor.rs](plugin/src/editor.rs#L42)

Several color constants in [plugin/src/editor/theme.rs](plugin/src/editor/theme.rs)
are compiled but never referenced. Dropping the allow + the unused
colors will keep the theme module honest.

---

## 4. Problematic patterns (SMELL)

### 4.1 SMELL — `unsafe { get_unchecked(...) }` after matching asserts

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L989-L1032)
and several more sites.

The file asserts `self.downwards_thresholds_db.len() == buffer.len()`
etc. immediately before a loop bounded by `buffer` length. With the
assertions in place, modern rustc already elides bounds checks for
`slice[bin_idx]` in that loop, so the `unsafe { get_unchecked }`
provides little-to-no benefit but does introduce a UB hazard if any
future refactor drops an assert. Recommend:

- remove the `unsafe` blocks and use regular indexing; verify with
  `cargo asm` / `cargo bench` that the hot loop is unchanged;
- or consolidate into a single `debug_assert_eq!` at function entry +
  `SAFETY:` block with a clear invariant.

### 4.2 SMELL — `self.plan_for_order.as_mut().unwrap()` on audio thread

[plugin/src/lib.rs](plugin/src/lib.rs#L487)

If a host skips `initialize()` for any reason (unlikely but possible
during state restore corner cases) this panics on the audio thread.
Cheap fix: build the plan in `Default::default()` and drop the
`Option`.

### 4.3 SMELL — `.lock().unwrap()` on GUI-critical mutexes

[plugin/src/editor/analyzer.rs](plugin/src/editor/analyzer.rs#L87),
[plugin/src/editor/export_ir_button.rs](plugin/src/editor/export_ir_button.rs#L55-L58),
[plugin/src/editor.rs](plugin/src/editor.rs#L101-L103).

Poisoning from any panic in the editor makes the plugin permanently
unresponsive. If 4.1 Mutex is kept, use `lock().unwrap_or_else(|e|
e.into_inner())` or switch to `parking_lot`.

### 4.4 SMELL — envelope timing-scale drift depends on iteration order

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L850-L853)

`envelope_followers_timing_scale` is advanced only when
`channel_idx == self.envelopes.len() - 1`. This assumes channels are
always processed in ascending order starting at 0 *and* that every
channel is visited each block. It happens to hold for
`StftHelper::process_overlap_add*`, but a regression there would
silently stall the fade-in. Either guard with a per-block flag or
advance the scale once per *frame block*, outside the channel loop.

### 4.5 SMELL — `Box::leak` for CSS (see 2.5)

### 4.6 SMELL — `clear_frozen_gain_snapshots` double-write

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L1201-L1216)

`sync_freeze_state(true, ...)` calls `clear_frozen_gain_snapshots(...)`
(which sets `freeze_was_active = false`) and then immediately sets
`self.freeze_was_active = true`. Not wrong, but confusing. Make
`clear_frozen_gain_snapshots` take a `new_active: bool` or just leave
`freeze_was_active` untouched inside the clear helper.

### 4.7 SMELL — `ExportUiModel::Poll` never ticks

[plugin/src/editor.rs](plugin/src/editor.rs#L92-L97)

The comment in `match_button.rs` notes that `vizia_baseview` doesn't
drive timers. The same limitation silently applies to the `Poll` event
here, which only emits once at build time. As a result `can_export`
only reflects the state at editor open; if freeze is engaged after
that, the Export IR button stays disabled until the editor is
reopened. This is currently latent because the `MatchEvent` handler
happens to be the only thing re-triggering UI updates via param
changes; a real fix is needed (subscribe to freeze param changes, or
schedule polls from the audio thread via an atomic flag the GUI reads
each frame).

### 4.8 SMELL — giant `FrozenIrData` cloned on GUI thread

[plugin/src/editor/export_ir_button.rs](plugin/src/editor/export_ir_button.rs#L55-L58)

`frozen_ir_data.lock().unwrap().read().clone()` copies ~132 kB on the
GUI thread before moving it to the export worker. Fine for a one-shot
button press, but it's worth switching to a move-only handoff if the
structure grows.

### 4.9 SMELL — hard-coded VST3 class id derived from a string literal

[plugin/src/lib.rs](plugin/src/lib.rs#L797)

`*b"Polarity-SC-Dark"` happens to be 16 bytes, but a one-character
rename will silently fail to compile — no real issue today, but worth
a `const _: [u8; 16] = ...` static assertion to future-proof.

---

## 5. Missing / weakly-checked

- **No CI lint config** for `#[deny(warnings)]` or `clippy::pedantic`
  on the `plugin/` crate (only seen workspace default). Given the
  amount of `#[allow(dead_code)]`, enabling `-D warnings` after the
  dead-code cleanup would keep the codebase honest.
- **No integration test** covers the channel-count change path that
  hit bug 1.1.
- **No saturation / NaN guard** on the `first_non_dc_bin_idx`
  computation in [plugin/src/lib.rs](plugin/src/lib.rs#L492-L496).
  With pathological sample rates or window sizes it could exceed
  `num_bins`. Unlikely in practice given the allowed ranges, but one
  `.min(num_bins)` would cost nothing.
- **No documented invariant** on `update_capacity` vs `resize`. They
  must always be called together in that order; a doc-comment on
  `update_capacity` saying "you must call `resize()` before the next
  `process()`" would prevent future regressions that would trigger
  bug 1.3.

---

## 6. Recommended minimum-risk fixes (by priority)

1. Fix bug 1.1 — pass `num_output_channels` to `StftHelper::new`.
2. Fix bug 1.2 — single-flight the match polling worker.
3. Delete dead code listed in §3 (keeps future diffs clean).
4. Replace the `Mutex<Output<…>>` pair with single-owner handles
   (§2.1).
5. Remove unnecessary `unsafe { get_unchecked }` blocks (§4.1) —
   benchmark before/after to confirm no regression.
6. Fuse delta-mode copies (§2.2) and remove `delta_dry_buffer`.
7. Address `ExportUiModel::Poll` never ticking (§4.7).

Everything else is cleanup / optional.

---

# Second Pass — Follow-up Review

Scope: same as above, re-walked after the fixes from §6 landed.

## A. Previously-flagged items that are FIXED

| Prior ID | Status |
|---|---|
| **1.1** channel-count re-allocation | Fixed — [plugin/src/lib.rs](plugin/src/lib.rs#L376) now passes `num_output_channels`. |
| **1.2** Match poll thread race | Fixed — [plugin/src/editor/match_button.rs](plugin/src/editor/match_button.rs#L94-L100) uses a `poll_worker_active` `compare_exchange` guard. |
| **1.3** `frozen_gain_difference_db` assert | Fixed — both `compress()` and `compress_sidechain_match()` now assert the per-channel vector length. |
| **2.2** delta-mode double copy | Fixed — `DryWetMixer::subtract_from_dry` fuses the pass; `delta_dry_buffer` removed. |
| **2.7** SeqCst atomics | Fixed — flags now use `Relaxed` store / `AcqRel`+`Acquire` CAS. |
| **3.4** `MixingStyle::EqualPower` | Fixed — enum and `match style` removed from `mix_in_dry`. |
| **3.5** `Curve::evaluate_linear` | Fixed — gone. |
| **3.8** `MatchMeter::measured_values` | Fixed — computed inline from `measured_frames * buffer.channels()`. |
| **4.1** `unsafe { get_unchecked }` in compress loops | Fixed — `compress()` / `compress_sidechain_match()` now use plain indexing under the length asserts. |
| **4.2** `plan_for_order.as_mut().unwrap()` | Fixed — now an owned array `[Plan; …]`, no `Option`. |
| **4.6** `clear_frozen_gain_snapshots` double-write | Fixed — helper now takes `freeze_active: bool`. |
| **4.7** `ExportUiModel::Poll` never ticking | Fixed — [plugin/src/editor.rs](plugin/src/editor.rs#L127-L136) drives `Poll` from a background thread. |
| **4.9** VST3 class-id length | Fixed — `const VST3_CLASS_ID_BYTES: [u8; 16]` enforces 16 bytes at compile time. |
| **§5** `first_non_dc_bin_idx` overflow | Fixed — [plugin/src/lib.rs](plugin/src/lib.rs#L478-L483) now `.min(num_bins)`. |

## B. Still-present items

### B.1 PERF — `Arc<Mutex<…>>` still wraps both triple-buffer outputs

[plugin/src/editor.rs](plugin/src/editor.rs#L68-L72),
[plugin/src/editor/analyzer.rs](plugin/src/editor/analyzer.rs#L80-L85).

Same as §2.1. The draw callback locks every frame; `frozen_ir_data` is
now also locked from the 10 Hz poll thread so there is light (but
real) contention.

### B.2 PERF — `ExportUiModel` poll worker is a permanent 10 Hz OS thread

[plugin/src/editor.rs](plugin/src/editor.rs#L127-L136) sleeps 100 ms in
a loop for the entire lifetime of the editor. Not expensive, but the
Export button only changes state when freeze toggles — subscribe to
that param / drive via a small atomic flag instead.

### B.3 PERF — `MatchButton` still spawns a fresh OS thread per click

[plugin/src/editor/match_button.rs](plugin/src/editor/match_button.rs#L100-L118).
Could be replaced with the same `cx.spawn` poll worker the export
model now uses, or merged into it.

### B.4 PERF — `AnalyzerData` / `FrozenIrData` still 64 kB / 132 kB plain arrays

[plugin/src/analyzer.rs](plugin/src/analyzer.rs#L29-L48),
[plugin/src/frozen_ir.rs](plugin/src/frozen_ir.rs#L18-L34). Every
publish swaps a full copy through the triple buffer;
`publish_frozen_ir_unavailable` still zeroes the whole array on every
freeze-off. The 8 MB stack-size hack in
[plugin/src/main.rs](plugin/src/main.rs#L7-L10) exists because of
this.

### B.5 PERF — CSS hot-reload still `Box::leak`s

[plugin/src/editor.rs](plugin/src/editor.rs#L244-L248). Dev-only, but a
leak per editor open. See §2.5.

### B.6 PERF — `compress_sidechain_match` recomputes knee coefficients per-bin

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L1108-L1134).
Known / documented as intentional because the sidechain scales the
threshold, but on long windows (16385 bins × 2 channels) this is ≈ two
`downwards_soft_knee_coefficients` + two `upwards_soft_knee_coefficients`
calls per bin. Adds up at small block sizes.

### B.7 BUG (latent) — `nih_debug_assert_eq!` on bin count is debug-only

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L666).
The inner `compress*` routines assert every per-bin vector, but the
top-level bin-count check is debug-only. A release build will continue
if some future refactor forgets to call `resize()`. Promote to
`assert_eq!` or document the invariant with a `SAFETY:` note.

### B.8 BUG (latent) — `FrozenIrData.num_channels` silently clamps to 2

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L624) and
[…L649](plugin/src/compressor_bank.rs#L649):

```rust
snapshot.num_channels = self.frozen_gain_difference_db.len().min(2);
```

Current IO layouts only declare mono + stereo, so this is fine today.
If a new layout is added, IR export will silently drop higher
channels. Either `debug_assert!(len <= MAX_IR_CHANNELS)` or log.

### B.9 PERF/BUG — analyzer data accumulates while editor is closed

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L745-L751).
`gain_difference_db[bin_idx] += …` runs unconditionally inside
`compress()` / `compress_sidechain_match()`; the zero-out at
`channel_idx == 0` is gated by `should_update_analyzer_data`. When the
editor is closed the triple-buffer input keeps accumulating forever
until the editor is reopened. Not a hazard (never published), but
wasted work and potential `f32 -> inf` pileup in very long sessions.

### B.10 SMELL — hot-reload worker swallows `ContextProxy` shutdown via `is_err()`

[plugin/src/editor.rs](plugin/src/editor.rs#L127-L136) works but is the
kind of thing that looks fine while silently stopping. A short comment
explaining the termination path would help future readers.

### B.11 SMELL — `cfg!(not(windows))` on plugin-title click

[plugin/src/editor.rs](plugin/src/editor.rs#L289) disables URL opening
on Windows without a comment explaining why. Either document it or
re-enable + test.

### B.12 SMELL — `process_stft_main` has 10+ arguments

[plugin/src/lib.rs](plugin/src/lib.rs#L601). The
`#[allow(clippy::too_many_arguments)]` is a signal that the signature
has outgrown the function; consider a `StftCtx` struct.

### B.13 DEAD — remaining stale TODOs

- [plugin/src/lib.rs](plugin/src/lib.rs#L286) — `// TODO: Set nicer default values for these things`.
- [plugin/src/lib.rs](plugin/src/lib.rs#L335-L338) — "Bit of a hacky way to set the default values differently for upwards and downwards compressors".
- [plugin/src/editor/theme.rs](plugin/src/editor/theme.rs#L24) — "Some constants are intentionally kept for theme completeness even if unused in code"; verify the `#[allow(dead_code)]` is still needed.

## C. New findings

### C.1 BUG (latent) — misleading name `octave_fraction`

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L1291-L1295).
`octave_fraction = ln_freq / HIGH_FREQ_RATIO_ROLLOFF_FREQUENCY_LN`
is `ln(Hz) / ln(22050)`, not an octave fraction. For `ln_freq < 0`
(frequencies below 1 Hz) the factor goes negative and `ratio_recip`
can exceed 1, i.e. *inverse* rolloff. In practice the DC bin is kept
at `ln_freq = 0` and real bins are always ≥ 0.0, so this is latent.
Worth a one-line comment or `.max(0.0)`.

### C.2 BUG — match deadline silently drops the result

[plugin/src/editor/match_button.rs](plugin/src/editor/match_button.rs#L109-L118).
The poll worker has a 15 s deadline but
`MATCH_DURATION_SECONDS = 5.0`. If the host stops calling `process()`
for >15 s (track disarmed, offline bounce paused, etc.) the worker
exits without notifying the UI, and the status label stays on
"Matching…". Emit a `MatchEvent::Result(MatchResult::Failed)` from the
poll worker when the deadline elapses.

### C.3 SMELL — `MatchRuntime::take_finished_result` two-phase CAS

[plugin/src/match_level.rs](plugin/src/match_level.rs#L99-L130). Two
separate CASes (Ready→Idle then Failed→Idle) without a single-shot
claim. If `request()` runs between the two checks the function can
return `None` for a Ready state that was replaced by a new Requested
state. Low risk (needs rapid Match clicks), but the cleanest fix is to
load the current state once, then CAS only that value.

### C.4 SMELL — `apply_output_gain` exact-f32 equality fast path

[plugin/src/lib.rs](plugin/src/lib.rs#L666-L668).
`if output_gain == 1.0 { return; }` is correct for the unchanged-default
case but never triggers after the user touches the parameter. Benign,
but worth a note.

### C.5 SMELL — `.expect()` inside `render_frozen_ir` worker

[plugin/src/frozen_ir.rs](plugin/src/frozen_ir.rs#L213-L233). The
RealFFT `process_with_scratch` calls use `.expect()`; a panic here
aborts the process on unwind-abort profiles. Returning `Result` all
the way through would match the rest of `render_frozen_ir`.

### C.6 SMELL — `write_frozen_ir_wav` interleave loop

[plugin/src/frozen_ir.rs](plugin/src/frozen_ir.rs#L261-L271) uses
`rendered[0].len()` to drive iteration but iterates
`rendered.iter().take(snapshot.num_channels)`. Today
`rendered.len() == snapshot.num_channels`; a
`debug_assert_eq!(rendered.len(), snapshot.num_channels)` documents
the invariant.

### C.7 SMELL — `compress_sidechain_match` inner `O(C)` channel-link sum

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L1083-L1098).
Each bin does a channel-linked sum across
`sidechain_spectrum_magnitudes`. For wider channel layouts this
becomes `O(C)` per bin — consider precomputing a
`linked_sidechain_magnitude[bin_idx]` array once per block.

---

## D. Recommended minimum-risk fixes (this pass)

1. Promote the `nih_debug_assert_eq!(buffer.len(), self.ln_freqs.len())` at
   the top of `CompressorBank::process` to a plain `assert_eq!` (B.7).
2. Emit `MatchResult::Failed` from the match poll worker when the 15 s
   deadline expires so the UI can't latch on "Matching…" (C.2).
3. Skip the `gain_difference_db[bin_idx] +=` accumulator while the
   editor is closed, or clear it each block (B.9).
4. Drop the `Arc<Mutex<…>>` wrapping on both triple-buffer outputs
   (still §2.1 / B.1) — biggest single cleanup left.
5. Replace the `ExportUiModel::Poll` sleep-loop thread with freeze-param
   subscription + a cheap `AtomicBool` flag polled on the existing
   vizia event loop (B.2).
6. Add `debug_assert!(self.frozen_gain_difference_db.len() <= MAX_IR_CHANNELS)`
   where `num_channels` is clamped to 2 (B.8).

Everything else is cleanup / optional. The codebase is markedly better
than at the first review; what remains is mostly ergonomic and PERF
polish.

---

# Third Pass — Follow-up Review

Scope: same as above, re-walked after the second-pass fixes landed.

## E. Second-pass items that are FIXED

| Prior ID | Status |
|---|---|
| **B.1** `Arc<Mutex<Output<…>>>` | Fixed (in spirit) — now `Arc<AtomicRefCell<…>>`, so no lock contention or poisoning. The `Arc` wrapper remains but the real perf/robustness issue is gone. |
| **B.2** `ExportUiModel` 10 Hz poll thread | Fixed — the sleep-loop worker is gone; `refresh_export_availability` runs on every event. (See new finding F.1.) |
| **B.3** Per-click OS thread for Match | Fixed — [plugin/src/editor/match_button.rs](plugin/src/editor/match_button.rs#L96-L160) now uses a single persistent worker woken via `Condvar` + sequence counter. (See new finding F.2.) |
| **B.5** CSS hot-reload `Box::leak` | Fixed — `cx.add_stylesheet(css_path.clone())` is called with the `PathBuf` directly; no leak. |
| **B.7** `nih_debug_assert_eq!` on bin count | Fixed — [plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L673) is now a plain `assert_eq!`. |
| **B.9** Analyzer data accumulates while editor closed | Fixed — `should_update_analyzer_data` now gates the per-bin `+=` inside `compress()` / `compress_sidechain_match()`. |
| **B.10** Hot-reload worker termination path | Fixed — the worker is gone. |
| **B.11** `cfg!(not(windows))` on plugin title | Fixed — [plugin/src/editor.rs](plugin/src/editor.rs#L250-L256) now always calls `open::that`. |
| **B.12** `process_stft_main` argument list | Fixed — `StftMainConfig` struct groups the immutable args and the `#[allow(clippy::too_many_arguments)]` is gone. |
| **B.13** Stale TODOs | Fixed — no `TODO` / `FIXME` / `XXX` / `HACK` comments remain anywhere under `plugin/src/`. |
| **C.1** Misleading `octave_fraction` sign | Fixed — `(ln_freq / HIGH_FREQ_RATIO_ROLLOFF_FREQUENCY_LN).max(0.0)` in both rolloff loops. |
| **C.2** Match deadline dropped result silently | Fixed — the poll worker now resets the deadline on a new request sequence and emits `MatchResult::Failed` on timeout. |
| **C.3** `MatchRuntime::take_finished_result` two-phase CAS | Fixed — [plugin/src/match_level.rs](plugin/src/match_level.rs#L101-L135) loads the state once and CASes only the observed value. |
| **C.4** `apply_output_gain` exact-f32 equality | Fixed — [plugin/src/lib.rs](plugin/src/lib.rs#L662-L669) uses a `1.0e-6` epsilon. |
| **C.5** `.expect()` on FFT plans in `render_frozen_ir` | Fixed — [plugin/src/frozen_ir.rs](plugin/src/frozen_ir.rs#L206-L254) propagates errors via an `Option<String>` captured in the closure and returns them as `Err`. |

## F. Still-present items

### F.1 PERF/SMELL — `ExportUiModel` refreshes on every event

[plugin/src/editor.rs](plugin/src/editor.rs#L141-L171).

`self.refresh_export_availability()` runs at the end of *every* event
the model sees — hovers, redraws, param changes, match events. Each
call does `AtomicRefCell::borrow_mut()` + a triple-buffer `read()`.
Cheap, but it has two drawbacks:

- Wasted work on high-frequency event streams.
- It relies on *some* UI event happening for `can_export` to update.
  Audio-thread-driven changes (e.g. `publish_frozen_ir_unavailable`
  called from `resize()` on a window-size change, or a mode switch
  that disables freeze support) will only be reflected next time the
  user moves the mouse over the editor.

A freeze-param lens binding (or an explicit subscription to the
frozen-IR triple buffer's "fresh data" signal) would fix both.

### F.2 BUG — Match poll worker leaks per editor open

[plugin/src/editor/match_button.rs](plugin/src/editor/match_button.rs#L96-L160).

The persistent worker blocks on the `Condvar` waiting for a new
request. When the editor closes, `MatchButton` drops its handle to
`poll_request_sequence`, but the worker thread holds its own clone, so
the `Arc` never reaches zero and the thread is never woken. Result:
one leaked OS thread + one leaked `MatchRuntime` reference per
editor open. Fixes:

- Wrap the sequence payload in an `Option<u64>` / add a "shutdown"
  sentinel, and drop it from `MatchButton::drop`, then notify.
- Or store a `Weak<…>` inside the worker and break the loop when it
  fails to upgrade.
- Or use `proxy.emit(...).is_err()` as the shutdown signal *after* a
  non-blocking state probe, instead of parking forever before the
  first probe.

### F.3 SMELL — `AtomicRefCell` can panic if draw + event race

[plugin/src/editor/analyzer.rs](plugin/src/editor/analyzer.rs#L84-L85),
[plugin/src/editor/export_ir_button.rs](plugin/src/editor/export_ir_button.rs#L73-L77),
[plugin/src/editor.rs](plugin/src/editor.rs#L118-L125).

Unlike `Mutex`, `AtomicRefCell` aborts (panics) on overlapping
`borrow_mut()` calls. Vizia dispatches `draw` and `event` on the same
thread so this is latent today, but a future refactor that schedules
any of these from a worker (or a nested event from inside `draw`) will
produce a hard-to-debug panic. Either:

- Use `try_borrow_mut()` + graceful skip in `draw`.
- Or keep `triple_buffer::Output<…>` as a single-owner handle moved
  into the view (the original §2.1 suggestion).

### F.4 PERF — `AnalyzerData` / `FrozenIrData` still 64 kB / 132 kB plain arrays

Same as B.4 — unchanged. Still the reason for the 8 MB stack size in
[plugin/src/main.rs](plugin/src/main.rs#L7-L10).

### F.5 PERF — `compress_sidechain_match` still recomputes knees + `O(C)` link sum

[plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L1108-L1125)
and [L1133-L1145](plugin/src/compressor_bank.rs#L1133-L1145).
B.6 and C.7 remain — knee coefficients are recomputed per bin because
the sidechain scales the threshold, and the channel-linked sidechain
magnitude is summed inline per bin. For a 32k window / 2 channels the
inner loop does ≈ 4 divs + a C-way sum per bin per STFT tick.
Precomputing a `linked_sidechain_magnitude[bin_idx]` array once per
block is the straightforward fix for the `O(C)` part.

### F.6 BUG (latent) — `FrozenIrData.num_channels` silently clamps to 2

Unchanged from B.8. [plugin/src/compressor_bank.rs](plugin/src/compressor_bank.rs#L628)
and [L652](plugin/src/compressor_bank.rs#L652) still do
`self.frozen_gain_difference_db.len().min(2)` with no assertion that
the real channel count is `<= MAX_IR_CHANNELS`.

### F.7 SMELL — `write_frozen_ir_wav` interleave loop

Unchanged from C.6. [plugin/src/frozen_ir.rs](plugin/src/frozen_ir.rs#L106-L114)
still uses `rendered[0].len()` to drive iteration while iterating
`rendered.iter().take(snapshot.num_channels)`. Add a
`debug_assert_eq!(rendered.len(), snapshot.num_channels)` to document
the invariant.

## G. New findings

### G.1 SMELL — audio-thread `.unwrap()` on FFT plans in `process_stft_main`

[plugin/src/lib.rs](plugin/src/lib.rs#L625-L629) and
[L644-L648](plugin/src/lib.rs#L644-L648).

The offline path (`render_frozen_ir`) now propagates FFT errors as
`Result`, but the real-time path still uses `.unwrap()` directly on
the audio thread. In practice RealFFT only errors on mismatched
buffer sizes — which are already asserted earlier — so this is latent;
but replacing with `.expect("FFT sizes are checked at init")` would at
least leave breadcrumbs on the audio-thread panic path.

### G.2 SMELL — `apply_output_gain` epsilon skip can cause a click on first move

[plugin/src/lib.rs](plugin/src/lib.rs#L662-L669).

With the new epsilon check, a user parameter move from 0 dB (≈ gain
1.0) to a value inside the ±1.0e-6 window (~±0.0087 dB at `db_to_gain`
resolution) skips the multiply entirely, then any move past the
epsilon jumps back to multiplying. The amplitude step is
≈ 1e-6 — inaudible, but it's a discontinuity. Using `output_gain ==
1.0` (exact) was actually slightly safer for continuity; pick one and
document it.

### G.3 PERF — `analyzer_data` is `borrow_mut`'d on every frame but only read

[plugin/src/editor/analyzer.rs](plugin/src/editor/analyzer.rs#L84-L85),
same pattern in [plugin/src/editor/export_ir_button.rs](plugin/src/editor/export_ir_button.rs).

`triple_buffer::Output::read()` takes `&mut self` so `borrow_mut()` is
unavoidable with `AtomicRefCell`. But because this is a single-owner
type, the whole `AtomicRefCell` wrapper is vestigial — `Data` needs
`Clone` only for Vizia lens reasons, and `Arc<AtomicRefCell<T>>` with
a single mutator is just a more expensive `&mut T`. Dropping the wrap
(F.3's deeper fix) removes the atomic bookkeeping on the draw hot
path.

### G.4 SMELL — `ExportUiModel::build` shadows `can_export` computation in two places

[plugin/src/editor.rs](plugin/src/editor.rs#L104-L139).

`read_can_export` and `refresh_export_availability` both grab
`borrow_mut()`. If a future refactor adds an event that spawns another
read from the same thread (e.g. an inner `cx.emit` that re-enters
`event()`), you'll panic. Low likelihood, but consolidating into a
single `&self` method that takes a `&mut Output<…>` explicitly would
make the access pattern obvious.

---

## H. Recommended minimum-risk fixes (this pass)

1. **Teach the Match poll worker to shut down** (F.2). Leaking a
   thread per editor open is the only active bug remaining. A
   `Weak<(Mutex<u64>, Condvar)>` inside the worker + `notify_one` from
   `MatchButton::Drop` is small and surgical.
2. Add `debug_assert!(self.frozen_gain_difference_db.len() <= MAX_IR_CHANNELS)`
   where `num_channels` is clamped (F.6).
3. Add `debug_assert_eq!(rendered.len(), snapshot.num_channels)` in
   `write_frozen_ir_wav` (F.7).
4. Precompute `linked_sidechain_magnitude[bin_idx]` once per block
   before the per-bin loop in `compress_sidechain_match` (F.5 / C.7).
5. Replace the "refresh on every event" pattern with a freeze-param
   lens binding (F.1), and while you're at it consider dropping the
   `Arc<AtomicRefCell<…>>` wrapper entirely (F.3 + G.3).

The original §6 and §D fix lists are effectively done; what remains
here is polish and one latent leak.
