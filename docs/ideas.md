# Spectrata - Ideas

This repository already keeps its detailed improvement backlog in
[`docs/improvements.md`](./improvements.md). Treat that file as the canonical
place for non-trivial refactor notes and template recommendations.

This page exists to keep the bootstrap-style docs set complete and to capture
shorter future-facing ideas before they deserve a full write-up.

## Current direction

- Keep the repository plugin-first: one shipped plugin in `plugin/` with only
  the required NIH-plug crates vendored under `framework/`.
- Preserve the current strengths called out in `docs/overview.md` and
  `docs/gui.md`: zero-allocation audio processing, lock-free analyzer transfer,
  and the dark VIZIA editor.
- When a new idea turns into a concrete technical recommendation or migration
  note, move it into [`docs/improvements.md`](./improvements.md).

## Candidate future work

- Add lightweight regression checks around preset compatibility and parameter IDs
  before making structural parameter changes.
- Consider extracting repeated editor widget patterns into smaller helpers to
  reduce duplicated UI code.
- Document any framework patches that become plugin-specific enough that they
  would surprise someone updating the vendored NIH-plug crates later.
