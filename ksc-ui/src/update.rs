// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
// Both installation methods use the same verified GitHub asset. Only KPM
// runs package hooks. Standalone installs take a fixed list of regular files.
use crate::service::{ServicePaths, is_running, stop_service};
use flate2::read::GzDecoder;
use ring::digest::{Context, SHA256};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const LATEST: &str =
    "https://github.com/iiroak/KindleScreenControl/releases/latest/download/SHA256SUMS";
const DOWNLOAD: &str = "https://github.com/iiroak/KindleScreenControl/releases/download";
const KPM: &str = "/var/local/kmc/bin/kpm";
const BOOK: &str = "documents/KindleScreenControl.sh";
const APP: &str = "kindle-screen-control";
const LIBRARY: &str = "kindle-screen-control/bin/library.sh";
const MAX_PACKAGE: u64 = 32 * 1024 * 1024;
const FILES: &[&str] = &[
    "kindle-screen-control/bin/kscd",
    "kindle-screen-control/bin/start.sh",
    "kindle-screen-control/bin/stop.sh",
    "kindle-screen-control/bin/status.sh",
    "kindle-screen-control/bin/diag.sh",
    "kindle-screen-control/bin/firewall.sh",
    "kindle-screen-control/LICENSE",
    "kindle-screen-control/NOTICE",
    "kindle-screen-control/OFL-Liberation.txt",
    "kindle-screen-control/TESTING.md",
    "kindle-screen-control/bin/ksc-ui",
    BOOK,
];

#[derive(Debug, PartialEq)]
pub enum Error {
    Network,
    Invalid,
    Storage,
    Stop,
    Install,
    Recovery,
}

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Storage
    }
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    digest: String,
}

// KPM compares three unsigned integers. Use [year, MMDD, revision] so
// the suffix sorts numerically *after* the base release, unlike SemVer.
fn version(text: &str) -> Result<[u32; 3]> {
    fn number(s: &str) -> Result<u32> {
        let n = s.parse::<u32>().map_err(|_| Error::Invalid)?;
        if n.to_string() != s || n == 0 {
            return Err(Error::Invalid);
        }
        Ok(n)
    }
    // These tags were already shipped on Dec 25 with the original KPM layout.
    // Reserve them permanently so a cached old release never appears newer.
    match text {
        "2026.12.25" => return Ok([2026, 12, 25]),
        "2026.12.26" => return Ok([2026, 12, 26]),
        "2026.12.27" => return Ok([2026, 12, 27]),
        _ => {}
    }
    let (date, revision) = match text.split_once('-') {
        Some((date, rev)) => (date, number(rev)?),
        None => (text, 0),
    };
    let mut parts = date.split('.');
    let mut next = || number(parts.next().ok_or(Error::Invalid)?);
    let (year, month, day) = (next()?, next()?, next()?);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return Err(Error::Invalid),
    };
    if parts.next().is_some()
        || !(1000..=9999).contains(&year)
        || day > days
        || revision > i32::MAX as u32
    {
        return Err(Error::Invalid);
    }
    Ok([year, month * 100 + day, revision])
}

fn filename(v: &str) -> String {
    format!("{APP}_{v}_kindlehf.kpkg")
}

fn parse_latest(data: &[u8], current: &str) -> Result<Option<Release>> {
    // GitHub's stable release alias doesn't use the anonymous REST API quota.
    // Pin the subsequent package request to this exact version, even if latest changes.
    let checksums = std::str::from_utf8(data).map_err(|_| Error::Invalid)?;
    let mut candidates = checksums.lines().filter_map(|line| {
        let (digest, name) = line.split_once("  ")?;
        let v = name
            .strip_prefix("kindle-screen-control_")?
            .strip_suffix("_kindlehf.kpkg")?;
        Some((v, digest))
    });
    let (v, digest) = candidates.next().ok_or(Error::Invalid)?;
    if candidates.next().is_some()
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(Error::Invalid);
    }
    if version(v)? <= version(current)? {
        return Ok(None);
    }
    Ok(Some(Release {
        version: v.into(),
        digest: digest.to_ascii_lowercase(),
    }))
}

fn fetch(url: &str, seconds: u64) -> Result<impl Read> {
    #[expect(
        deprecated,
        reason = "ring supports the static ARMv7 musl target without an AWS-LC toolchain"
    )]
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(rustls::crypto::ring::default_provider().into())
        .build();
    let agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .user_agent(concat!("KindleScreenControl/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .max_redirects(4)
        .build()
        .new_agent();
    let response = agent.get(url).call().map_err(|_| Error::Network)?;
    if response.status() != 200 {
        return Err(Error::Network);
    }
    Ok(response.into_body().into_reader())
}

pub fn check() -> Result<Option<Release>> {
    let mut data = Vec::new();
    fetch(LATEST, 15)?
        .take(8193)
        .read_to_end(&mut data)
        .map_err(|_| Error::Network)?;
    if data.len() > 8192 {
        return Err(Error::Invalid);
    }
    parse_latest(&data, env!("CARGO_PKG_VERSION"))
}

fn download(mut reader: impl Read, release: &Release, path: &Path) -> Result<()> {
    let mut out = File::create_new(path)?;
    let mut hash = Context::new(&SHA256);
    let mut buf = [0; 32 * 1024];
    let mut size = 0;
    loop {
        let n = reader.read(&mut buf).map_err(|_| Error::Network)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_PACKAGE {
            return Err(Error::Invalid);
        }
        out.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
    }
    let digest: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if size == 0 || digest != release.digest {
        return Err(Error::Invalid);
    }
    out.sync_all()?;
    Ok(())
}

fn stage(package: &Path, dest: &Path, v: &str, managed: bool) -> Result<()> {
    fs::create_dir_all(dest.join(APP).join("bin"))?;
    fs::create_dir_all(dest.join("documents"))?;
    let stream = GzDecoder::new(File::open(package)?).take(96 * 1024 * 1024);
    let mut archive = tar::Archive::new(stream);
    let mut manifest = false;
    for entry in archive.entries()? {
        let mut entry = entry.map_err(|_| Error::Invalid)?;
        let path = entry.path().map_err(|_| Error::Invalid)?;
        let name = path.to_str().ok_or(Error::Invalid)?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        if !entry.header().entry_type().is_file() || entry.size() == 0 {
            return Err(Error::Invalid);
        }
        if name == "manifest.json" {
            if manifest || entry.size() > 16384 {
                return Err(Error::Invalid);
            }
            let m: Value = serde_json::from_reader(entry).map_err(|_| Error::Invalid)?;
            if m["id"] != APP
                || m["version"] != serde_json::json!(version(v)?)
                || m["manifest_version"] != 2
                || m["supported_platforms"] != serde_json::json!(["kindlehf"])
            {
                return Err(Error::Invalid);
            }
            manifest = true;
            continue;
        }
        // The KPM book calls kpm launch. USB/SSH use the full launcher instead.
        let output = match name {
            LIBRARY if !managed => BOOK,
            BOOK if !managed => continue,
            LIBRARY => LIBRARY,
            _ if FILES.contains(&name) => name,
            "install.sh" | "launch.sh" | "uninstall.sh" => continue,
            _ => return Err(Error::Invalid),
        };
        let mut file = File::create_new(dest.join(output))?;
        if output.contains("/bin/") || output == BOOK {
            file.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        let expected = entry.size();
        if io::copy(&mut entry, &mut file)? != expected {
            return Err(Error::Invalid);
        }
        file.sync_all()?;
    }
    if !manifest || files(managed).any(|f| !dest.join(f).is_file()) {
        return Err(Error::Invalid);
    }
    Ok(())
}

fn files(managed: bool) -> impl Iterator<Item = &'static str> {
    FILES.iter().copied().chain(managed.then_some(LIBRARY))
}

fn managed_install(root: &Path) -> Result<bool> {
    let book = fs::read_to_string(root.join(BOOK))?;
    Ok(book
        .lines()
        .any(|line| line.trim() == "exec /var/local/kmc/bin/kpm launch kindle-screen-control"))
}

// Kindle's fsp returns EXDEV when moving into documents, even though
// stat reports the same device. Keep the old launcher intact until a
// complete copy can be renamed inside its own directory. The source
// lives in the update workspace and is cleaned up with it.
fn replace_file(source: &Path, target: &Path) -> io::Result<()> {
    match fs::rename(source, target) {
        Err(err) if err.kind() == io::ErrorKind::CrossesDevices => {
            let dir = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
            let mut input = File::open(source)?;
            let mut local = tempfile::Builder::new()
                .prefix(".ksc-update-")
                .tempfile_in(dir)?;
            io::copy(&mut input, &mut local)?;
            local
                .as_file()
                .set_permissions(input.metadata()?.permissions())?;
            local.as_file().sync_all()?;
            local.persist(target).map_err(|e| e.error)?;
            Ok(())
        }
        result => result,
    }
}

fn apply(root: &Path, staged: &Path, package: &Path, managed: bool, kpm: &Path) -> Result<()> {
    if managed {
        let status = Command::new(kpm)
            .args(["-y", "install"])
            .arg(format!("file://{}", package.display()))
            .status()?;
        if !status.success() {
            return Err(Error::Install);
        }
        // Some KPM versions can report success for a skipped upgrade.
        for name in files(true) {
            let mut expected = File::open(staged.join(name))?;
            let mut actual = File::open(root.join(name))?;
            if expected.metadata()?.len() != actual.metadata()?.len() {
                return Err(Error::Install);
            }
            let mut a = [0; 8192];
            let mut b = [0; 8192];
            loop {
                let n = expected.read(&mut a)?;
                if n == 0 {
                    break;
                }
                actual.read_exact(&mut b[..n])?;
                if a[..n] != b[..n] {
                    return Err(Error::Install);
                }
            }
        }
    } else {
        for name in files(false) {
            replace_file(&staged.join(name), &root.join(name)).inspect_err(|err| {
                eprintln!("Update failed replacing {name}: {err}");
            })?;
        }
    }
    Ok(())
}

fn replace(
    paths: &ServicePaths,
    work: &Path,
    package: &Path,
    managed: bool,
    kpm: &Path,
) -> Result<()> {
    let root = paths.base_dir.parent().ok_or(Error::Storage)?;
    // KPM normally keeps config.toml on upgrade. Keep a copy in memory
    // in case an older package manager removes it during uninstall.
    let config = paths.config_path();
    let settings = if managed && config.try_exists()? {
        Some(fs::read(&config)?)
    } else {
        None
    };
    let backup = work.join("backup");
    fs::create_dir_all(backup.join(APP).join("bin"))?;
    fs::create_dir_all(backup.join("documents"))?;
    for name in files(managed) {
        let src = root.join(name);
        if src.try_exists()? {
            fs::copy(src, backup.join(name))?;
        }
    }
    if is_running(paths).is_some() {
        stop_service(paths).map_err(|_| Error::Stop)?;
    }
    let installed = apply(root, &work.join("new"), package, managed, kpm);
    if managed {
        fs::create_dir_all(paths.base_dir.join("bin")).map_err(|_| Error::Recovery)?;
        if let Some(settings) = settings
            && !config.try_exists()?
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(config)
                .map_err(|_| Error::Recovery)?;
            file.write_all(&settings)
                .and_then(|_| file.sync_all())
                .map_err(|_| Error::Recovery)?;
        }
    }
    if installed.is_ok() {
        return Ok(());
    }
    // Only restore files we own. Never replace config.toml or the user's other files.
    let mut failed = false;
    for name in files(managed) {
        let saved = backup.join(name);
        let target = root.join(name);
        if saved.exists() {
            failed |= replace_file(&saved, &target)
                .inspect_err(|err| eprintln!("Update failed restoring {name}: {err}"))
                .is_err();
        } else if target.exists() {
            failed |= fs::remove_file(target).is_err();
        }
    }
    Err(if failed || managed {
        Error::Recovery
    } else {
        Error::Install
    })
}

pub fn install(paths: &ServicePaths, release: &Release) -> Result<()> {
    if version(&release.version)? <= version(env!("CARGO_PKG_VERSION"))? {
        return Err(Error::Invalid);
    }
    let root = paths.base_dir.parent().ok_or(Error::Storage)?;
    // The Library can start more than one UI instance. Serialize updates
    // across processes, including the download and KPM handoff.
    let lock = File::open(root)?;
    lock.try_lock().map_err(|_| Error::Install)?;
    let managed = managed_install(root)?;
    let kpm = Path::new(KPM);
    if managed && !kpm.is_file() {
        return Err(Error::Install);
    }
    let work = tempfile::Builder::new()
        .prefix(".ksc-update-")
        .tempdir_in(root)?;
    let name = filename(&release.version);
    let package = work.path().join(&name);
    let url = format!("{DOWNLOAD}/v{}/{name}", release.version);
    download(fetch(&url, 120)?, release, &package)?;
    stage(
        &package,
        &work.path().join("new"),
        &release.version,
        managed,
    )?;
    // The Library's powerd watcher normally terminates the UI on suspend.
    // Defer that during file replacement, but never during network I/O.
    let marker = format!("/var/tmp/ksc-install.{}", std::process::id());
    let _guard = if cfg!(all(target_os = "linux", target_arch = "arm")) {
        Some(
            tempfile::Builder::new()
                .prefix(&marker)
                .rand_bytes(0)
                .tempfile_in("/var/tmp")?,
        )
    } else {
        None
    };
    replace(paths, work.path(), &package, managed, kpm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};

    const NEXT: &str = "2027.1.2-1";
    fn sums(v: &str) -> String {
        format!("{}  {}\n", "a".repeat(64), filename(v))
    }

    #[test]
    fn revisions_follow_the_calendar_and_match_kpm() {
        let ordered = [
            "2026.12.25",
            "2026.12.26",
            "2026.12.27",
            "2026.12.25-1",
            "2026.12.25-2",
            "2026.12.25-10",
            "2026.12.26-1",
            "2026.12.27-1",
            "2026.12.28",
            "2026.12.28-1",
            "2027.1.1",
            "2027.1.1-1",
            "2028.2.29",
        ];
        for pair in ordered.windows(2) {
            let [old, new] = pair else { unreachable!() };
            assert!(parse_latest(sums(new).as_bytes(), old).unwrap().is_some());
            assert!(parse_latest(sums(old).as_bytes(), new).unwrap().is_none());
        }
        assert_eq!(version("2026.12.25-2").unwrap(), [2026, 1225, 2]);
        assert_eq!(version("2027.1.1").unwrap(), [2027, 101, 0]);
        for invalid in [
            "2027.1.2-0",
            "2027.1.2-01",
            "2027.1.2-",
            "2027.1.2-1-1",
            "2027.1.2-2147483648",
            "2027.2.29",
            "2027.4.31",
            "2027.0.1",
        ] {
            assert!(version(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn only_one_newer_calendar_release() {
        assert_eq!(
            parse_latest(sums(NEXT).as_bytes(), "2026.12.31")
                .unwrap()
                .unwrap()
                .version,
            NEXT
        );
        for v in [NEXT, "2027.1.10", "2027.10.1"] {
            assert!(parse_latest(sums(NEXT).as_bytes(), v).unwrap().is_none());
        }
        for invalid in [
            "2027.1.2-rc",
            "2027.1.2/other",
            "2027.13.2",
            "v2027.1.2",
            "2027.1.2.1",
        ] {
            assert!(parse_latest(sums(invalid).as_bytes(), NEXT).is_err());
        }
        assert!(parse_latest(sums(NEXT).repeat(2).as_bytes(), NEXT).is_err());
        assert!(parse_latest(&sums(NEXT).as_bytes()[1..], NEXT).is_err());
    }

    #[test]
    fn altered_download_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let r = parse_latest(sums(NEXT).as_bytes(), "2026.12.25")
            .unwrap()
            .unwrap();
        assert_eq!(
            download(&b"incomplete"[..], &r, &dir.path().join("file")),
            Err(Error::Invalid)
        );
    }

    fn package(dir: &Path) -> std::path::PathBuf {
        let p = dir.join(filename(NEXT));
        let gzip = GzEncoder::new(File::create(&p).unwrap(), Compression::fast());
        let mut tar = tar::Builder::new(gzip);
        for name in files(true).chain(["manifest.json", "install.sh", "uninstall.sh", "launch.sh"])
        {
            let body = match name {
                "manifest.json" => {
                    r#"{"manifest_version":2,"version":[2027,102,1],"id":"kindle-screen-control","supported_platforms":["kindlehf"]}"#
                }
                BOOK => "exec /var/local/kmc/bin/kpm launch kindle-screen-control\n",
                LIBRARY => "standalone",
                _ => "new",
            };
            let mut h = tar::Header::new_gnu();
            h.set_mode(0o644);
            h.set_size(body.len() as u64);
            h.set_cksum();
            tar.append_data(&mut h, name, body.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
        p
    }

    fn setup(root: &Path, managed: bool) -> ServicePaths {
        let paths = ServicePaths {
            base_dir: root.join(APP),
            pid_file: root.join("test.pid"),
            ..Default::default()
        };
        fs::create_dir_all(paths.base_dir.join("bin")).unwrap();
        fs::create_dir_all(root.join("documents")).unwrap();
        fs::write(paths.config_path(), "port = 7123").unwrap();
        for name in files(managed) {
            fs::write(root.join(name), "old").unwrap();
        }
        if managed {
            fs::write(
                root.join(BOOK),
                "exec /var/local/kmc/bin/kpm launch kindle-screen-control\n",
            )
            .unwrap();
        }
        assert_eq!(managed_install(root).unwrap(), managed);
        paths
    }

    #[test]
    fn standalone_upgrade_preserves_settings_and_restores_after_error() {
        for fail in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let paths = setup(root, false);
            let work = root.join("stage");
            let p = package(root);
            let new = work.join("new");
            stage(&p, &new, NEXT, false).unwrap();
            if fail {
                fs::remove_file(new.join(BOOK)).unwrap();
            }
            let result = replace(&paths, &work, &p, false, Path::new("unused"));
            assert_eq!(result.is_err(), fail);
            assert_eq!(
                fs::read_to_string(root.join(BOOK)).unwrap(),
                if fail { "old" } else { "standalone" }
            );
            assert_eq!(
                fs::read_to_string(paths.kscd_bin()).unwrap(),
                if fail { "old" } else { "new" }
            );
            assert_eq!(
                fs::read_to_string(paths.config_path()).unwrap(),
                "port = 7123"
            );
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn launcher_crosses_filesystems_on_install_and_rollback() {
        use std::os::unix::fs::{MetadataExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let Ok(docs) = tempfile::tempdir_in("/dev/shm") else {
            return;
        };
        if root.metadata().unwrap().dev() == docs.path().metadata().unwrap().dev() {
            return;
        }
        symlink(docs.path(), root.join("documents")).unwrap();
        let paths = setup(root, false);
        let p = package(root);
        for fail in [true, false] {
            let work = root.join(if fail { "bad" } else { "good" });
            let new = work.join("new");
            stage(&p, &new, NEXT, false).unwrap();
            if fail {
                fs::remove_file(new.join(BOOK)).unwrap();
            }
            let result = replace(&paths, &work, &p, false, Path::new("unused"));
            assert_eq!(result, if fail { Err(Error::Install) } else { Ok(()) });
            assert_eq!(
                fs::read_to_string(root.join(BOOK)).unwrap(),
                if fail { "old" } else { "standalone" }
            );
            assert_eq!(fs::read_dir(docs.path()).unwrap().count(), 1);
        }
        assert_eq!(root.join(BOOK).metadata().unwrap().mode() & 0o777, 0o755);
    }

    #[test]
    fn kpm_receives_verified_package_and_must_actually_install() {
        for skip in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let paths = setup(root, true);
            let work = root.join("stage");
            let p = package(root);
            stage(&p, &work.join("new"), NEXT, true).unwrap();
            let kpm = root.join("kpm");
            let action = if skip {
                "exit 0"
            } else {
                "mv kindle-screen-control/config.toml previous && cp -R stage/new/. ."
            };
            fs::write(&kpm, format!("#!/bin/sh\nset -eu\ncd \"$(dirname \"$0\")\"\ntest \"$1 $2 $3\" = \"-y install file://{}\"\n{action}\n",p.display())).unwrap();
            fs::set_permissions(&kpm, fs::Permissions::from_mode(0o700)).unwrap();
            let result = replace(&paths, &work, &p, true, &kpm);
            assert_eq!(result.is_err(), skip);
            assert_eq!(
                fs::read_to_string(paths.kscd_bin()).unwrap(),
                if skip { "old" } else { "new" }
            );
            assert_eq!(
                fs::read_to_string(paths.config_path()).unwrap(),
                "port = 7123"
            );
        }
    }

    #[test]
    fn package_version_must_match_offer() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            stage(
                &package(dir.path()),
                &dir.path().join("new"),
                "2027.1.2-2",
                false
            ),
            Err(Error::Invalid)
        );
    }

    #[test]
    #[ignore = "uses the public GitHub release"]
    fn github_latest_and_digest() {
        let _ = check().unwrap();
        let mut data = Vec::new();
        fetch(LATEST, 15)
            .unwrap()
            .take(8192)
            .read_to_end(&mut data)
            .unwrap();
        let r = parse_latest(&data, "2020.1.1").unwrap().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let name = filename(&r.version);
        let url = format!("{DOWNLOAD}/v{}/{name}", r.version);
        let path = dir.path().join(&name);
        download(fetch(&url, 120).unwrap(), &r, &path).unwrap();
        if version(&r.version).unwrap() >= version("2026.12.26").unwrap() {
            for mode in [true, false] {
                stage(&path, &dir.path().join(mode.to_string()), &r.version, mode).unwrap();
            }
        }
    }
}
