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
        self.version = (self.root / "Cargo.toml").read_text().split('\nversion = "', 1)[1].split('"', 1)[0]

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
            env = dict(PATH=os.environ["PATH"], KSC_BASE_DIR=str(drive / app),
                       KSC_PID_FILE=str(self.root / "kscd.pid"))
            return subprocess.check_output(["sh", *args], cwd=pkg, env=env, text=True).strip()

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
        ssh.write_text('#!/bin/sh\nfor arg do :; done\nprintf "%s" "$arg" > remote.sh\n'
                       'cat > payload.tar\n')
        ssh.chmod(0o755)
        subprocess.run(["./scripts/deploy-kindle.sh", "example.invalid"], cwd=self.root,
                       env={"PATH": str(self.root) + ":" + os.environ["PATH"]}, check=True)
        with tarfile.open(self.root / "payload.tar") as t:
            name = "documents/KindleScreenControl.sh"
            self.assertEqual(t.extractfile(name).read(), (ROOT / name).read_bytes())
            self.assertNotIn("kindle-screen-control/config.toml", t.getnames())
            for binary in ("kscd", "ksc-ui"):
                self.assertTrue(t.getmember("kindle-screen-control/bin/" + binary).mode & 0o111)
        # Execute the actual command argument after local shell quoting.
        drive = self.root / "us"
        command = (self.root / "remote.sh").read_text()
        command = command.replace("/mnt/us", str(drive))
        command = command.replace("/var/run/kscd.pid", str(self.root / "kscd.pid"))
        package = drive / "kindle-screen-control"
        for upgrade in (False, True):
            if upgrade:
                (package / "config.toml").write_text("port = 8081")
            subprocess.run(["sh", "-c", command], cwd=self.root, check=True,
                           input=(self.root / "payload.tar").read_bytes(),
                           stdout=subprocess.DEVNULL)
            self.assertTrue((package / "bin/firewall.sh").exists())
            self.assertTrue((drive / name).exists())
        self.assertEqual((package / "config.toml").read_text(), "port = 8081")

    def service_fixture(self):
        app = self.root / "app"
        bin_dir = app / "bin"
        shutil.copytree(self.root / "scripts/kindle", bin_dir)
        shutil.copy(self.root / "kual/bin/firewall.sh", bin_dir)
        # The copied sleep has its own executable path, so the real PID checks
        # in stop.sh work. Never contact the network or run host iptables.
        shutil.copy(shutil.which("sleep"), bin_dir / "kscd")
        (bin_dir / "nohup").write_text("""#!/bin/sh
echo "${KSCD_TOKEN:+authenticated}" > "$KSC_BASE_DIR/launched"
[ -z "${FAIL_START:-}" ] || exit 1
exec "$1" 15
""")
        (bin_dir / "iptables").write_text("""#!/bin/sh
rule="$KSC_BASE_DIR/accept-$6"
echo "$1 $6" >> "$KSC_BASE_DIR/actions"
case "$1" in
    -C) test -e "$rule" ;;
    -A) touch "$rule" ;;
    -D) rm "$rule" ;;
    *) exit 2 ;;
esac
""")
        for name in ("nohup", "iptables"):
            (bin_dir / name).chmod(0o755)
        env = dict(PATH=str(bin_dir) + ":" + os.environ["PATH"], KSC_BASE_DIR=str(app),
                   KSC_PID_FILE=str(app / "kscd.pid"), KSC_LOG_FILE=str(app / "kscd.log"))
        return app, env

    def test_start_rejects_invalid_configuration_before_changes(self):
        app, env = self.service_fixture()
        for settings in ("auth_enabled = true", "auth_enabled = yes",
                         'auth_enabled = true\ntoken = "  "', 'bind_mode = "local',
                         "port = 0", "language = unknown", "rotate = 12", "invalid line"):
            with self.subTest(settings=settings):
                (app / "config.toml").write_text(settings)
                result = subprocess.run(["sh", "bin/start.sh"], cwd=app, env=env,
                                        capture_output=True, timeout=5)
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse((app / "launched").exists())
                self.assertFalse((app / "actions").exists())

    def test_firewall_lifecycle(self):
        app, env = self.service_fixture()
        # Source start.sh in the test shell to ensure it reaps its own child.
        cycle = """
trap 'if [ -n "${NEW_PID:-}" ]; then kill "$NEW_PID" 2>/dev/null || :; wait "$NEW_PID" || :; fi' EXIT
. ./bin/start.sh
echo 'port = 9000' > config.toml
sh ./bin/stop.sh
"""
        (app / "config.toml").write_text("port = 8081\nauth_enabled = true")
        env["KSCD_TOKEN"] = os.urandom(12).hex()
        subprocess.run(["sh", "-c", cycle], cwd=app, env=env, check=True, timeout=10)
        self.assertEqual((app / "launched").read_text().strip(), "authenticated")
        self.assertEqual((app / "actions").read_text().splitlines(),
                         ["-C 8081", "-A 8081", "-C 8081", "-D 8081"])
        self.assertFalse((app / "accept-8081").exists())
        self.assertFalse((app / "kscd.pid.firewall").exists())

        (app / "accept-9000").touch()
        (app / "actions").unlink()
        subprocess.run(["sh", "-c", cycle], cwd=app, env=env, check=True, timeout=10)
        self.assertTrue((app / "accept-9000").exists())
        self.assertEqual((app / "actions").read_text().splitlines(), ["-C 9000"])

        # A daemon that died without a stop command can leave a managed rule.
        (app / "actions").unlink()
        (app / "accept-6789").touch()
        (app / "kscd.pid.firewall").write_text("6789")
        (app / "config.toml").write_text('bind_mode = "local"')
        subprocess.run(["sh", "-c", cycle], cwd=app, env=env, check=True, timeout=10)
        self.assertEqual((app / "actions").read_text().splitlines(), ["-C 6789", "-D 6789"])
        self.assertFalse((app / "accept-6789").exists())

        (app / "actions").unlink()
        result = subprocess.run(["sh", "-c", cycle], cwd=app, env=dict(env, FAIL_START="1"),
                                timeout=10, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((app / "actions").exists())
        self.assertFalse((app / "kscd.pid").exists())

    def test_diagnostic_filter_preserves_firmware(self):
        for directory in ("scripts/kindle", "kual/bin"):
            script = (self.root / directory / "diag.sh").read_text()
            program = script.split("} | awk '", 1)[1].split("' >", 1)[0]
            output = subprocess.check_output(
                ["awk", program], text=True,
                input='Kindle 5.20.2.0.1 192.0.2.1\n"firmware": "Kindle 5.18.2.1"\n')
            self.assertEqual(output,
                             'Kindle 5.20.2.0.1 [REDACTED_IP]\n"firmware": "Kindle 5.18.2.1"\n')
