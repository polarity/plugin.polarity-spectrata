# Portable plugin color themes

Status: **polarity-plugin-theme-v1** contract. Framework-independent opt-in
adoption for Polarity native plugins; existing plugins migrate individually.

Repository-local contract copy; implementation details are in [Theming](theming.md).

## File contract

Themes are UTF-8 JSON. `schema_version` must be the integer `1`; `name` is an
optional string. `colors` contains all eight required roles below as opaque
`#RRGGBB` strings (case-insensitive input, uppercase output). Ignore unknown
fields. Reject missing/invalid roles and unsupported versions without changing
the active palette. See the [example](../plugin/assets/themes/polarity-dark.json).

| JSON role | UI label | Meaning |
| --- | --- | --- |
| `primary` | Primary | Main function/accent; Upwards in SC |
| `secondary` | Secondary | Second function/accent; Downwards in SC |
| `background` | Background | Main window background |
| `surface` | Surface | Panels and control surfaces |
| `text` | Text | Main labels and values |
| `muted_text` | Muted text | Secondary labels and metadata |
| `selection` | Selection | Selection fills and selected surfaces |
| `graph_signal` | Graph signal | Neutral signal traces and spectra |

Derive borders, raised/hover/disabled states, graph backgrounds and function
opacity centrally. Keep related controls, traces and legends on the same role.
Keep labels/line styles so color is not the sole indication of function.
Each plugin maps roles to its own GUI. Themes contain no widget names, geometry,
DSP parameters or host state. Factory palettes retain existing appearance as
closely as practical. Fixed colors in GUI/header/footer references describe
factory appearance; user themes may override colors while preserving geometry.

## Settings interaction

Use the [shared gear and overlay](gui.md#settings-and-color-themes).
Under Display / Colors, show eight labeled swatches opening an HSV picker with
saturation/value plane, hue control and editable hex input. Preview immediately
in controls and canvases without rebuilding parameter widgets. OK commits;
Cancel/Escape restores the latest confirmed palette. Escape first cancels the
picker, then closes settings. Closing settings discards an unconfirmed preview.
Trap keyboard focus and consume dismissal clicks before the body receives them.

Automatically persist confirmed changes. Offer `Load theme…`, `Save theme as…`
and `Reset colors`; no global Apply or extra Save button. Validate imports before
activating and persisting them. File selection may use an integrated browser;
keep blocking native dialogs out of unsafe plugin GUI callbacks. Confirm file
replacement explicitly when exporting over an existing file.
Export the confirmed palette, never a picker
preview. Reset explicitly persists factory colors. Display I/O failures clearly.

## Persistence and synchronization

Each plugin owns its active palette under the OS user configuration directory:
`Polarity/<stable-product-id>/theme.json`. Share across its instances and formats,
including different host processes. Other products change only when they load a
theme. Keep display preferences outside sound presets, host state and automation.

Use atomic replacement, file I/O outside audio/UI processing, an editor-owned
module-shared service and OS file notifications. Do not add rendering polling.
Merge single-role commits into the latest file under a cross-process lock;
whole-theme import/reset replaces the palette. Last completed write wins for the
same role. During preview, external changes refresh the confirmed base; preserve
the draft only for the edited role. Cancel restores the new base.

Missing startup files use defaults without writing. Invalid startup files remain
untouched and produce a visible error. If a subsequent explicit edit/reset
replaces a damaged file, preserve its bytes in a uniquely named backup. Keep the
last valid palette on malformed external updates. Stop and join workers and
release subscriptions/watchers before plugin unload.

## Adoption and verification

Copy the contract/example and gear into consuming repositories as needed; builds
must not depend on this checkout. Document mapping, path, adoption limits and
actual verification. Test validation, preview/cancel, failure paths, concurrent
edits, independent processes, teardown, focus/dismissal, scrolling/zoom and
existing host parameter behavior.
