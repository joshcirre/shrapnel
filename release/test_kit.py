"""Exercise assembly and integrity failures without signing or running any archive."""
import json
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path

import kit


class Release(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.revision = "f" * 40
        self.info = {
            "version": "0.1.0-alpha.1", "revision": self.revision,
            "embedded_web": True, "embedded_project": "fire-drill", "cloud": False,
            "features": ["workflow/v1"], "interpreter_abi": 1, "signing": "none",
            "reads": ["shrapnel.checkpoint/1", "shrapnel.checkpoint/2"],
            "writes": "shrapnel.checkpoint/2", "binary_sha256": kit.sha(b"fixture"),
        }
        self.inputs = self.root / "inputs"
        self.inputs.mkdir()
        self.files = {name: b"fixture" for name in kit.FILES}
        self.files["TRY.md"] = (kit.HERE / "TRY.md").read_bytes()
        self.files["LICENSE"] = (kit.HERE.parent / "LICENSE").read_bytes()
        self.stage = Namespace(input=self.inputs, out=self.root / "output", revision=self.revision)
        for target in kit.TARGETS:
            self.make(target)

    def make(self, target="aarch64-apple-darwin", override=None, files=None):
        info = {**self.info, "target": target}
        folder = kit.validate(info, self.revision)
        members = {**self.files, "build.json": kit.encode({**info, **(override or {})}), **(files or {})}
        path = self.inputs / f"{folder}.tar.gz"
        path.write_bytes(kit.archive(folder, members))
        return path

    def test_reproducible_kit_and_pins(self):
        kit.assemble(self.stage)
        dest = self.stage.out
        checks = Namespace(input=dest, revision=self.revision)
        kit.verify(checks)
        self.assertEqual(kit.kit_files(self.inputs, self.revision), kit.kit_files(dest, self.revision))
        manifest = json.loads((dest / "manifest.json").read_bytes())
        for platform, entry in manifest["packages"].items():
            self.assertEqual(entry["sha256"], kit.sha((dest / entry["file"]).read_bytes()))
            self.assertIn(platform, entry["file"])
            for template in ("install.sh", "get.sh", "shrapnel.rb"):
                self.assertIn(entry["sha256"], (dest / template).read_text())
        self.assertIn((dest / "install.sh").read_bytes(), (dest / "get.sh").read_bytes())
        self.assertTrue(all("/" not in name for name in kit.kit_files(dest, self.revision)))
        with self.assertRaisesRegex(ValueError, "already exists"):
            kit.assemble(self.stage)
        (dest / "install.sh").write_text("corrupt")
        with self.assertRaisesRegex(ValueError, "install.sh"):
            kit.verify(checks)

    def test_reject_wrong_profile_revision_and_binary(self):
        for key, value in [("revision", "1" * 40), ("revision", None), ("cloud", True),
                           ("embedded_project", "custom"), ("embedded_web", False),
                           ("version", "0.1.0"), ("target", "another"), ("binary_sha256", "0" * 64)]:
            with self.subTest(key=key):
                self.make(override={key: value})
                with self.assertRaises(ValueError):
                    kit.assemble(self.stage)
                self.assertFalse(self.stage.out.exists())

    def test_refuse_mixed_formats_and_missing_platforms(self):
        path = self.make(override={"interpreter_abi": 2})
        with self.assertRaisesRegex(ValueError, "capabilities disagree"):
            kit.assemble(self.stage)
        path.unlink()
        with self.assertRaisesRegex(ValueError, "Missing native packages"):
            kit.assemble(self.stage)

    def test_no_unreviewed_contents_or_paths(self):
        for filename in ("../../outside", ".env", "mine.shrun", "LICENSE"):
            with self.subTest(filename=filename):
                self.make(files={filename: b"unexpected"})
                with self.assertRaises(ValueError):
                    kit.assemble(self.stage)
        self.assertFalse((self.root / "outside").exists())


if __name__ == "__main__":
    unittest.main()
