"""Exercise staging on Linux with stand-ins, NOT real Mac signature or image checks."""

import os
import pathlib
import plistlib
import subprocess
import sys
import tempfile
import tomllib
import unittest
import zipfile

from test_metadata import ROOT

VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]


# These tools only model their inputs/outputs. They deliberately do not pretend to make Mach-O,
# icns, signatures or disk images. The ZIP is real so its layout and contents can be inspected.
TOOLS = r'''
import json, os, pathlib, plistlib, sys, zipfile
tool = pathlib.Path(sys.argv[0]).name
args = sys.argv[1:]
with open(os.environ["TEST_CALLS"], "a") as log:
    log.write(json.dumps([tool] + args) + "\n")
target = pathlib.Path(os.environ["CARGO_TARGET_DIR"]) / "aarch64-apple-darwin"
if tool == "uname":
    print("Darwin" if args == ["-s"] else "arm64")
elif tool == "cargo":
    profile = args[args.index("--profile") + 1] if "--profile" in args else "debug"
    folder = target / profile
    folder.mkdir(parents=True, exist_ok=True)
    if "--example" in args:
        icon = folder / "examples/app-icons"
        icon.parent.mkdir(exist_ok=True)
        icon.write_text("#!/bin/sh\nprintf fake-png")
        icon.chmod(0o755)
    else:
        for program in ["fantasymapcraft", "fantasymapcraft-cli"]:
            # Says the version a build of this commit does, unless the test makes it one of another.
            (folder / program).write_text("#!/bin/sh\necho '" + program + " " + os.environ["TEST_VERSION"].replace("COMMIT", os.environ["FANTASYMAPCRAFT_COMMIT"]) + "'\n")
elif tool == "xcrun":
    if args[0] == "lipo":
        print(os.environ.get("TEST_ARCH", "arm64"))
    else:
        print("cmd LC_BUILD_VERSION\nplatform 1\nminos " + os.environ.get("TEST_MIN", "11.0"))
elif tool == "iconutil":
    source = pathlib.Path(args[2])
    assert len(list(source.glob("*.png"))) == 10
    pathlib.Path(args[-1]).write_text("stand-in icns")
elif tool == "plutil":
    plistlib.loads(pathlib.Path(args[-1]).read_bytes())
elif tool == "codesign":
    assert pathlib.Path(args[-1]).exists()
elif tool == "hdiutil":
    if args[0] == "create":
        image = pathlib.Path(args[args.index("-srcfolder") + 1])
        assert (image / "Applications").is_symlink()
        assert os.readlink(image / "Applications") == "/Applications"
        assert "Open Anyway" in (image / "README.txt").read_text()
        pathlib.Path(args[-1]).write_text("stand-in dmg")
    else:
        assert pathlib.Path(args[-1]).is_file()
elif tool == "ditto":
    app = pathlib.Path(args[-2])
    with zipfile.ZipFile(args[-1], "w") as archive:
        for file in app.rglob("*"):
            if file.is_file():
                archive.write(file, file.relative_to(app.parent))
'''


class Staging(unittest.TestCase):
    def run_package(self, folder, **extra):
        tools = folder / "tools"
        tools.mkdir()
        for name in ["uname", "cargo", "rustc", "xcrun", "iconutil", "plutil", "codesign", "hdiutil", "ditto"]:
            executable = tools / name
            executable.write_text(f"#!{sys.executable}\n" + TOOLS)
            executable.chmod(0o755)
        (folder / "fonts/test-face").mkdir(parents=True)
        (folder / "fonts/test-face/OFL.txt").write_text("Our test stand-in for a font licence; no font is included.")
        env = dict(os.environ, PATH=str(tools) + os.pathsep + os.environ["PATH"],
                   DIST=str(folder / "dist"), CARGO_TARGET_DIR=str(folder / "target"),
                   CRAFT_FONTS_DIR=str(folder), FANTASYMAPCRAFT_PROFILE="release-checked",
                   TEST_CALLS=str(folder / "calls"),
                   TEST_VERSION=f"{VERSION}-trial (COMMIT)")
        env.pop("FANTASYMAPCRAFT_VERSION", None)
        env.update(extra)
        return subprocess.run(["bash", str(ROOT / "packaging/macos/package.sh")],
                              env=env, capture_output=True, text=True)

    def test_staged_bundle_archives_checksums_and_signing_order(self):
        import hashlib
        import json

        with tempfile.TemporaryDirectory(prefix="mac package ") as temporary:
            folder = pathlib.Path(temporary)
            result = self.run_package(folder)
            self.assertEqual(result.returncode, 0, result.stderr)
            archive, = (folder / "dist").glob("*.zip")
            self.assertTrue(archive.name.endswith("-trial-macos-aarch64.zip"))
            with zipfile.ZipFile(archive) as zipped:
                prefix = "FantasyMapCraft.app/Contents/"
                info = plistlib.loads(zipped.read(prefix + "Info.plist"))
                self.assertIn(prefix + "MacOS/" + info["CFBundleExecutable"], zipped.namelist())
                self.assertIn(prefix + "MacOS/fantasymapcraft-cli", zipped.namelist())
                for resource in ["FantasyMapCraft.icns", "licences/NOTICE", "licences/ATTRIBUTION.md",
                                 "licences/LICENSE-MIT", "licences/LICENSE-APACHE", "README.txt"]:
                    self.assertIn(prefix + "Resources/" + resource, zipped.namelist())
            sums = folder / "dist/SHA256SUMS-macos-aarch64-trial.txt"
            entries = [line.split() for line in sums.read_text().splitlines()]
            self.assertEqual({name for _, name in entries}, {archive.name, archive.with_suffix(".dmg").name})
            for digest, name in entries:
                self.assertEqual(digest, hashlib.sha256((folder / "dist" / name).read_bytes()).hexdigest())
            calls = [json.loads(line) for line in (folder / "calls").read_text().splitlines()]
            signs = [call for call in calls if call[0] == "codesign" and "--sign" in call]
            self.assertEqual(len(signs), 2)
            self.assertTrue(signs[0][-1].endswith("Contents/MacOS/fantasymapcraft-cli"))
            self.assertTrue(signs[1][-1].endswith("FantasyMapCraft.app"))
            self.assertEqual(signs[1][1:4], ["--force", "--sign", "-"])
            after_signing = calls[calls.index(signs[1]) + 1:]
            self.assertTrue(any(call[0] == "codesign" and "--verify" in call and "--deep" in call for call in after_signing))
            self.assertFalse(any(call[0] in ["cargo", "iconutil", "plutil"] for call in after_signing))

    def test_incompatible_programs_are_refused_before_packaging(self):
        for extra in [{"TEST_ARCH": "x86_64"}, {"TEST_MIN": "14.0"}, {"TEST_VERSION": "0.0.1"}]:
            with self.subTest(extra=extra), tempfile.TemporaryDirectory() as temporary:
                folder = pathlib.Path(temporary)
                result = self.run_package(folder, **extra)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("error:", result.stderr)
                self.assertFalse(list((folder / "dist").glob("*.zip")))
                self.assertNotIn('"codesign",', (folder / "calls").read_text())
