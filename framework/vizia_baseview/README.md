# Pinned VIZIA Baseview adapter

Status: local compatibility patch for the first SC-Dark GUI redesign.

Copied from `robbert-vdh/vizia`, tag `patched-2024-05-06`, commit
`e3fab553` (the same revision previously resolved by this workspace).
The upstream MIT license is included in `LICENSE`.

Only this backend crate is patched through the workspace Cargo manifest.
VIZIA core, input and ID crates still use the existing pinned tag.

Local changes:

- Drain due scheduled events before processing each frame, enabling delayed
  hover help without a new polling or background worker.
- On user zoom, update effective rendering density and root canvas bounds
  alongside the child-window resize. The pinned Win32 backend does not reliably
  deliver a programmatic child `Resized` notification.
- Run the idle callback before frame updates as well as input events, so queued
  standalone resize and parameter notifications do not wait for mouse movement.

- Give each window its own proxy-event inbox (`proxy.rs`, `window.rs`,
  `application.rs`); closing a window closes its inbox. Background events must
  never be consumed by a different instance with coincidentally identical entity IDs.
- Focus clicked Win32 editor children so text entry and Escape reach the GUI.
  Recover logical modifier/editing keys when a
  host supplies no scan code, enabling clipboard shortcuts and focus traversal.

The plugin emits a geometry notification when requesting zoom so NIH-plug can
negotiate the containing host window before the embedded child resizes.
Keep native DPI and user zoom separate. See `../../docs/gui.md` for validation
and remaining host-specific checks.
