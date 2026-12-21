#!/usr/bin/env python3
"""Unit/smoke tests for scripts/ghostty-vt-runtime.py."""
import importlib.util
import os
from pathlib import Path
import stat
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("ghostty-vt-runtime.py")
SPEC = importlib.util.spec_from_file_location("ghostty_vt_runtime", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class GhosttyRuntimeTests(unittest.TestCase):
    def test_zig_version_must_be_exact_pin(self):
        self.assertEqual(MODULE.verify_zig_version("0.17.0\n"), "0.17.0")
        for wrong in ("0.16.0", "0.17.1", "", "0.17.0-dev"):
            with self.assertRaises(ValueError):
                MODULE.verify_zig_version(wrong)

    def test_bad_zig_executable_is_rejected_before_work(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "zig"
            fake.write_text("#!/bin/sh\necho 0.16.0\n")
            fake.chmod(fake.stat().st_mode | stat.S_IXUSR)
            out = root / "runtime"
            with self.assertRaises(ValueError):
                MODULE.build_runtime(out, zig_arg=str(fake))
            self.assertFalse(out.exists())

    def test_zig_lookup_resolves_relative_path(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "zig"
            fake.write_text("#!/bin/sh\necho 0.17.0\n")
            fake.chmod(fake.stat().st_mode | stat.S_IXUSR)
            previous = os.getcwd()
            os.chdir(root)
            try:
                self.assertEqual(MODULE.find_zig("zig"), fake.resolve())
            finally:
                os.chdir(previous)

    def test_checksum_mismatch_is_rejected_before_extract(self):
        with self.assertRaises(ValueError):
            MODULE.verify_sha256(b"not the tarball", "0" * 64, "fixture")
        with tempfile.TemporaryDirectory() as directory:
            archive = Path(directory) / "payload.tgz"
            archive.write_bytes(b"payload")
            good = MODULE.hashlib.sha256(b"payload").hexdigest()
            url = archive.as_uri()
            self.assertEqual(MODULE.fetch_checked(url, good), b"payload")
            with self.assertRaises(ValueError):
                MODULE.fetch_checked(url, "0" * 64)

    def test_stage_runtime_preserves_symlinks_and_omits_package_metadata(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for target, real, links in (
                ("aarch64-macos", "libghostty-vt.1.1.0.dylib", ["libghostty-vt.1.dylib", "libghostty-vt.dylib"]),
                ("x86_64-linux-gnu", "libghostty-vt.so.1.1.0", ["libghostty-vt.so.1", "libghostty-vt.so"]),
            ):
                prefix = root / f"prefix-{target}"
                (prefix / "lib" / "pkgconfig").mkdir(parents=True)
                (prefix / "lib" / "cmake" / "ghostty-vt").mkdir(parents=True)
                (prefix / "lib" / real).write_bytes(b"library")
                (prefix / "lib" / "libghostty-vt.a").write_bytes(b"archive")
                (prefix / "lib" / "pkgconfig" / "libghostty-vt.pc").write_text("prefix=/tmp/should-not-ship\n")
                (prefix / "lib" / "cmake" / "ghostty-vt" / "config.cmake").write_text("# no\n")
                license_path = root / f"LICENSE-{target}"
                license_path.write_text("MIT\n")
                stage = root / f"stage-{target}"
                stage.mkdir()
                manifest = MODULE.stage_runtime(
                    prefix, license_path, stage, target, False, {"zig": "fixture"}
                )
                self.assertTrue((stage / "lib" / real).is_file())
                self.assertEqual(os.readlink(stage / "lib" / links[0]), real)
                self.assertEqual(os.readlink(stage / "lib" / links[1]), links[0])
                self.assertTrue((stage / "LICENSE").is_file())
                self.assertEqual(manifest["version"], "1.1.0")
                self.assertEqual(manifest["target"], target)
                self.assertIn("files", manifest)
                all_paths = [path.relative_to(stage).as_posix() for path in stage.rglob("*")]
                self.assertFalse(any(path.endswith(".pc") for path in all_paths))
                self.assertFalse(any("cmake" in path for path in all_paths))
                self.assertFalse((stage / "lib" / "libghostty-vt.a").exists())
                static_stage = root / f"static-{target}"
                static_stage.mkdir()
                MODULE.stage_runtime(prefix, license_path, static_stage, target, True, {"zig": "fixture"})
                self.assertTrue((static_stage / "lib" / "libghostty-vt.a").is_file())


if __name__ == "__main__":
    unittest.main()
