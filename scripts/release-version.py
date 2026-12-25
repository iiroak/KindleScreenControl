#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Check calendar versions offline or select the next unused tag on origin."""
import argparse
from datetime import date, datetime
import json
from pathlib import Path
import re
import subprocess
from zoneinfo import ZoneInfo

ROOT = Path(__file__).resolve().parents[1]
ZONE = ZoneInfo("America/Santiago")
PATTERN = re.compile(r"([1-9][0-9]{3})\.([1-9][0-9]?)\.([1-9][0-9]?)(?:-([1-9][0-9]*))?")
LEGACY = {"2026.12.25", "2026.12.26", "2026.12.27"}


def parse_version(value):
    match = PATTERN.fullmatch(value)
    if not match:
        raise ValueError(f"Invalid calendar version: {value}")
    year, month, day, revision = map(int, match.groups("0"))
    if revision > 2**31 - 1:
        raise ValueError("Revision out of range")
    return date(year, month, day), revision


def kpm_version(value):
    day, revision = parse_version(value)
    if value in LEGACY:
        return [day.year, day.month, day.day]
    return [day.year, day.month * 100 + day.day, revision]


def next_version(today, tags):
    base = f"{today.year}.{today.month}.{today.day}"
    revisions = []
    for tag in tags:
        if not tag.startswith("v"):
            continue
        try:
            day, revision = parse_version(tag[1:])
        except ValueError:
            continue
        if day == today:
            revisions.append(revision)
    if base in LEGACY:
        revisions.append(0)
    return f"{base}-{max(revisions) + 1}" if revisions else base


def check_package(value, today):
    day, _ = parse_version(value)
    if day > today or value in LEGACY:
        raise ValueError(f"Future or reserved release {value}. Run scripts/release-version.py --next")
    manifest = json.loads((ROOT / "packaging/kpm/manifest.json").read_text())
    if manifest["version"] != kpm_version(value):
        raise ValueError(f"Expected KPM version {kpm_version(value)} for {value}")
    ui = (ROOT / "ksc-ui/Cargo.toml").read_text()
    if f'version = "{value}"' not in ui.splitlines():
        raise ValueError("Different ksc-ui version")
    if f"<version>{value}</version>" not in (ROOT / "kual/config.xml").read_text():
        raise ValueError("Different KUAL version")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--next", action="store_true", help="Print today's next unused release")
    mode.add_argument("--check", action="store_true", help="Require the next unused release before publishing")
    mode.add_argument("--package", action="store_true", help="Validate an offline build, including past releases")
    args = parser.parse_args()
    today = datetime.now(ZONE).date()
    if not args.package:
        refs = subprocess.check_output(["git", "ls-remote", "--tags", "--refs", "origin"], cwd=ROOT, text=True)
        expected = next_version(today, (line.split("/")[-1] for line in refs.splitlines()))
        if args.next:
            print(expected)
            return
    version = re.search(r'^version = "([^"]+)"$', (ROOT / "Cargo.toml").read_text(), re.M)[1]
    check_package(version, today)
    if args.check and version != expected:
        raise ValueError(f"Expected {expected} for {today} in America/Santiago, got {version}")
    print(".".join(map(str, kpm_version(version))) if args.package else version)


if __name__ == "__main__":
    try:
        main()
    except ValueError as error:
        raise SystemExit(str(error)) from error
