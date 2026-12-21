//! The bundled official `tunnel-client`, found only inside this app and
//! checked before every start. Never looked up on `PATH` or taken from the
//! environment.
//!
//! The build verifies the official archive and the upstream helper by
//! SHA-256, signs the helper as nested code and records the final helper's
//! SHA-256 in the app's Info.plist before the app is signed. At run time the
//! signature of the app bundle the running executable is in is checked
//! first, strictly and with nested code, so the Info.plist value is the
//! sealed one; then the helper file and its folders are checked and must
//! match that value. Both checks read files, so callers run them off the
//! main thread.

use std::fs;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Info.plist key holding the packaged helper's SHA-256 (lowercase hex).
pub const PLIST_KEY: &str = "WX2GPTTunnelClientSHA256";
const MAX_HELPER: u64 = 128 * 1024 * 1024;
const MAX_PLIST: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperError {
    /// Not an app bundle with a helper (a development build, or an app
    /// that was not packaged by build.sh).
    Missing,
    /// The helper differs from the packaged one, or its file is unsafe.
    Changed,
    /// The app's own path cannot be passed to the helper safely.
    AppLocation,
}

/// A helper file that matched the sealed checksum, and the command the
/// helper runs for Dot's events (this app's own executable).
#[derive(Debug, Clone)]
pub struct Helper {
    pub path: PathBuf,
    pub mcp_command: String,
}

/// Finds and checks the helper of the running app. Slow: run it off the
/// main thread.
pub fn bundled() -> Result<Helper, HelperError> {
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| HelperError::Missing)?;
    let app = exe
        .parent()
        .filter(|d| d.file_name().is_some_and(|n| n == "MacOS"))
        .and_then(Path::parent)
        .filter(|d| d.file_name().is_some_and(|n| n == "Contents"))
        .and_then(Path::parent)
        .ok_or(HelperError::Missing)?;
    from_app(app, &exe, std::process::id())
}

/// Checks the helper of the app bundle at `app`, whose executable is `exe`.
fn from_app(app: &Path, exe: &Path, pid: u32) -> Result<Helper, HelperError> {
    let contents = app.join("Contents");
    let helpers = contents.join("Helpers");
    let path = helpers.join("tunnel-client");
    if fs::symlink_metadata(&path).is_err() {
        return Err(HelperError::Missing);
    }
    seal_intact(app)?;
    for dir in [app, &contents, &helpers] {
        safe_folder(dir)?;
    }
    let expected = read_limited(&contents.join("Info.plist"), MAX_PLIST)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|plist| plist_string(&plist, PLIST_KEY))
        .ok_or(HelperError::Changed)?;
    verify(&path, &expected)?;
    Ok(Helper {
        mcp_command: mcp_command(exe, pid)?,
        path,
    })
}

/// The bundle's signature, its resources (Info.plist) and nested code (the
/// helper) are intact on disk.
fn seal_intact(app: &Path) -> Result<(), HelperError> {
    use core_foundation::url::CFURL;
    use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
    let requirement: SecRequirement = "identifier \"org.wx2gpt.desktop\""
        .parse()
        .map_err(|_| HelperError::Changed)?;
    let url = CFURL::from_path(app, true).ok_or(HelperError::Changed)?;
    SecStaticCode::from_path(&url, Flags::NONE)
        .and_then(|code| {
            code.check_validity(
                Flags::CHECK_NESTED_CODE | Flags::STRICT_VALIDATE | Flags::RESTRICT_SYMLINKS,
                &requirement,
            )
        })
        .map_err(|_| HelperError::Changed)
}

/// A real folder (not a link) that only this user or root can change.
fn safe_folder(dir: &Path) -> Result<(), HelperError> {
    let meta = fs::symlink_metadata(dir).map_err(|_| HelperError::Missing)?;
    let uid = unsafe { libc::getuid() };
    let ok = meta.file_type().is_dir()
        && (meta.uid() == uid || meta.uid() == 0)
        && meta.permissions().mode() & 0o022 == 0;
    ok.then_some(()).ok_or(HelperError::Changed)
}

/// The helper splits its `--mcp.command` on whitespace, so only plain
/// absolute paths are passed. The events server ends with the app `pid`.
pub fn mcp_command(exe: &Path, pid: u32) -> Result<String, HelperError> {
    let path = exe.to_str().ok_or(HelperError::AppLocation)?;
    let plain = path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'));
    if !path.starts_with('/') || !plain || path.contains("/../") {
        return Err(HelperError::AppLocation);
    }
    Ok(format!("{path} dot-events --exit-with-app {pid}"))
}

/// A regular file, not a link, owned by this user or root, writable by no
/// one else, whose SHA-256 is `expected`.
pub fn verify(path: &Path, expected: &str) -> Result<(), HelperError> {
    let meta = fs::symlink_metadata(path).map_err(|_| HelperError::Missing)?;
    let uid = unsafe { libc::getuid() };
    let mode = meta.permissions().mode();
    let safe = meta.file_type().is_file()
        && (meta.uid() == uid || meta.uid() == 0)
        && mode & 0o022 == 0
        && mode & 0o100 != 0
        && meta.len() <= MAX_HELPER;
    if !safe {
        return Err(HelperError::Changed);
    }
    let bytes = read_limited(path, MAX_HELPER).map_err(|_| HelperError::Changed)?;
    let actual = hex(&Sha256::digest(&bytes));
    if expected.len() == 64 && actual == expected.to_ascii_lowercase() {
        Ok(())
    } else {
        Err(HelperError::Changed)
    }
}

fn read_limited(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The `<string>` right after `<key>KEY</key>` in an XML property list.
fn plist_string(plist: &str, key: &str) -> Option<String> {
    let after = plist.split_once(&format!("<key>{key}</key>"))?.1;
    let value = after.trim_start().strip_prefix("<string>")?;
    let value = value.split_once("</string>")?.0.trim();
    (value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| value.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wx2gpt-helper-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, bytes: &[u8], mode: u32) {
        fs::write(path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn only_the_sealed_helper_file_is_accepted() {
        let dir = scratch("file");
        let helper = dir.join("tunnel-client");
        write(&helper, b"synthetic helper", 0o755);
        let sum = hex(&Sha256::digest(b"synthetic helper"));
        assert_eq!(verify(&helper, &sum), Ok(()));
        assert_eq!(verify(&helper, &sum.to_uppercase()), Ok(()));
        assert_eq!(verify(&helper, &"0".repeat(64)), Err(HelperError::Changed));
        assert_eq!(verify(&helper, ""), Err(HelperError::Changed));
        // Writable by others, or not executable.
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(verify(&helper, &sum), Err(HelperError::Changed));
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(verify(&helper, &sum), Err(HelperError::Changed));
        // A link to the right file is still refused.
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
        let link = dir.join("link");
        symlink(&helper, &link).unwrap();
        assert_eq!(verify(&link, &sum), Err(HelperError::Changed));
        assert_eq!(verify(&dir.join("absent"), &sum), Err(HelperError::Missing));
        // Folders: private or root's only, never a link.
        assert_eq!(safe_folder(&dir), Ok(()));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(safe_folder(&dir), Err(HelperError::Changed));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let linked = dir.with_extension("link");
        symlink(&dir, &linked).unwrap();
        assert_eq!(safe_folder(&linked), Err(HelperError::Changed));
        fs::remove_file(linked).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_checksum_comes_from_the_apps_own_plist() {
        let sum = "ab".repeat(32);
        let plist = format!(
            "<dict>\n\t<key>CFBundleVersion</key><string>20</string>\n\t<key>{PLIST_KEY}</key>\n\t<string>{}</string>\n</dict>",
            sum.to_uppercase()
        );
        assert_eq!(plist_string(&plist, PLIST_KEY), Some(sum));
        assert_eq!(plist_string(&plist, "CFBundleVersion"), None);
        assert_eq!(plist_string("<dict></dict>", PLIST_KEY), None);
        let short = format!("<key>{PLIST_KEY}</key><string>abc</string>");
        assert_eq!(plist_string(&short, PLIST_KEY), None);
    }

    fn run(program: &str, args: &[&str]) {
        let ok = std::process::Command::new(program)
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(ok, "{program} {args:?}");
    }

    /// An ad-hoc signed bundle like build.sh makes, from copies of system
    /// tools: the helper signed as nested code, its digest in Info.plist,
    /// then the app.
    fn signed_bundle(root: &Path) -> (PathBuf, PathBuf) {
        let app = root.join("wx2gpt.app");
        let contents = app.join("Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        fs::create_dir_all(contents.join("Helpers")).unwrap();
        let exe = contents.join("MacOS/wx2gpt");
        let helper = contents.join("Helpers/tunnel-client");
        fs::copy("/usr/bin/true", &exe).unwrap();
        fs::copy("/bin/echo", &helper).unwrap();
        for f in [&exe, &helper] {
            fs::set_permissions(f, fs::Permissions::from_mode(0o755)).unwrap();
        }
        run(
            "/usr/bin/codesign",
            &[
                "--force",
                "--sign",
                "-",
                "--identifier",
                "org.wx2gpt.desktop.tunnel-client",
                helper.to_str().unwrap(),
            ],
        );
        let sum = hex(&Sha256::digest(fs::read(&helper).unwrap()));
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\"><dict>\n<key>CFBundleIdentifier</key><string>org.wx2gpt.desktop</string>\n\
             <key>CFBundleExecutable</key><string>wx2gpt</string>\n<key>CFBundlePackageType</key><string>APPL</string>\n\
             <key>{PLIST_KEY}</key>\n<string>{sum}</string>\n</dict></plist>\n"
        );
        fs::write(contents.join("Info.plist"), plist).unwrap();
        run(
            "/usr/bin/codesign",
            &["--force", "--sign", "-", app.to_str().unwrap()],
        );
        (
            fs::canonicalize(&app).unwrap(),
            fs::canonicalize(&exe).unwrap(),
        )
    }

    #[test]
    fn a_signed_bundle_is_accepted_and_any_change_is_not() {
        let root = scratch("bundle");
        let (app, exe) = signed_bundle(&root);
        let helper = from_app(&app, &exe, 7).unwrap();
        assert!(helper.path.ends_with("Contents/Helpers/tunnel-client"));
        assert!(helper
            .mcp_command
            .ends_with("/Contents/MacOS/wx2gpt dot-events --exit-with-app 7"));
        // The helper replaced, even with a matching digest edited in: the
        // seal no longer holds.
        let plist = app.join("Contents/Info.plist");
        let original = fs::read_to_string(&plist).unwrap();
        fs::write(
            &plist,
            original.replace("<dict>", "<dict>\n<key>X</key><string>y</string>"),
        )
        .unwrap();
        assert_eq!(from_app(&app, &exe, 7).unwrap_err(), HelperError::Changed);
        fs::write(&plist, &original).unwrap();
        assert!(from_app(&app, &exe, 7).is_ok());
        let path = app.join("Contents/Helpers/tunnel-client");
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend_from_slice(b"tampered");
        fs::write(&path, bytes).unwrap();
        assert_eq!(from_app(&app, &exe, 7).unwrap_err(), HelperError::Changed);
        fs::remove_file(&path).unwrap();
        assert_eq!(from_app(&app, &exe, 7).unwrap_err(), HelperError::Missing);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_test_build_is_not_a_bundled_helper() {
        // The test binary is not inside an app: nothing to start.
        assert_eq!(bundled().unwrap_err(), HelperError::Missing);
    }

    #[test]
    fn the_events_command_is_this_apps_plain_path() {
        assert_eq!(
            mcp_command(
                Path::new("/Applications/wx2gpt.app/Contents/MacOS/wx2gpt"),
                42
            )
            .unwrap(),
            "/Applications/wx2gpt.app/Contents/MacOS/wx2gpt dot-events --exit-with-app 42"
        );
        for bad in [
            "/Applications/wx2gpt 2.app/Contents/MacOS/wx2gpt",
            "relative/wx2gpt",
            "/Applications/a,b.app/Contents/MacOS/wx2gpt",
            "/Applications/x=y/wx2gpt",
            "/Applications/../tmp/wx2gpt",
        ] {
            assert_eq!(
                mcp_command(Path::new(bad), 1),
                Err(HelperError::AppLocation),
                "{bad}"
            );
        }
    }
}
