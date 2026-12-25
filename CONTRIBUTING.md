# Contributing to KindleScreenControl

Reports and pull requests in English or Spanish are welcome. For security issues, use [private reporting](SECURITY.md).

## Report a bug or test a Kindle

Include the version, installation method, smallest steps to reproduce, expected result and actual behavior. For a hardware report, follow [the device test guide](TESTING.md) and choose **Reporte de compatibilidad de Kindle** when opening an issue. Include the model and firmware. Distinguish results observed on a physical reader from firmware inspection or simulation.

Remove tokens, serial numbers, network addresses and personal reading data from logs and attachments. Never post your configuration file or an unedited diagnostic dump.

## Send a change

1. Fork the repository and create a branch from `main`. Keep the change focused.
2. Preserve existing REST clients and default CLI output. Include a regression test for a bug fix and update both [English](README.md) and [Spanish](README.es.md) instructions when behavior changes.
3. Run the checks below. Describe the results and any checks you could not run in your pull request against `main`.

Keep generated packages and device captures out of Git. Preserve the [license](LICENSE), [attribution](NOTICE) and third-party notices.

## Local checks

Use Linux with stable Rust, rustfmt, Clippy, a C compiler, Bash, Python 3 with Pillow and a recent Node.js. Run from the repository root. The Python integration tests use the debug daemon built by the fourth command.

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo build --locked
python3 -m unittest discover -s tests -v
node --test tests/viewer.test.js
```

These checks run without a Kindle. For changes to the on-device UI or installation, also build the ARM binaries and package them using Docker.

```sh
./scripts/build-arm.sh
./scripts/package-release.sh
```

If you test on hardware, record which launcher you used and whether an upgrade preserved your settings.
