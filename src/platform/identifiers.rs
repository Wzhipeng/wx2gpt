const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

pub fn random<const N: usize>() -> Result<[u8; N], &'static str> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|_| "random source unavailable")?;
    Ok(buf)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn uuid_v4() -> Result<String, &'static str> {
    let mut b = random::<16>()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(&b);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    ))
}

/// Lowercase 8-4-4-4-12 hex form.
pub fn canonical_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        })
}

/// Short human-typable turn code (6 chars, unbiased over a 32-symbol alphabet).
pub fn turn_code() -> Result<String, &'static str> {
    Ok(random::<6>()?
        .iter()
        .map(|b| CODE_ALPHABET[(b % 32) as usize] as char)
        .collect())
}

/// A turn code with at least one digit, for codes typed back on the phone:
/// it never reads as an ordinary word, whatever the letter case. Drawn
/// again until it has one (about 1 in 6 draws has none).
pub fn approval_code() -> Result<String, &'static str> {
    for _ in 0..64 {
        let code = turn_code()?;
        if has_digit(&code) {
            return Ok(code);
        }
    }
    Err("could not make a code")
}

fn has_digit(code: &str) -> bool {
    code.bytes().any(|b| b.is_ascii_digit())
}

/// Length-checked comparison without early exit on content.
pub fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_codes() {
        let id = uuid_v4().unwrap();
        assert!(canonical_uuid(&id));
        assert_eq!(&id[14..15], "4");
        assert!(!canonical_uuid("11111111-1111-4111-8111-11111111111A"));
        assert!(!canonical_uuid(""));
        let code = turn_code().unwrap();
        assert_eq!(code.len(), 6);
        assert!(code.bytes().all(|b| CODE_ALPHABET.contains(&b)));
        assert!(ct_eq("ABC", "ABC") && !ct_eq("ABC", "ABD") && !ct_eq("AB", "ABC"));
    }

    #[test]
    fn approval_codes_always_hold_a_digit() {
        for _ in 0..2000 {
            let code = approval_code().unwrap();
            assert_eq!(code.len(), 6);
            assert!(code.bytes().all(|b| CODE_ALPHABET.contains(&b)));
            assert!(has_digit(&code), "{code}");
        }
    }
}
