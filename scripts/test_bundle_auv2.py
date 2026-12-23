"""Packaging contract tests; macOS tools are mocked, not host compatibility tests."""

import importlib.util
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch


spec = importlib.util.spec_from_file_location("bundle_auv2", Path(__file__).with_name("bundle-auv2.py"))
bundle = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bundle)


class PackagingTests(unittest.TestCase):
    def test_component_payload_and_identity(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            source = folder / f"{bundle.NAME}.clap/Contents/MacOS/{bundle.NAME}"
            source.parent.mkdir(parents=True)
            source.write_bytes(b"test binary")

            def tool(*args, **kwargs):
                if args[0] == "lipo":
                    return "x86_64 arm64\n"
                if args[0] == "nm":
                    return "0 S _clap_entry\n0 T _GetPluginFactoryAUV2\n"
                return ""

            with patch.object(bundle.sys, "platform", "darwin"), \
                 patch.object(bundle.sys, "argv", ["bundle-auv2.py", "--bundled-dir", temporary, "--universal"]), \
                 patch.object(bundle, "run", side_effect=tool) as commands:
                bundle.main()
            component = folder / f"{bundle.NAME}.component"
            info = plistlib.loads((component / "Contents/Info.plist").read_bytes())
            self.assertEqual((component / "Contents/MacOS" / info["CFBundleExecutable"]).read_bytes(), source.read_bytes())
            au = info["AudioComponents"][0]
            self.assertEqual((au["type"], au["subtype"], au["manufacturer"]), ("aufx", "Sptr", "Pola"))
            self.assertEqual(au["factoryFunction"], "GetPluginFactoryAUV2")
            self.assertEqual(info["CFBundleIdentifier"], "de.polarity-music.spectrata.auv2")
            self.assertIn(unittest.mock.call("codesign", "--verify", "--strict", "--verbose=2", unittest.mock.ANY), commands.call_args_list)

    def test_incomplete_architectures_and_missing_factory_are_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            binary = Path(temporary) / "binary"
            binary.write_bytes(b"test binary")
            with patch.object(bundle, "run", return_value="arm64\n"):
                with self.assertRaisesRegex(RuntimeError, "Intel.*Apple Silicon"):
                    bundle.check_binary(binary, True)
            with patch.object(bundle, "run", side_effect=[
                "x86_64 arm64\n", "0 S _clap_entry\n0 T _GetPluginFactoryAUV2\n", "0 S _clap_entry\n",
            ]):
                with self.assertRaisesRegex(RuntimeError, "Missing _GetPluginFactoryAUV2"):
                    bundle.check_binary(binary, True)

    def test_version_encoding(self):
        self.assertEqual(bundle.metadata("1.2.3")["AudioComponents"][0]["version"], 0x010203)
        with self.assertRaises(ValueError):
            bundle.metadata("1.256.0")

    def test_wait_for_exact_registration(self):
        with patch.object(bundle, "run", side_effect=[
            "aufx PlGl Pola - GLUE", "aufx Sptr Pola - Spectrata",
        ]), patch.object(bundle.time, "sleep") as sleep:
            bundle.wait_for_registration()
            sleep.assert_called_once_with(2)

    def test_validation_failure_still_removes_temporary_install(self):
        def tool(*args, **kwargs):
            if args == ("auval", "-a"):
                return "aufx Sptr Pola - Spectrata"
            if args[0] == "auval" and "-v" in args:
                raise subprocess.CalledProcessError(1, args, output="Validation failed")
            return ""

        with patch.object(Path, "exists", return_value=False), \
             patch.object(Path, "is_symlink", return_value=False), \
             patch.object(bundle.subprocess, "run"), \
             patch.object(bundle, "run", side_effect=tool) as commands:
            with self.assertRaises(subprocess.CalledProcessError):
                bundle.validate(Path("/staging/Spectrata.component"))
            self.assertEqual(commands.call_args_list[-1].args[:3], ("sudo", "rm", "-rf"))
            self.assertEqual(commands.call_args_list[-1].args[3].as_posix(), "/Library/Audio/Plug-Ins/Components/Spectrata.component")

    def test_validation_refuses_existing_install(self):
        with patch.object(Path, "exists", return_value=True), patch.object(bundle, "run") as commands:
            with self.assertRaisesRegex(RuntimeError, "Refusing to overwrite"):
                bundle.validate(Path("/staging/Spectrata.component"))
            commands.assert_not_called()


if __name__ == "__main__":
    unittest.main()
