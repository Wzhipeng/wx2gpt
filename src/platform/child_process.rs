use std::process::Command;

const SAFE_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// Only these variables reach the child; credentials elsewhere in the
/// environment are not inherited.
const ENV_ALLOWLIST: [&str; 9] = [
    "HOME",
    "USER",
    "LOGNAME",
    "CODEX_HOME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "__CF_USER_TEXT_ENCODING",
];

/// Replaces a child's environment with the allowlist plus a system PATH.
pub fn minimal_env(cmd: &mut Command) {
    cmd.env_clear().env("PATH", SAFE_PATH);
    for key in ENV_ALLOWLIST {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
}
