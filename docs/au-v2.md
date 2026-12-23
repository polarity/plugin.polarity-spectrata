# AUv2 build and packaging

The [native macOS CI run](https://github.com/polarity/plugin.polarity-spectrata/actions/runs/51358518821)
built the universal component and passed strict `auval`. Logic Pro acceptance
remains unverified.

## Implementation and identity

`plugin/Cargo.toml` pins `clap-wrapper` 0.3.1 with only the `auv2` feature, as a
macOS-only dependency. It embeds the CLAP implementation into the same dynamic
library and exposes `GetPluginFactoryAUV2`. DSP, VIZIA, parameter IDs, state and
the existing NIH-plug CLAP/VST3 exports are retained. No separate CLAP install
is needed by the AU component.

The stable AU identity is `aufx:Sptr:Pola` (effect, product, manufacturer).
The bundle ID is `de.polarity-music.spectrata.auv2`. Preserve these IDs
after release so hosts can find saved AU instances. Cross-format replacement
of existing CLAP/VST3 instances is not provided.

## Build on macOS

Use Rust, Xcode command-line tools and Python 3.11 or newer. The deployment
target remains macOS 10.13; runtime acceptance at that minimum is unverified.

```bash
rustup target add x86_64-apple-darwin aarch64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=10.13
cargo xtask bundle-universal polarity_spectrata --release --locked
python3 scripts/bundle-auv2.py --universal
```

The second command packages the universal CLAP bundle's binary as
`target/bundled/Spectrata.component`, creates `Info.plist` using the
version from `plugin/Cargo.toml`, includes dependency notices and ad-hoc signs
the completed component. It checks both architectures for CLAP and AU factory
exports and verifies the signature. It refuses to replace an existing output;
remove the previous generated component before rebuilding it. The existing
`cargo xtask` command alone continues to create only CLAP/VST3/standalone.

For a native-only build, use `cargo xtask bundle polarity_spectrata --release
--locked`, then run the Python command without `--universal`.

## CI validation and installation

The macOS job in `.github/workflows/build.yml` packages with `--universal
--validate` before archiving. Validation temporarily copies the component to
`/Library/Audio/Plug-Ins/Components`, refreshes `AudioComponentRegistrar`, waits for
the exact registered AU identity and runs `auval -strict -v aufx Sptr Pola`. It requires both a
successful exit and the validation success message. It refuses to overwrite an
installed component, and removes its temporary install even if validation
fails. Commands have explicit timeouts. `--validate` needs sudo privileges and
is intended for an isolated macOS runner; local packaging does not install.

`auval` runs on the runner's native architecture; checking universal slices is
not a second host test under Intel/Rosetta. The CI artifact includes the full
`.component` beside the existing formats. Bundles are ad-hoc signed, not
Developer ID signed or notarized.

Users copy the full component into `~/Library/Audio/Plug-Ins/Components` and
restart their DAW. Logic Pro should list it under **Polarity-Music**.

Before release, test Logic Pro on the supported CPU/OS matrix: mono/stereo,
sidechain matching/compression, FFT size changes and latency compensation,
automation, save/reopen, editor open/close/resize, freeze and IR export. The AU
does not advertise sandbox safety because file export/dialog behavior has not
been qualified for a sandboxed host.

## Local contract tests and upstream references

```shell
python -B -m unittest discover -s scripts -p 'test_*.py'
cargo build -p polarity_spectrata --locked
```

The Python tests exercise packaging with mocked macOS tools, architecture/export
failures, stable identity and validation cleanup. They do not execute AU code.

- [CLAP wrapper](https://github.com/free-audio/clap-wrapper)
- [Pinned Rust wrapper documentation](https://docs.rs/clap-wrapper/0.3.1/)
- [Dependency notices](../licenses/THIRD-PARTY-NOTICES-AUv2.txt) from the pinned
  crate and its bundled CLAP wrapper, AudioUnitSDK, CLAP, filesystem and fmt.
