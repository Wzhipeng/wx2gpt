//! Extra refusal rules for notification text, on top of the reply redactor
//! (`redaction::high_risk` / `needs_masking`). A monitor's raw alert goes
//! to a phone with no human in between, so these are stricter than replies:
//! credential prose in English and Chinese, verification codes however
//! they are spaced or quoted, `NAME_PASS=…` style assignments, and network
//! addresses. Best effort: they lower the risk of a leak, they cannot rule
//! it out. Benign status text ("备份失败，重试 3 次", "p95 850ms") passes.

/// Words that name a credential in English prose.
const SECRET_WORDS: [&str; 16] = [
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "pwd",
    "secret",
    "token",
    "api key",
    "apikey",
    "access key",
    "private key",
    "credential",
    "credentials",
    "cookie",
    "session id",
    "pin",
];

/// Chinese credential words, Simplified and Traditional. Only followed by
/// a value do they refuse, so "密码错误" or "密码已重置" stay readable.
const SECRET_WORDS_ZH: [&str; 27] = [
    "密码",
    "密碼",
    "密钥",
    "密鑰",
    "秘钥",
    "秘鑰",
    "金鑰",
    "令牌",
    "權杖",
    "口令",
    "私钥",
    "私鑰",
    "凭证",
    "憑證",
    "凭据",
    "憑據",
    "授权码",
    "授權碼",
    "验证码",
    "驗證碼",
    "校验码",
    "校驗碼",
    "动态码",
    "動態碼",
    "安全码",
    "安全碼",
    "确认码",
];

/// Phrases that introduce a one-time code. Four digits soon after refuse,
/// whatever separates or quotes them.
const CODE_WORDS: [&str; 25] = [
    "verification code",
    "security code",
    "login code",
    "sign-in code",
    "auth code",
    "authentication code",
    "access code",
    "confirmation code",
    "one-time code",
    "one time code",
    "otp",
    "2fa",
    "sms code",
    "your code",
    "code is",
    "pin",
    "验证码",
    "驗證碼",
    "校验码",
    "校驗碼",
    "动态码",
    "動態碼",
    "确认码",
    "確認碼",
    "安全码",
];

/// What may follow a credential word without being a value.
const STATES: [&str; 32] = [
    "reset",
    "resets",
    "expired",
    "expires",
    "expiring",
    "changed",
    "change",
    "updated",
    "update",
    "rotated",
    "rotation",
    "required",
    "incorrect",
    "wrong",
    "invalid",
    "missing",
    "rejected",
    "refresh",
    "refreshed",
    "locked",
    "weak",
    "failed",
    "failure",
    "error",
    "errors",
    "attempts",
    "not",
    "ok",
    "set",
    "unchanged",
    "policy",
    "check",
];

/// Identifier parts that name a credential, as in `DB_PASS` or `api.key`.
const SECRET_PARTS: [&str; 17] = [
    "pass",
    "passwd",
    "password",
    "pwd",
    "secret",
    "token",
    "key",
    "apikey",
    "credential",
    "credentials",
    "auth",
    "cookie",
    "session",
    "sig",
    "signature",
    "otp",
    "pin",
];

/// Host name endings that only exist on private networks.
const PRIVATE_SUFFIXES: [&str; 8] = [
    ".local",
    ".lan",
    ".internal",
    ".intranet",
    ".corp",
    ".home",
    ".localdomain",
    ".invalid",
];

/// True if notification text must be refused under the extra rules. Line
/// breaks count as spaces, so a code or value moved to the next line is
/// still seen.
pub fn risky(text: &str) -> bool {
    let text = normalize(text).replace('\n', " ");
    secret_prose(&text)
        || secret_prose_zh(&text)
        || one_time_code(&text)
        || secret_assignment(&text)
        || address(&text)
}

/// Lower case, ASCII forms of full-width characters, straight quotes for
/// curly and corner quotes, plain spaces.
fn normalize(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' | '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' => ' ',
            '“' | '”' | '„' | '«' | '»' | '「' | '」' | '『' | '』' | '"' => '"',
            '‘' | '’' | '‚' | '`' => '\'',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-')
}

/// Byte offsets where `word` starts as a whole word in `line`.
fn word_hits<'a>(line: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    line.match_indices(word).filter_map(move |(i, _)| {
        let before = line[..i].chars().next_back();
        let after = line[i + word.len()..].chars().next();
        let ascii = word.is_ascii();
        let edge = |c: Option<char>| !ascii || c.is_none_or(|c| !word_char(c));
        (edge(before) && edge(after)).then_some(i)
    })
}

/// A word that looks like a secret value rather than prose.
fn value_like(word: &str) -> bool {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric());
    let n = w.chars().count();
    let digits = w.chars().filter(char::is_ascii_digit).count();
    let letters = w.chars().filter(char::is_ascii_alphabetic).count();
    let symbols = w.chars().filter(|c| c.is_ascii_punctuation()).count();
    n >= 4 && ((digits > 0 && letters > 0) || digits == n || (symbols > 0 && n >= 6))
}

/// "the password is hunter2", "password: x", "token abcd1234", "PIN 4711".
fn secret_prose(line: &str) -> bool {
    SECRET_WORDS.iter().any(|key| {
        word_hits(line, key).any(|i| {
            let rest = &line[i + key.len()..];
            let assigned = rest.trim_start_matches([' ', '"', '\'', '*']);
            // Any assigned value counts, as in `password: x` or JSON.
            if let Some(value) = assigned
                .strip_prefix([':', '='])
                .or_else(|| assigned.strip_prefix("->"))
            {
                return assigned_value(value);
            }
            let mut copula = false;
            for w in rest.split_whitespace().take(6) {
                let bare = w.trim_matches(|c: char| !c.is_alphanumeric());
                if value_like(w) {
                    return true;
                }
                if matches!(bare, "is" | "was" | "to" | "be" | "are") {
                    copula = true;
                    continue;
                }
                if copula {
                    return !bare.is_empty() && !STATES.contains(&bare) && bare != "the";
                }
                if STATES.contains(&bare) {
                    return false;
                }
            }
            false
        })
    })
}

/// "密码是 abc123", "{\"密码\": \"仅供测试\"}", "口令为“Pa55word”".
fn secret_prose_zh(line: &str) -> bool {
    SECRET_WORDS_ZH.iter().any(|key| {
        line.match_indices(key).any(|(i, _)| {
            let rest = line[i + key.len()..].trim_start_matches([' ', '"', '\'', '*']);
            // Assigned, as in JSON or "密码：…": any value at all.
            if let Some(value) = rest.strip_prefix([':', '=']) {
                return assigned_value(value);
            }
            // Prose, as in "密码是 abc123": an ASCII value.
            let mut rest = rest;
            while let Some(after) = [
                "是", "为", "為", "设为", "設為", "改为", "改為", "变成", "變成",
            ]
            .iter()
            .find_map(|c| rest.strip_prefix(c))
            {
                rest = after.trim_start_matches([' ', '"', '\'', ':']);
            }
            let value: String = rest
                .chars()
                .take_while(|c| c.is_ascii_graphic() && !matches!(c, ',' | ';' | '"' | '\''))
                .collect();
            value.chars().filter(char::is_ascii_alphanumeric).count() >= 4
        })
    })
}

/// Whether an assignment carries a value: anything but an empty string,
/// `null` or the end of the text.
fn assigned_value(value: &str) -> bool {
    let v = value.trim_start_matches([' ', '"', '\'']);
    let token: String = v
        .chars()
        .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | ',' | '}'))
        .collect();
    !v.is_empty() && !v.starts_with([',', '}']) && token != "null"
}

/// "Your code is 123456", "验证码 1 2 3 4", "code is “12-34-56”".
fn one_time_code(line: &str) -> bool {
    CODE_WORDS.iter().any(|key| {
        let hits: Vec<usize> = if key.is_ascii() {
            word_hits(line, key).collect()
        } else {
            line.match_indices(key).map(|(i, _)| i).collect()
        };
        hits.into_iter().any(|i| {
            let window: String = line[i + key.len()..].chars().take(40).collect();
            digit_run(&window) >= 4
        })
    })
}

/// The most digits in one run that only spaces, quotes or punctuation
/// separate, as in "12 34 56" or "1-2-3-4".
fn digit_run(text: &str) -> usize {
    let mut best = 0;
    let mut run = 0;
    for c in text.chars() {
        if c.is_ascii_digit() {
            run += 1;
            best = best.max(run);
        } else if c.is_alphabetic() {
            run = 0;
        }
    }
    best
}

/// `DB_PASS=hunter2`, `"api.key": "x"`, `sessionToken: abc`.
fn secret_assignment(line: &str) -> bool {
    line.char_indices()
        .filter(|(_, c)| matches!(c, '=' | ':'))
        .any(|(i, _)| {
            let before = line[..i].trim_end_matches([' ', '"', '\'']);
            let name: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let value = line[i + 1..].trim_start_matches([' ', '"', '\'']);
            !name.is_empty()
                && secret_name(&name)
                && value.chars().next().is_some_and(|c| !c.is_whitespace())
        })
}

fn secret_name(name: &str) -> bool {
    name.split(['_', '.', '-'])
        .any(|part| SECRET_PARTS.contains(&part))
        || [
            "password", "passwd", "secret", "token", "apikey", "pass", "pwd",
        ]
        .iter()
        .any(|end| name.ends_with(end) && name.len() > end.len())
}

/// IPv4 or IPv6 addresses, `host:port`, `host/path`, `localhost` and
/// private host names.
fn address(line: &str) -> bool {
    line.split(|c: char| c.is_whitespace() || "\"'()[]{}<>,;，。、；（）".contains(c))
        .map(|w| w.trim_end_matches(['.', '!', '?']))
        .filter(|w| !w.is_empty())
        .any(|w| {
            ipv4(w)
                || ipv6(w)
                || w.starts_with("localhost")
                || host_with_more(w)
                || PRIVATE_SUFFIXES.iter().any(|s| host(w).ends_with(s))
        })
}

fn ipv4(word: &str) -> bool {
    word.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|part| {
            let octets: Vec<&str> = part.split('.').collect();
            octets.len() == 4
                && octets
                    .iter()
                    .all(|o| (1..=3).contains(&o.len()) && o.parse::<u16>().is_ok_and(|n| n < 256))
        })
}

fn ipv6(word: &str) -> bool {
    let w = word.split('%').next().unwrap_or_default();
    let colons = w.matches(':').count();
    colons >= 2
        && w.chars()
            .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
        && (w.contains("::") || w.chars().any(|c| c.is_ascii_alphabetic()) || colons >= 5)
}

/// The part of a word before any `/` or `:`.
fn host(word: &str) -> &str {
    word.split(['/', ':']).next().unwrap_or_default()
}

/// A dotted host name followed by a path or a port, as in
/// `example.invalid/path` or `db.example:5432`.
fn host_with_more(word: &str) -> bool {
    let h = host(word);
    let more = &word[h.len()..];
    let labels: Vec<&str> = h.split('.').collect();
    let named = labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty())
        && labels
            .last()
            .is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()));
    let port = more
        .strip_prefix(':')
        .is_some_and(|p| p.chars().next().is_some_and(|c| c.is_ascii_digit()));
    named && (more.starts_with('/') || port)
}
