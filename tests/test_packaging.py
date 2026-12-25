# SPDX-License-Identifier: GPL-3.0-only
"""Exercise the release scripts and KPM hooks without touching a Kindle."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]


class Packaging(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for path in ("scripts", "packaging", "documents", "kual"):
            shutil.copytree(ROOT / path, self.root / path)
        for path in ("LICENSE", "NOTICE", "TESTING.md", "Cargo.toml",
                     "ksc-ui/Cargo.toml", "ksc-ui/assets/fonts/OFL-Liberation.txt"):
            dest = self.root / path
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / path, dest)
        self.dist = self.root / "dist"
        self.dist.mkdir()
        for binary in ("kscd", "ksc-ui"):
            (self.dist / binary).write_text("#!/bin/sh\nexit 0\n")
        self.manifest = json.loads((self.root / "packaging/kpm/manifest.json").read_text())
        self.version = ".".join(map(str, self.manifest["version"]))

    def test_install_upgrade_and_remove(self):
        subprocess.run(["./scripts/package-release.sh"], cwd=self.root, check=True)
        subprocess.run(["sha256sum", "-c", "SHA256SUMS"], cwd=self.dist, check=True)
        app = "kindle-screen-control"
        book = "documents/KindleScreenControl.sh"
        pkg = self.root / "package"
        with zipfile.ZipFile(self.dist / f"KindleScreenControl-v{self.version}-kindle.zip") as z:
            self.assertIsNone(z.testzip())
            self.assertEqual(z.read(book), (ROOT / book).read_bytes())
            self.assertNotIn(b"/kmc/bin/kpm", z.read(book))
            with tarfile.open(self.dist / f"{app}_{self.version}_kindlehf.kpkg", "r:gz") as t:
                self.assertEqual(json.load(t.extractfile("manifest.json")), self.manifest)
                self.assertEqual(self.manifest["manifest_version"], 2)
                self.assertEqual(self.manifest["supported_platforms"], ["kindlehf"])
                self.assertEqual(self.manifest["id"], app)
                self.assertFalse({"rootfs", "startup.sh", f"{app}/config.toml"} & set(t.getnames()))
                for name in z.namelist():
                    if name.startswith(app + "/") and not name.endswith("/"):
                        self.assertEqual(t.extractfile(name).read(), z.read(name))
                t.extractall(pkg, filter="data")

        # Redirect the hooks to a temporary user partition and stub KPM.
        drive = self.root / "us"
        kpm = self.root / "kpm"
        kpm.write_text('#!/bin/sh\necho "$@"\n')
        kpm.chmod(0o755)
        for name in ("install.sh", "launch.sh", "uninstall.sh", book):
            script = pkg / name
            text = script.read_text().replace("/mnt/us", str(drive))
            text = text.replace("/var/local/kmc/bin/kpm", str(kpm))
            script.write_text(text.replace("/proc/cmdline", "/dev/null"))
            subprocess.run(["sh", "-n", script], check=True)

        def run(*args):
            return subprocess.check_output(["sh", *args], cwd=pkg, text=True).strip()

        run("install.sh")
        self.assertEqual(run(drive / book), "launch " + app)
        launcher = drive / app / "bin/library.sh"
        self.assertEqual(launcher.read_bytes(), (ROOT / book).read_bytes())
        launcher.write_text("echo started\n")
        self.assertEqual(run("launch.sh"), "started")
        config = drive / app / "config.toml"
        config.write_text("port = 6789")
        run("uninstall.sh", "upgrade")
        self.assertFalse(launcher.exists())
        run("install.sh", "upgrade")
        self.assertEqual(config.read_text(), "port = 6789")
        self.assertTrue(launcher.exists())
        run("uninstall.sh")
        self.assertFalse((drive / book).exists())
        self.assertFalse((drive / app).exists())
        self.assertTrue((pkg / app / "bin/kscd").exists())

    def test_ssh_payload(self):
        ssh = self.root / "ssh"
        ssh.write_text('#!/bin/sh\ncat > payload.tar\n')
        ssh.chmod(0o755)
        subprocess.run(["./scripts/deploy-kindle.sh", "example.invalid"], cwd=self.root,
                       env={"PATH": str(self.root) + ":" + os.environ["PATH"]}, check=True)
        with tarfile.open(self.root / "payload.tar") as t:
            name = "documents/KindleScreenControl.sh"
            self.assertEqual(t.extractfile(name).read(), (ROOT / name).read_bytes())
            self.assertNotIn("kindle-screen-control/config.toml", t.getnames())
            for binary in ("kscd", "ksc-ui"):
                self.assertTrue(t.getmember("kindle-screen-control/bin/" + binary).mode & 0o111)
