# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
"""Launcher patching for scripts/browser-console.sh; needs no Kindle."""
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/browser-console.sh"
FLAGS = "--enable-logging --v=0 --log-file=/tmp/ksc-browser.log"
# Reduced to the shape of the two known launchers.
CHROOT = """#!/bin/bash
export LD_LIBRARY_PATH="/usr/bin/chromium/lib"
exec chroot /chroot /usr/bin/chromium/bin/kindle_browser --no-zygote --single-process \\
     --enable-grayscale-mode
"""
DIRECT = """#!/bin/bash
export LD_LIBRARY_PATH="/usr/bin/chromium/"
exec /usr/bin/chromium/kindle_browser --disable-gpu \\
     --enable-grayscale-mode --disable-xi2
"""


def run(action, launcher):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "browser"
        path.write_text(launcher)
        return subprocess.run(["sh", str(SCRIPT), action, str(path)], capture_output=True, text=True)


class BrowserConsoleTests(unittest.TestCase):
    def test_flags_follow_the_binary_and_nothing_else_changes(self):
        for launcher in (CHROOT, DIRECT):
            result = run("patch", launcher)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("kindle_browser " + FLAGS + " --", result.stdout)
            self.assertEqual(result.stdout.replace(" " + FLAGS, ""), launcher)

    def test_log_path_depends_on_chroot(self):
        self.assertEqual(run("log-path", CHROOT).stdout, "/tmp/chroot/tmp/ksc-browser.log\n")
        self.assertEqual(run("log-path", DIRECT).stdout, "/tmp/ksc-browser.log\n")

    def test_unknown_launcher_is_rejected(self):
        result = run("patch", "#!/bin/sh\nexec /usr/bin/other\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")


if __name__ == "__main__":
    unittest.main()
