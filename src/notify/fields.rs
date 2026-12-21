//! `wx2gpt notify --stdin --fields`: a strict template for monitors that
//! want nothing free-form to reach the phone. Stdin holds only these
//! `name=value` lines, each at most once:
//!
//! ```text
//! service=payments      required; a short plain label (as for --source)
//! severity=error        required; info, warning, error or critical
//! code=E5003            optional; 1-16 of A-Z 0-9 _ -, at most 3 digits alone
//! count=12              optional; a whole number up to 1000000
//! ```
//!
//! Anything else is refused. The result, e.g. `payments: error E5003 ×12`,
//! still goes through the normal checks.

use super::message::{source_ok, Reject};

const SEVERITIES: [&str; 4] = ["info", "warning", "error", "critical"];
const MAX_CODE: usize = 16;
const MAX_COUNT: u32 = 1_000_000;

#[derive(Default)]
struct Fields<'a> {
    service: Option<&'a str>,
    severity: Option<&'a str>,
    code: Option<&'a str>,
    count: Option<u32>,
}

/// The one-line text for well-formed fields.
pub fn compose(raw: &[u8]) -> Result<String, Reject> {
    let text = std::str::from_utf8(raw).map_err(|_| Reject::Encoding)?;
    let mut f = Fields::default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (name, value) = line.split_once('=').ok_or(Reject::Fields)?;
        let slot_taken = match name {
            "service" if source_ok(value) => f.service.replace(value).is_some(),
            "severity" if SEVERITIES.contains(&value) => f.severity.replace(value).is_some(),
            "code" if code_ok(value) => f.code.replace(value).is_some(),
            "count" => {
                let n = count(value).ok_or(Reject::Fields)?;
                f.count.replace(n).is_some()
            }
            _ => return Err(Reject::Fields),
        };
        if slot_taken {
            return Err(Reject::Fields);
        }
    }
    let (Some(service), Some(severity)) = (f.service, f.severity) else {
        return Err(Reject::Fields);
    };
    let mut out = format!("{service}: {severity}");
    if let Some(code) = f.code {
        out.push(' ');
        out.push_str(code);
    }
    if let Some(n) = f.count {
        out.push_str(&format!(" ×{n}"));
    }
    Ok(out)
}

/// A short error code such as `E5003`, `DISK_FULL` or `503`. Longer runs
/// of digits alone could be a one-time code, so they are refused.
fn code_ok(code: &str) -> bool {
    (1..=MAX_CODE).contains(&code.len())
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
        && (code.len() <= 3 || !code.chars().all(|c| c.is_ascii_digit()))
}

fn count(value: &str) -> Option<u32> {
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_digit()) || value.len() > 7 {
        return None;
    }
    value.parse().ok().filter(|n| *n <= MAX_COUNT)
}
