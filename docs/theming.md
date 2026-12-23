# Spectrata - Color themes

Status: implemented user color themes using `polarity-plugin-theme-v1`.
Purpose: describe personal display settings, persistence and GUI integration.

## User controls

Open the shared gear in the existing left header, then Display / Colors.
Eight swatches open a saturation/value plane, Hue slider and #RRGGBB field.
Preview affects only this editor. OK persists and synchronizes the edited role;
Cancel or Escape restores the latest confirmed colors. Escape from the color
list closes settings. Closing settings also cancels an unconfirmed preview.

Load theme… validates, activates and persists a complete JSON theme. Save theme
as… exports confirmed colors. Reset colors restores and persists factory colors.
Load/save use an integrated file browser: select folders/JSON files, use Parent
folder, or enter a full path and select Open folder. Confirm performs the action;
Cancel returns to the color list. Exporting an existing file requires an explicit
Replace file action. This keeps native modal dialogs out of VIZIA event callbacks.
Directory enumeration and import/export stay on the owned I/O worker. The browser
shows at most 256 entries from the first 4096 directory entries; a full file path
can be entered for files outside that list.

Errors appear in settings; an unsuccessful write is not reported as saved.
Themes are personal display preferences, never host parameters or sound presets.

## Portable format and mapping

The repository-local [theme contract](theme-contract.md) and
[factory example](../plugin/assets/themes/polarity-dark.json) are sufficient to
build/use this feature without a coding.defaults checkout. The shared source is
`coding.defaults/plugins.truce/theme-standard.md`.

Primary maps to Upwards and Secondary to Downwards, including headings, fills,
threshold curves and gain overlays. Graph signal controls the spectrum. Text
controls foreground labels and graph guides. Background and Surface drive the
window, graph and panels; borders/hover/selected fills and alpha are derived.
Selection controls text selection and selected surface mixes. Colors do not
change geometry, typography, audio processing or host parameter IDs.

## Persistence and multiple instances

The active file is `<OS user config>/Polarity/Spectrata/theme.json`.
On Windows this is `%APPDATA%/Polarity/Spectrata/theme.json`; on Linux,
`${XDG_CONFIG_HOME:-~/.config}/Polarity/Spectrata/theme.json`; on macOS,
`~/Library/Application Support/Polarity/Spectrata/theme.json`.

An editor-owned module-shared worker handles reads, writes, OS file notifications
and subscribers. Each process watches the containing directory (including atomic
replacement). Single-role commits use `theme.lock` and merge into the latest
valid file. Import/reset replaces the whole theme. Same-role conflicts use the
last completed write; unrelated edits survive. While a picker is open, external
updates refresh every role except the locally previewed role. Cancel reveals the
latest base and OK merges the draft into the latest file.

Writes use a temporary file in the destination directory and atomic replacement.
Missing startup files use defaults without writing. Invalid startup/external files
leave the last valid palette active and report an error. Explicit edits/reset
preserve damaged active bytes as `theme-invalid-*.json` before replacement.
An unwritable file leaves the confirmed palette unchanged. The last editor drops
its subscription, stops/joins the worker and releases the watcher. No theme I/O,
locks or allocations are added to audio processing and no rendering poll is added.

## Runtime styling and development

`editor/palette.rs` owns JSON validation and color derivation.
`editor/settings.rs` provides the UI and an editor-local live stylesheet source.
`editor/theme_service.rs` owns background persistence/synchronization.
`editor/theme.rs` derives NanoVG analyzer colors from that same editor palette.
`editor/theme.css` and `editor/settings.css` retain layout/state selectors.
The stylesheet is regenerated and restyled in place: parameter views remain
mounted, preserving mouse gestures and bindings. Exact color literals in the
layout CSS are mapped in one pass so user colors are not remapped recursively.

With `--features hot-reload`, theme.css is re-read on CSS changes and the current
user palette is reapplied. CSS monitoring also uses an editor-owned OS watcher,
with no detached polling thread. Without that feature, the stylesheet is embedded.
The local VIZIA adapter uses an independent event inbox per window so background
events cannot be consumed by a different plugin instance.

## Adoption limits

Spectrata uses the Studio Glass header and 1360 x 736 canvas with the
shared settings overlay and portable theme contract. Themes do not
automatically change other Polarity products. Other frameworks need their own
role-to-widget adapter, using the same JSON contract.

## Verification (2026-10-21)

- Windows stable toolchain: 100 plugin unit tests passed; the existing manual
  benchmark remains ignored. Two Baseview adapter regression tests passed.
- Default and hot-reload builds passed with the existing vendored CLAP/VST3
  warnings. No installed plugin bundles were replaced.
- Windows dummy-backend standalone: eight swatches, HSV preview, Escape/cancel,
  OK/save, Reset, contained focus navigation and consumed outside dismissal
  inspected. An outside click over Output left its value at 0.00 dB.
- Confirmed palette changes propagated to another already-running standalone
  process. Worker tests also cover two subscribers, an external writer process,
  concurrent role commits, damaged-file backup and export overwrite protection.
- Integrated JSON export and selection/import of that exported file passed in
  the standalone. Closing the file browser has no native dialog thread to stop.
- Settings color-list geometry inspected at 75%, 100% and 125%; picker and file
  browser inspected at 100%. CSS watcher was stimulated during a non-default
  preview; the preview remained active and Escape restored confirmed colors.
- Local inspection images are in ignored `.tmp/theme-*.png` files. Windows
  Graphics Capture timed out for the OpenGL editor, so framebuffer capture was
  used. The automation helper delivered clipboard shortcuts as literal a/v;
  physical-keyboard clipboard behavior remains a manual check. Hex validation
  and preview/cancel are covered through the actual settings model.
- CLAP/VST3 host recall, live-audio interaction, fractional native DPI, maximum
  zoom, macOS/Linux behavior and clipboard shortcuts still need manual host QA.
  No DSP source, host parameter IDs or released state formats were changed.
