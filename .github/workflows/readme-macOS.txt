These bundles contain Intel and Apple Silicon binaries. They are ad-hoc signed,
not Developer ID signed or notarized. macOS may require explicit approval.

To install the AUv2 plugin (e.g. for Logic Pro), copy the complete
Spectrata.component bundle to:
~/Library/Audio/Plug-Ins/Components

The AUv2 component is self-contained; it does not require installing CLAP.
Restart your DAW after installation. It appears under Polarity-Music.

To install the VST3 plugin, copy the .vst3 bundle to:
~/Library/Audio/Plug-Ins/VST3

To install the CLAP plugin, copy the .clap bundle to:
~/Library/Audio/Plug-Ins/CLAP

You will need to create these directories yourself if they do not yet exist.

See https://github.com/free-audio/clap#hosts for instructions on how to enable
CLAP support in your DAW.
