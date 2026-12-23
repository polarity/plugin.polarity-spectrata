# Spectrata - DSP Pipeline

This document describes the spectral compressor and static EQ DSP path. The plugin has
three threshold modes: Pink Noise, Sidechain Matching, and Sidechain
Compression.

## High-Level Flow

```text
host buffer
  -> Match input meter, if active
  -> DryWetMixer::write_dry()
  -> Bypass dry path or STFT overlap-add
     -> window input
     -> real FFT
     -> CompressorBank::process()
     -> publish analyzer data if the editor is open
     -> inverse FFT
     -> window output
  -> delta monitor, bypass dry output, or dry/wet mix
  -> Match output meter, if active
  -> final Output Gain, except in delta monitor mode
  -> host output
```

The sidechain modes use `StftHelper::process_overlap_add_sidechain()`. The
sidechain callback runs first to populate per-channel sidechain magnitudes, and
then the main-input callback runs the compressor.

## Mode Dispatch

| Active mode | `StftHelper` method | Sidechain callback | Main processor behavior |
| --- | --- | --- | --- |
| Pink Noise | `process_overlap_add()` | none | Compresses against the internal threshold curve with the pink-noise slope offset |
| Sidechain Matching | `process_overlap_add_sidechain()` | Stores sidechain magnitudes | Multiplies threshold/knee values by the sidechain spectrum before compression |
| Sidechain Compression | `process_overlap_add_sidechain()` | Stores sidechain magnitudes | Updates envelopes from sidechain magnitudes, then compresses the main input |

## STFT Main Callback

`process_stft_main()` performs the real-time per-frame processing:

1. Apply the Hann analysis window and input gain compensation.
2. Transform the frame into complex FFT bins.
3. Call `CompressorBank::process()`.
4. Publish prepared analyzer data after the compressor has finished the frame.
5. Transform the frame back into the time domain.
6. Apply the Hann synthesis window and STFT compensation gain.

The first low-frequency bins are excluded from upward compression to avoid
reacting to DC leakage from the analysis window.

## Sidechain Callback

`process_stft_sidechain()` applies the same analysis gain and windowing as the
main callback, transforms the sidechain frame, and calls
`CompressorBank::process_sidechain()` to store magnitudes for the next main
input pass.

## Compressor Bank

`CompressorBank` owns preallocated vectors for:

- threshold curves and knee parabolas
- upwards and downwards ratios
- per-channel envelope followers
- sidechain spectrum magnitudes
- frozen per-bin gain snapshots

Parameter callbacks mark dirty flags. At the beginning of processing, the bank
updates only the dirty threshold, ratio, or knee data.

## Signal Focus

Status: implemented. `signal_focus` continuously selects Noise (-1), All (0),
or Tonal (+1) for both upward and downward gain changes. The detector uses the
main input in Pink Noise and Sidechain Matching. Sidechain Compression uses
sidechain magnitudes mixed with the same SC Link weights as its envelope follower.

The allocation-free `signal_focus.rs` detector reuses FFT magnitudes, identifies
local maxima, and compares each peak to its surrounding mean magnitude. Starting
at a peak, it follows descending shoulders above 10% of the peak, tolerating up
to a 10% local rise, with a maximum reach of 32 bins per side. The symmetric
exclusion width is at least two bins. This covers off-bin Hann lobes as well as
broader lobes from pitch sweeps and vibrato. The background radius is
`max(8, peak_bin / 8, 2 * exclusion_width + 2)` bins; DC and the lobe are excluded.
A smoothstep from 6 to 18 dB prominence gives tonal confidence. Lobe bins receive
that confidence weighted by their magnitude relative to 10% of the peak.
Overlapping peak masks use the maximum.

### Attack, Release, and moving pitch

Instantaneous confidence splits each bin's magnitude into tonal and noise
contributions. Each contribution and the full magnitude have their own
attack/release envelope follower, using the existing compressor times, startup
timing scale, and actual STFT hop duration. The selected mask is the component
envelope divided by the full-magnitude envelope, clamped to 0 to 1. The full
magnitude is the denominator: normalizing by the sum of the two component
followers would cancel a slow attack when the other component falls to zero.

A disappearing tone retains its classification as its energy decays; silence
does not turn a tone into Noise and truncate Release. New tonal energy in a
neighbouring bin can retain its established classification: peaks above 90%
instantaneous confidence inherit the nearest previous peak's already smoothed
tonal share within eight bins when their peak bin moves. This relabels component
history locally; no audio, phase, or compressor gain is shifted between bins.
Stationary new peaks still use the configured attack. This avoids restarting an
unrelated 20 ms confidence ramp at every bin crossing. The original compressor envelope still controls
the overall gain trajectory. The first active frame initializes component
followers from current data; subsequent changes follow Attack/Release.

At steady state Noise and Tonal are complementary. During transitions their
independently timed component tails can overlap. This deliberately allows the
previous selection to release while the new selection attacks. There is no
additional timing control in the interface.

The bipolar amount has a separate 15 ms one-pole automation smoother. The final
gain in dB is multiplied by `1 - abs(amount) * (1 - selected_mask)` **after**
frequency smoothing and **before** Freeze capture and gain application. Tonal
uses the tonal-component mask; Noise uses the noise-component mask. All skips mask analysis
and gain multiplication once the automation tail has settled (within 1e-5).
The default All path is bit-identical to the previous gain path.

Masks reset on plugin reset, FFT/sample-rate reconfiguration, or a change
between main-input and sidechain detection. Capacity is reserved during
initialization for every supported FFT size; processing adds no FFT, latency,
locks, allocation, or I/O. Freeze holds the already focused gain curve, so
moving the slider during Freeze affects live processing only after unfreezing.
Analyzer and exported IR data describe the applied, focused curve.

This is a soft spectral selection, not source separation. Dense resonances, noisy peaks, very wide sweeps, and low FFT resolution can
yield intermediate confidence.
There is no pitch, harmonic-series, or musical-scale requirement.

### Signal Focus validation

Unit tests cover on/off-bin Hann-windowed tones, inharmonic resonances, white
and pink noise, mixtures, both gain polarities, continuous focus, automation,
sidechain source/link behavior, mono/stereo buffers, silence and tiny levels,
reset and reserved FFT resizing. Integration tests cover exact All compatibility
in all three modes, post-smoothing masking, Freeze hold and focused IR snapshots.
A debug allocator assertion covers detector processing and reserved resizing.

Validation results and scoped performance measurements for this revision are
recorded in [development notes](DEV-NOTES.md#signal-focus-truncated-release-and-misclassified-moving-pitch---2026-10-20).
Real-material listening and host automation/project recall remain unverified.
No public release is performed by this change.

## Transient Focus

Status: implemented. `transient_focus` continuously selects Sustain (-1), All
(0, default), or Transients (+1) for both compressor banks. Detection uses the
main input in Pink Noise and Sidechain Matching, and the channel-linked
sidechain in Sidechain Compression, independently of Signal Focus.

`transient_focus.rs` reuses the existing FFT. A three-bin magnitude neighborhood
(weights 1/4, 1/2, 1/4; endpoints use their own magnitude) feeds fast (1 ms) and
slow (40 ms) one-pole followers. Twice the positive relative excess of the fast
follower over the preceding slow baseline, clamped to 0..1, is transient
confidence. Below a 1e-15 fast magnitude the confidence is zero. Updating the
slow baseline after comparison preserves onset detection even for long hops.
Sustain is the remaining confidence, including held and decaying energy; it is
not a separately reconstructed audio stream.

Confidence splits the original bin magnitude into transient and sustain
components. Each component and the full magnitude use the existing compressor
Attack/Release, startup timing scale and actual hop duration. Component/full
ratios form soft masks. Independently releasing component histories can overlap;
in silence the last classification survives the compressor release. Slow Attack
can intentionally miss short onsets. The fixed detection times are independent
of these user controls. History remains active at All so enabling selection on
a held note does not create a false onset.

The bipolar parameter has 15 ms automation smoothing. Its mask multiplies the
already frequency-smoothed dB gain after Signal Focus and before Freeze capture.
Both selections intersect. At All, gain multiplication is skipped exactly;
older projects without the parameter retain the original output. Downwards
still reduces selected energy above its threshold, while Upwards raises selected
energy below its threshold, subject to the existing upwards gate. This is not
an unconditional transient boost control.

Buffers are reserved during initialization for all supported FFT sizes. Reset,
FFT/sample-rate reconfiguration and main/sidechain source changes clear history.
There is no extra FFT, latency, allocation, lock or I/O. Analyzer and frozen IR
snapshots contain the applied combined gain. Freeze holds that static snapshot;
an exported IR cannot reproduce temporal detection.

Limits: STFT window/hop resolution still bounds onset accuracy and can smear or
ring on sharp attacks. Neighbor averaging only reduces bin-motion sensitivity;
vibrato, rapid pitch changes, modulated noise and dense mixtures can still be
classified imperfectly. This is a soft temporal selection, not source separation.

Validation: detector tests cover onset/held/decaying energy, both gain signs,
continuous selection, timing, silent release, level/hop scaling, long hops,
source/link behavior, automation, reset and allocation-free reserved resizing.
Bank integration tests cover both gain polarities in all three modes, stereo,
post-smoothing masking, Freeze/export and default All compatibility. Real-audio
listening and DAW automation/project recall remain unverified.

## Freeze And IR Export

`GlobalParams::compressor_freeze` captures the current per-bin compressor gain
curve and keeps applying it until freeze is disabled or invalidated. When all
channels have a valid frozen snapshot, the bank publishes `FrozenIrData` through
a triple buffer. The editor reads that snapshot and `ExportIrButton` renders it
to a WAV impulse response through `frozen_ir.rs`.

Freeze is supported by all current modes.

## Analyzer Data

When the editor is open, the compressor bank fills `AnalyzerData` with:

- threshold curve parameters
- upwards and downwards threshold offsets
- averaged envelope follower magnitudes
- averaged gain differences in dB
- active FFT bin count

The GUI reads analyzer snapshots through a triple buffer and draws the spectrum,
threshold curves, and gain-reduction overlays in `editor/analyzer.rs`.

## Match, Bypass, Delta, And Dry/Wet

Before STFT processing, the dry signal is written into `DryWetMixer`. After
processing:

- Match mode measures input RMS before processing and processed output RMS
  after dry/wet mixing but before the final Output Gain. After five seconds of
  processed frames, the editor applies the computed gain to `Output Gain`.
- Bypass skips the STFT compressor path and outputs latency-compensated dry
  signal through the final Output Gain.
- Delta mode has priority over bypass and outputs `dry - wet` before final
  Output Gain, so output level matching does not change the delta signal.
- Normal mode mixes latency-compensated dry signal back into the wet output
  using the smoothed Mix parameter, then applies final Output Gain.

## Allocation Rules

The audio path relies on preallocated buffers and FFT plans. Window changes
resize active lengths inside existing capacity and reset the compressor state,
then update reported latency.

## Curve Match analysis

`match_curve.rs` accumulates linear FFT magnitudes in preallocated f64 sums for
the entire session. Channels contribute equally; processed duration advances
once after the last channel of an FFT hop. Pink Noise and Sidechain Matching
measure the main signal before compression; Sidechain Compression measures the
existing channel-linked sidechain. Downwards threshold offset is subtracted
from the learned targets, as before.

Eight nodes use fixed, equally spaced logarithmic frequencies from 30 Hz to
`min(22 kHz, Nyquist)`. Each node represents a band whose boundaries are the
geometric midpoints to its neighbors. Time- and bin-averaged magnitudes become
dB targets. Empty bands interpolate neighboring populated targets on the log
grid, with nearest-value extension at the edges. The magnitude floor is -120 dB;
a fully silent spectrum produces no fit.

The threshold polynomial uses signed octaves, `x = log2(f / center)`.
The DSP, Curve Match fit and node residuals use the same conversion from
cached natural-log frequencies. The analyzer applies a +3 dB/oct display tilt
relative to 1 kHz so the default Pink Noise threshold appears flat. Editing
a threshold node removes that tilt before calculating its offset.

An equally weighted least-squares fit solves Level and Bend from the eight
targets. Center and Slope are preserved, including the effective Pink Noise
slope. Level is clamped to -100..20 dB and Bend to -48..48 before computing node
residuals; node offsets retain their existing +/-60 dB limits. All eight nodes
are enabled, including neutral offsets. The existing smooth interpolation of
node offsets remains unchanged. Fits outside these parameter limits cannot
reconstruct every target exactly.

At most once per 100 ms of processed audio, the audio thread computes a fit
using stack arrays and publishes a complete snapshot (session, revision, audio
duration, optional fit) through a triple buffer. AtomicRefCell endpoint guards
use nonblocking try-borrows; there is no mutex, allocation, I/O or worker on this
path. Changing mode or configuration invalidates the session. The editor
applies only new revisions belonging to its session through host parameters.
See [Threshold Curve learning](gui.md#threshold-curve-learning) for controls.

## Static spectral EQ

Eight bands produce signal-independent magnitude changes on the existing
STFT grid. Bell and notch responses use Q. Low/high cuts use Butterworth
magnitudes of order 2, 4, 6 or 8. Shelves use a sigmoid in log frequency with
Q controlling transition steepness. Active bands sum in dB. The EQ adds no
second transform or separate time-domain filter pass.

Band snapshots and the FFT/sample-rate grid invalidate a cached target gain
vector. Coefficients are prepared once per rebuild. Preallocated current gains
approach targets with a 15 ms one-pole smoother at the actual STFT hop rate;
the update runs once per frame for both channels and stops when settled.
No allocation, lock or I/O is added to processing. Reset invalidates the cache
and clears the smoother. Existing spectra without EQ bands retain neutral gain.

The EQ gain is added after compressor frequency smoothing and both Focus masks,
before Freeze capture and the single complex-bin gain multiplication. It does
not change the detector or obey Attack/Release. Freeze, the gain overlay and IR
export therefore represent the combined compressor-plus-EQ response.
