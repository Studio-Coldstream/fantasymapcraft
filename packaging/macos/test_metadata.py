"""Generated metadata, using the same functions as package.sh; runs on Linux or macOS.

Run: python3 -m unittest discover -s packaging/macos -p 'test_*.py'
Only the Python standard library is needed; Python is not needed to make packages.
"""

import os
import pathlib
import plistlib
import subprocess
import tempfile
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]


def generated(version="", suffix=""):
    # Use the real shared version reader and app id. Isolate its output folders and fonts check.
    with tempfile.TemporaryDirectory() as temporary:
        folder = pathlib.Path(temporary)
        (folder / "fonts").mkdir()
        env = dict(os.environ, CRAFT_FONTS_DIR=temporary, DIST=str(folder / "dist"),
                   CARGO_TARGET_DIR=str(folder / "target"), FANTASYMAPCRAFT_PROFILE="release-checked")
        env.pop("FANTASYMAPCRAFT_VERSION", None)
        result = subprocess.run(
            ["bash", "-c", '''
            set -euo pipefail
            . "$1/packaging/env.sh"
            . "$1/packaging/macos/metadata.sh"
            # As of a release, which is not made of a checkout with changes in it, and a test may run in one.
            NAME_SUFFIX=$3
            if [ "$2" != "workspace" ]; then
              workspace_package() { printf '%s\\n' "$TEST_VERSION"; }
              TEST_VERSION=$2
            fi
            mac_metadata
            printf '%s\\n' "$NAME"
            mac_plist
            ''', "metadata-test", str(ROOT), version, suffix],
            env=env, capture_output=True, check=True,
        )
    name, xml = result.stdout.split(b"\n", 1)
    return name.decode(), plistlib.loads(xml)


class Metadata(unittest.TestCase):
    def test_workspace_bundle_and_download_agree(self):
        version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
        name, info = generated("workspace")
        self.assertEqual(name, f"fantasymapcraft-{version}-macos-aarch64")
        self.assertEqual(info["CFBundleIdentifier"], "studio.coldstream.fantasymapcraft")
        self.assertEqual(info["CFBundleShortVersionString"], version.split("-")[0].split("+")[0])
        self.assertEqual(info["CFBundleVersion"], info["CFBundleShortVersionString"])
        self.assertEqual(info["CFBundleExecutable"], "fantasymapcraft")
        self.assertEqual(info["CFBundleIconFile"], "FantasyMapCraft.icns")
        self.assertEqual(info["CFBundlePackageType"], "APPL")
        self.assertEqual(info["LSMinimumSystemVersion"], "11.0")
        self.assertTrue(info["NSHighResolutionCapable"])
        self.assertFalse(info["NSRequiresAquaSystemAppearance"])
        self.assertEqual(info["LSApplicationCategoryType"], "public.app-category.graphics-design")
        declaration, = info["UTExportedTypeDeclarations"]
        # Neither is true before a map double-clicked in Finder reaches the app.
        self.assertNotIn("CFBundleDocumentTypes", info)
        # Finder would unpack a map that is told to be an archive.
        self.assertNotIn("public.zip-archive", declaration["UTTypeConformsTo"])
        self.assertEqual(declaration["UTTypeTagSpecification"], {
            "public.filename-extension": ["fmap"],
            "public.mime-type": "application/vnd.coldstream.fantasymapcraft+zip",
        })

    def test_prerelease_keeps_full_download_version_and_numeric_bundle_version(self):
        name, info = generated("2.3.4-rc.2+build.7", "-trial")
        self.assertEqual(name, "fantasymapcraft-2.3.4-rc.2+build.7-trial-macos-aarch64")
        self.assertEqual(info["CFBundleVersion"], "2.3.4")
        self.assertEqual(info["CFBundleShortVersionString"], "2.3.4")

    def test_invalid_version_is_refused_before_xml_or_paths_are_written(self):
        for version in ["", "../bad", "1.2.3<&", "1.2"]:
            with self.subTest(version=version), self.assertRaises(subprocess.CalledProcessError):
                generated(version)
