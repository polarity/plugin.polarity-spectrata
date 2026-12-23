---
applyTo: '**/*.css'
---
# CSS File Instructions

- The main editable theme file is `plugin/src/editor/theme.css`; keep styling changes centered there unless a shared framework asset really needs updating.
- Use CSS variables for recurring colors, spacing, and sizing so the dark theme stays internally consistent.
- Preserve the existing plugin look: dense control layout, dark surfaces, high-contrast analyzer area, and mode-specific accent colors.
- Keep selectors readable and grouped by component or screen region instead of scattering one-off overrides.
- Put layout, spacing, typography, and widget states in CSS; keep analyzer drawing colors that are consumed directly by NanoVG in `theme.rs`.
- When changing the editor theme, assume developers may use the `hot-reload` feature and avoid styles that depend on a rebuild just to iterate visually.
