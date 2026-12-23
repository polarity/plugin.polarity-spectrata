# Local VST3 COM patch

Source: `com/` from `https://github.com/robbert-vdh/vst3-sys.git`, commit
`b3ff4d775940f5b476b9d1cca02a90e07e1922a2` (MIT; see LICENSE).

Only the library sources, manifest, README and license are vendored here.
The procedural macros still use the existing locked Git dependency.

Local changes:

- Remove the trailing semicolon from the expression emitted by `vtable!`.
  Rust reports this as `semicolon_in_expressions_from_non_local_macros`
  in downstream NIH-plug wrappers and plugin exports.
- Resolve `vst3-com-macros` from its original Git source instead of an absent
  relative directory. Keep Cargo.lock to preserve the original revision.

The workspace patches only `vst3-com`; the VST3 bindings and procedural macros
retain their original versions.
