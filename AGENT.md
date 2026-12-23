# Agent Documentation Index

Start with the repository guidance and follow the task-specific links below. Treat `plugin/` as the product code and `framework/` as vendored supporting infrastructure.

## Start Here

1. [README.md](README.md) — project summary, repository layout, build commands, and GUI hot reload.
2. [docs/AGENTS.md](docs/AGENTS.md) — agent-specific workspace rules, common commands, validation, and licensing notes.
3. [docs/overview.md](docs/overview.md) — features, architecture sketch, feature flags, and design constraints.
4. [docs/file-structure.md](docs/file-structure.md) — source-file responsibilities and module dependencies.

## Implementation References

- [docs/dsp-pipeline.md](docs/dsp-pipeline.md) — real-time audio flow, STFT processing, sidechain modes, analyzer transfer, freeze, and IR export.
- [docs/params.md](docs/params.md) — parameter hierarchy, IDs, defaults, ranges, persistence, and compatibility concerns.
- [docs/gui.md](docs/gui.md) — VIZIA editor structure and layout.
- [framework/vizia_baseview/README.md](framework/vizia_baseview/README.md) — pinned backend patches for scheduled help and uniform GUI zoom.
- [docs/theming.md](docs/theming.md) — CSS/Rust theme split and hot-reload workflow.
- [docs/design-system.md](docs/design-system.md) — visual language and UI consistency rules.

## Maintenance and Project History

- [docs/DEV-NOTES.md](docs/DEV-NOTES.md) — solved build, runtime, host compatibility, DSP, and GUI issues. Check this before debugging recurring problems.
- [docs/CODE_REVIEW.md](docs/CODE_REVIEW.md) — historical review findings and follow-up status; verify findings against current code before acting.
- [docs/improvements.md](docs/improvements.md) — canonical technical improvement backlog.
- [docs/ideas.md](docs/ideas.md) — shorter future-facing ideas.
- [plugin/CHANGELOG.md](plugin/CHANGELOG.md) — user-visible plugin release history.

## File-Specific Instructions

- [Rust instructions](.github/instructions/rust.instructions.md)
- [CSS instructions](.github/instructions/css.instructions.md)
- [Markdown instructions](.github/instructions/markdown.instructions.md)

## Vendored Framework References

Consult these when changing packaging or VIZIA integration rather than plugin behavior:

- [docs/au-v2.md](docs/au-v2.md) — AUv2 identity, CLAP wrapper, macOS packaging and validation.
- [framework/nih_plug_vizia/README.md](framework/nih_plug_vizia/README.md)
- [framework/nih_plug_xtask/README.md](framework/nih_plug_xtask/README.md)
- [framework/cargo_nih_plug/README.md](framework/cargo_nih_plug/README.md)
