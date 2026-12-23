---
applyTo: '**/*.md'
---
# Markdown File Instructions

- Keep `README.md` short and contributor-facing: what the project is, how the repo is laid out, and the main build/run commands.
- Keep `AGENTS.md` operational: repository navigation, workspace rules, validation commands, and conventions future agents must preserve.
- Put detailed architecture, DSP, GUI, and theming context under `docs/` instead of expanding the README.
- Prefer plugin-first wording that matches the current layout: `plugin/` is the product crate, `framework/` is vendored infrastructure.
- Link to existing canonical docs instead of duplicating large sections across multiple markdown files.
- Use fenced code blocks with language hints for commands, Rust snippets, and TOML examples.
