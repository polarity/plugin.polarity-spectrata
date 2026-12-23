#!/usr/bin/env python3
"""Package the macOS CLAP binary's embedded AUv2 entry point (Python 3.11+)."""

import argparse
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib


ROOT = Path(__file__).resolve().parents[1]
NAME = "Spectrata"
# Stable AU identity: never change these codes for an existing product.
AU_TYPE, AU_SUBTYPE, AU_MANUFACTURER = "aufx", "Sptr", "Pola"
FACTORY = "GetPluginFactoryAUV2"


def run(*args, timeout=60):
    return subprocess.run(
        [str(arg) for arg in args], check=True, text=True,
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout,
    ).stdout


def metadata(version):
    major, minor, patch = (int(part) for part in version.split("."))
    if not (0 <= major <= 65535 and 0 <= minor <= 255 and 0 <= patch <= 255):
        raise ValueError("Version does not fit the AU major/minor/patch encoding")
    return {
        "CFBundleExecutable": NAME,
        "CFBundleIdentifier": "de.polarity-music.spectrata.auv2",
        "CFBundleName": NAME,
        "CFBundleDisplayName": NAME,
        "CFBundlePackageType": "BNDL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "LSMinimumSystemVersion": "10.13",
        "NSHighResolutionCapable": True,
        "AudioComponents": [{
            "name": f"Polarity-Music: {NAME}",
            "description": "Spectral compressor",
            "type": AU_TYPE,
            "subtype": AU_SUBTYPE,
            "manufacturer": AU_MANUFACTURER,
            "factoryFunction": FACTORY,
            "version": (major << 16) | (minor << 8) | patch,
            # File export/dialogs have not been qualified for the AU sandbox.
            "sandboxSafe": False,
        }],
    }


def check_binary(binary, universal):
    if not binary.is_file() or binary.stat().st_size == 0:
        raise RuntimeError(f"Missing or empty plugin binary: {binary}")
    architectures = run("lipo", "-archs", binary).split()
    if universal and set(architectures) != {"x86_64", "arm64"}:
        raise RuntimeError(f"Expected Intel + Apple Silicon, found {architectures}")
    for architecture in architectures:
        symbols = run("nm", "-arch", architecture, "-gU", binary)
        exports = {line.split()[-1] for line in symbols.splitlines() if line.split()}
        for symbol in ("_clap_entry", f"_{FACTORY}"):
            if symbol not in exports:
                raise RuntimeError(f"Missing {symbol} in {architecture}: {binary}")


def refresh_registrar():
    subprocess.run(["sudo", "killall", "-9", "AudioComponentRegistrar"],
                   check=False, timeout=15)


def wait_for_registration():
    identity = [AU_TYPE, AU_SUBTYPE, AU_MANUFACTURER]
    deadline = time.monotonic() + 40
    while time.monotonic() < deadline:
        listing = run("auval", "-a", timeout=15)
        for line in listing.splitlines():
            if line.split()[:3] == identity:
                print(line, flush=True)
                return
        time.sleep(2)
    raise RuntimeError(f"AU registration timed out for {identity}: {listing}")


def validate(component):
    # Register the actual packaged bundle. Never replace an installed plugin.
    destination = Path("/Library/Audio/Plug-Ins/Components") / component.name
    if destination.exists() or destination.is_symlink():
        raise RuntimeError(f"Refusing to overwrite installed component: {destination}")
    run("sudo", "mkdir", "-p", destination.parent)
    try:
        run("sudo", "ditto", component, destination)
        refresh_registrar()
        wait_for_registration()
        output = run("auval", "-strict", "-v", AU_TYPE, AU_SUBTYPE,
                     AU_MANUFACTURER, timeout=120)
        print(output, flush=True)
        if "AU VALIDATION SUCCEEDED" not in output:
            raise RuntimeError("auval did not report successful validation")
    finally:
        run("sudo", "rm", "-rf", destination)
        refresh_registrar()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundled-dir", type=Path, default=ROOT / "target/bundled")
    parser.add_argument("--universal", action="store_true", help="Require both CPU slices")
    parser.add_argument("--validate", action="store_true", help="Temporarily install and run auval (sudo)")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("AUv2 packaging requires macOS and Xcode command-line tools")
    bundled = args.bundled_dir.resolve()
    source = bundled / f"{NAME}.clap/Contents/MacOS/{NAME}"
    check_binary(source, args.universal)
    version = tomllib.loads((ROOT / "plugin/Cargo.toml").read_text())["package"]["version"]
    component = bundled / f"{NAME}.component"
    if component.exists() or component.is_symlink():
        raise RuntimeError(f"Remove the previous output before packaging: {component}")
    # Build in a temporary directory so failures cannot leave a partial component.
    with tempfile.TemporaryDirectory(dir=bundled) as temporary:
        staged = Path(temporary) / component.name
        executable = staged / "Contents/MacOS" / NAME
        executable.parent.mkdir(parents=True)
        shutil.copy2(source, executable)
        executable.chmod(0o755)
        resources = staged / "Contents/Resources"
        resources.mkdir()
        shutil.copy2(ROOT / "licenses/THIRD-PARTY-NOTICES-AUv2.txt", resources)
        with (staged / "Contents/Info.plist").open("wb") as stream:
            plistlib.dump(metadata(version), stream)
        (staged / "Contents/PkgInfo").write_bytes(b"BNDL????")
        print(run("plutil", "-lint", staged / "Contents/Info.plist"), flush=True)
        # Replace the binary's previous bundle signature after changing metadata.
        run("codesign", "--force", "--sign", "-", staged)
        run("codesign", "--verify", "--strict", "--verbose=2", staged)
        staged.rename(component)
    print(f"Packaged {component} ({AU_TYPE}:{AU_SUBTYPE}:{AU_MANUFACTURER})", flush=True)
    if args.validate:
        validate(component)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        print(error.stdout or str(error), file=sys.stderr)
        sys.exit(1)
    except (OSError, RuntimeError, ValueError, subprocess.TimeoutExpired) as error:
        print(error, file=sys.stderr)
        sys.exit(1)
