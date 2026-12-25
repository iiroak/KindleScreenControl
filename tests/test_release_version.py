# SPDX-License-Identifier: GPL-3.0-only
from datetime import date
from pathlib import Path
import runpy
import unittest

release = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts/release-version.py"))


class ReleaseVersion(unittest.TestCase):
    def test_uses_santiago_date_and_increments_only_the_revision(self):
        choose = release["next_version"]
        self.assertEqual(release["ZONE"].key, "America/Santiago")
        tags = ["v2026.12.25", "v2026.12.26", "v2026.12.27"]
        self.assertEqual(choose(date(2026, 12, 25), tags), "2026.12.25-1")
        self.assertEqual(choose(date(2026, 12, 26), tags), "2026.12.26-1")
        tags.extend(["v2026.12.25-1", "v2026.12.25-10", "v2026.12.25-2", "v2026.12.25-rc"])
        self.assertEqual(choose(date(2026, 12, 25), tags), "2026.12.25-11")
        self.assertEqual(choose(date(2027, 1, 1), tags), "2027.1.1")
        self.assertEqual(choose(date(2027, 1, 1), ["v2027.1.1"]), "2027.1.1-1")

    def test_kpm_sort_order_and_calendar_validation(self):
        encode = release["kpm_version"]
        versions = ["2026.12.27", "2026.12.25-1", "2026.12.25-2", "2026.12.25-10",
                    "2026.12.26-1", "2026.12.27-1", "2026.12.28", "2027.1.1"]
        encoded = list(map(encode, versions))
        self.assertTrue(all(a < b for a, b in zip(encoded, encoded[1:])))
        self.assertEqual(encode("2026.12.25-2"), [2026, 1225, 2])
        for invalid in ["2027.2.29", "2027.1.1-0", "2027.1.1-01", "2027.1.1-rc", "2027.1.1-2147483648"]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                encode(invalid)

    def test_rejects_reserved_or_future_release(self):
        for version in ["2026.12.27", "2026.12.26-1", "2027.1.1"]:
            with self.subTest(version=version), self.assertRaisesRegex(ValueError, "Future or reserved"):
                release["check_package"](version, date(2026, 12, 25))
