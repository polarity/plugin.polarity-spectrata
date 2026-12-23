# Spectrata - Design System

This document summarizes the visual rules behind the plugin UI so future edits
keep the current character instead of drifting into ad hoc styling.

## Theme layers

The interface uses a deliberate two-layer system:

- [`plugin/src/editor/theme.css`](../plugin/src/editor/theme.css) controls VIZIA
  layout, borders, typography, spacing, widget fills, and state styling.
- [`plugin/src/editor/theme.rs`](../plugin/src/editor/theme.rs) holds the
  compiled colors used directly by the analyzer's NanoVG drawing code.

If a value is only used by CSS, keep it in `theme.css`. If it is passed directly
into canvas drawing, keep it in `theme.rs`.

## Visual direction

- Dark, studio-oriented base palette with restrained contrast on panels and
  brighter contrast where interaction matters.
- Color accents are functional, not decorative. They help the user distinguish
  the upwards and downwards compressor sections at a glance.
- Dense information layout is acceptable as long as grouping remains obvious and
  the analyzer stays visually dominant.

## Layout rules

- Follow the [Studio Glass reference](design/Spectrata.figcraft) at 1360 × 736.
- Keep the analyzer above three equal 432-point panels. Use 16-point outer
  margins and gutters, with 8-point subdivisions inside each group.
- Keep the same control organization across all three modes. Advanced dynamics
  controls use a fixed overlay without scrolling; Freeze and Export IR stay visible.

## Typography and controls

- Typography should remain compact and utilitarian rather than decorative.
- Labels should be easy to scan during live adjustment, so avoid overly light
  contrast or oversized headings.
- Sliders, toggles, and mode accents should communicate state clearly without
  introducing noisy gradients or ornamental effects.

## Interaction constraints

- CSS hot reload is part of the editing workflow, so keep theme iteration
  concentrated in `theme.css` whenever possible.
- Do not move analyzer-only color decisions into CSS unless the Rust side is
  updated to consume them.
- Any new custom widget should match the current dark theme, spacing rhythm, and
  analyzer-first hierarchy before introducing a new visual language.
