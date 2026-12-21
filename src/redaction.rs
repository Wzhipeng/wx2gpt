//! Best-effort reply sanitizing: strips control characters, redacts likely
//! secrets, local paths and UUIDs, and caps length on character boundaries.

use std::borrow::Cow;

pub const MAX_REPLY_CHARS: usize = 1500;

const SECRET_PREFIXES: [&str; 17] = [
    "sk-",
    "sk_",
    "pk_live_",
    "rk_live_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "AKIA",
    "ASIA",
    "AIza",
    "-----BEGIN",
];
const SECRET_KEYS: [&str; 16] = [
    "token",
    "secret",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "authorization",
    "bearer",
    "private_key",
    "private-key",
    "api-key",
    "cookie",
    "privatekey",
    "api key",
    "access key",
    "access_key_id",
];
const EDGE_PUNCT: &[char] = &[
    '"', '\'', '`', '(', ')', '[', ']', '<', '>', '{', '}', ',', ';', '.', ':', '!', '?', '*',
];

fn is_invisible(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

fn is_path(core: &str) -> bool {
    core.starts_with("~/")
        || core.contains("file://")
        || core.contains("/Users/")
        || core.contains("/home/")
        || core.contains("/private/")
        || core.contains(":\\")
        || (core.starts_with('/') && core[1..].contains('/'))
}

fn secret_key(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    SECRET_KEYS.iter().any(|k| lower.contains(k))
}

fn is_secret(core: &str) -> bool {
    if SECRET_PREFIXES.iter().any(|p| core.starts_with(p))
        || (core.starts_with("eyJ") && core.contains('.'))
    {
        return true;
    }
    if let Some((k, v)) = core.split_once(['=', ':']) {
        if !v.is_empty() && secret_key(k) {
            return true;
        }
    }
    core.len() >= 32
        && core
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=_-.".contains(&b))
        && core.bytes().any(|b| b.is_ascii_digit())
        && core.bytes().any(|b| b.is_ascii_alphabetic())
}

fn contains_uuid(core: &str) -> bool {
    let b = core.as_bytes();
    b.len() >= 36
        && b.windows(36).any(|w| {
            w.iter().enumerate().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => *c == b'-',
                _ => c.is_ascii_hexdigit(),
            })
        })
}

fn redact(token: &str) -> Cow<'_, str> {
    let core = token.trim_matches(EDGE_PUNCT);
    if core.is_empty() {
        Cow::Borrowed(token)
    } else if is_path(core) {
        Cow::Borrowed("[path]")
    } else if contains_uuid(core) {
        Cow::Borrowed("[id]")
    } else if is_secret(core) {
        Cow::Borrowed("[secret]")
    } else {
        Cow::Borrowed(token)
    }
}

/// Chinese punctuation that ends a path or a value written inside a sentence.
fn is_cjk_punct(c: char) -> bool {
    matches!(
        c,
        '，' | '。'
            | '；'
            | '：'
            | '！'
            | '？'
            | '、'
            | '（'
            | '）'
            | '「'
            | '」'
            | '『'
            | '』'
            | '【'
            | '】'
            | '《'
            | '》'
            | '“'
            | '”'
            | '‘'
            | '’'
    )
}

/// Full-width letters, digits and symbols read as their ASCII forms.
fn narrow(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// Masks each ASCII run of a word separately, so a path or key written
/// straight after Chinese text ("日志见/tmp/x/a.png，") is still found. A
/// path takes the rest of the word up to Chinese punctuation, so folder
/// and file names in Chinese ("/Users/测试用户/报告.pdf") go with it.
fn mask_word(word: &str) -> Cow<'_, str> {
    if word.is_ascii() {
        return redact(word);
    }
    let mut out = String::with_capacity(word.len());
    let mut changed = false;
    let mut rest = word;
    while let Some(first) = rest.chars().next() {
        let ascii = first.is_ascii();
        let end = rest
            .find(|c: char| c.is_ascii() != ascii)
            .unwrap_or(rest.len());
        let (run, after) = rest.split_at(end);
        rest = after;
        if !ascii {
            out.push_str(run);
        } else if is_path(run.trim_matches(EDGE_PUNCT)) {
            out.push_str("[path]");
            changed = true;
            rest = &rest[rest.find(is_cjk_punct).unwrap_or(rest.len())..];
        } else {
            let masked = redact(run);
            changed |= masked != run;
            out.push_str(&masked);
        }
    }
    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(word)
    }
}

/// A Chinese credential label's value: everything up to the next space or
/// separator. It is a credential if it has at least four ASCII or
/// full-width letters, digits or symbols ("示例Test23456", "１２３４５６");
/// words alone ("已重置") are a status, not a value.
fn credential_value(value: &str) -> bool {
    value
        .chars()
        .map(narrow)
        .take_while(|c| {
            !c.is_whitespace() && !is_cjk_punct(*c) && !matches!(c, ',' | ';' | '"' | '\'')
        })
        .filter(char::is_ascii_graphic)
        .count()
        >= 4
}

pub const WITHHELD: &str = "[reply withheld: it may contain a credential]";
/// Chinese credential labels. Only an assigned value with letters or
/// digits counts, so "密码：已重置" or "密码错误" stay readable.
const SECRET_KEYS_ZH: [&str; 8] = [
    "密码",
    "密钥",
    "令牌",
    "验证码",
    "口令",
    "私钥",
    "授权码",
    "秘钥",
];
/// Addresses that are themselves credentials.
const SECRET_URLS: [&str; 6] = [
    "hooks.slack.com/",
    "/api/webhooks/",
    "x-amz-signature=",
    "x-amz-credential=",
    "/cgi-bin/webhook/",
    "open.feishu.cn/open-apis/bot/",
];
const QUERY_KEYS: [&str; 14] = [
    "token=",
    "api_key=",
    "apikey=",
    "secret=",
    "password=",
    "passwd=",
    "auth=",
    "signature=",
    "?sig=",
    "&sig=",
    "?key=",
    "&key=",
    "?code=",
    "&code=",
];

/// Credential-shaped content anywhere in the body. Such bodies are withheld
/// entirely instead of being partially redacted.
pub fn high_risk(text: &str) -> bool {
    let lower = text.to_lowercase();
    if lower.contains("-----begin")
        || QUERY_KEYS.iter().any(|k| lower.contains(k))
        || SECRET_URLS.iter().any(|k| lower.contains(k))
    {
        return true;
    }
    // "密码：CASE77777", "令牌 = abcd1234", "验证码：１２３４５６": a Chinese
    // label, an assignment and a value (see `credential_value`).
    for key in SECRET_KEYS_ZH {
        for (i, _) in text.match_indices(key) {
            let rest = text[i + key.len()..]
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '`'));
            let Some(after) = rest.strip_prefix([':', '=', '\u{ff1a}', '\u{ff1d}']) else {
                continue;
            };
            let value = after
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`'));
            if credential_value(value) {
                return true;
            }
        }
    }
    // Credentials can appear in URL user info, including non-HTTP connection strings.
    if lower.split_whitespace().any(|word| {
        word.split("://").skip(1).any(|part| {
            let authority = part.split(['/', '?', '#']).next().unwrap_or_default();
            authority.contains('@')
        })
    }) {
        return true;
    }
    // Do not require digits or punctuation in bearer credentials.
    for (i, _) in lower.match_indices("bearer") {
        if lower[..i].ends_with(|c: char| c.is_ascii_alphanumeric()) {
            continue;
        }
        let rest = &lower[i + "bearer".len()..];
        if rest.starts_with(char::is_whitespace) {
            if let Some(word) = rest.split_whitespace().next() {
                if word.trim_matches(EDGE_PUNCT).trim_end_matches('?') != "token" {
                    return true;
                }
            }
        }
    }
    // "key = value" / "key: value" / full-width colon, with optional spaces or quotes.
    for key in SECRET_KEYS {
        for (i, _) in lower.match_indices(key) {
            let rest = lower[i + key.len()..].trim_start_matches(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '*' | '`' | '_')
            });
            if let Some(after) =
                rest.strip_prefix(|c: char| c == '=' || c == ':' || c == '\u{ff1a}')
            {
                let value = after
                    .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\''));
                if value.chars().next().is_some_and(|c| !c.is_whitespace()) {
                    return true;
                }
            }
        }
    }
    // Known key prefixes embedded anywhere, including after non-ASCII text.
    for p in SECRET_PREFIXES {
        for (i, _) in text.match_indices(p) {
            let boundary = text[..i]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            let run = text[i + p.len()..]
                .chars()
                .take(4)
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .count();
            if boundary && run >= 4 {
                return true;
            }
        }
    }
    false
}

/// Credentials in source code or a patch, which is refused rather than
/// redacted (a redacted patch is useless). Unlike [`high_risk`], a key name
/// alone is ordinary code (`token: String`, `password = input()`); only a
/// private key, a credential URL, URL user info, a bearer value, a known
/// key prefix, or a literal value assigned to a secret-looking name counts.
pub fn secret_in_code(text: &str) -> bool {
    let lower = text.to_lowercase();
    if lower.contains("-----begin")
        || SECRET_URLS.iter().any(|k| lower.contains(k))
        || has_userinfo_url(&lower)
        || has_bearer_value(&lower)
        || has_secret_prefix(text)
        || has_secret_query(&lower)
    {
        return true;
    }
    lower.lines().any(|line| {
        // A diff line's marker is not part of the code.
        let code = line
            .strip_prefix(['+', '-', ' '])
            .unwrap_or(line)
            .trim_start();
        SECRET_KEYS.iter().any(|key| {
            code.match_indices(key)
                .any(|(i, _)| assigned_literal(code, i, key.len()))
        })
    })
}

/// Whether the secret-looking name at `code[i..i + len]` is assigned a
/// literal credential. The name must be a whole word or joined by `_`/`-`
/// (`DB_PASSWORD`, `api_key_prod`), so `tokenizer` or `detokenize` never
/// count.
fn assigned_literal(code: &str, i: usize, len: usize) -> bool {
    if code[..i].ends_with(|c: char| c.is_ascii_alphanumeric()) {
        return false;
    }
    let mut rest = &code[i + len..];
    while let Some(tail) = rest.strip_prefix(['_', '-']) {
        rest = tail.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    }
    if rest.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return false;
    }
    let rest = rest.trim_start_matches(['"', '\'', ' ', '\t']);
    let Some((op, mut after)) = rest
        .strip_prefix('=')
        .map(|a| ('=', a))
        .or_else(|| rest.strip_prefix(':').map(|a| (':', a)))
    else {
        return false;
    };
    // A typed assignment, `apiKey: string = "..."`: the value follows `=`.
    if op == ':' {
        if let Some((ty, value)) = after.split_once('=') {
            let is_type = !ty.trim().is_empty()
                && ty
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || " \t_<>[]?&,:'".contains(c));
            if is_type && !value.starts_with(['=', '>']) {
                after = value;
            }
        }
    }
    let after = after.trim_start_matches([' ', '\t', '=']);
    if let Some(quoted) = after.strip_prefix(['"', '\'', '`']) {
        // A literal: "hunter22", 'a phrase 001', `合成值001`.
        let value: String = quoted
            .chars()
            .take_while(|c| !matches!(c, '"' | '\'' | '`'))
            .collect();
        return quoted_secret(&value);
    }
    let value: String = after
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '#')
        .collect();
    // Unquoted: `DB_PASSWORD=any-value` or `export DB_PASSWORD=…` at the
    // start of an env or shell line (any plain word), `password: s3cret99`
    // in YAML or a header such as `Cookie: sid=abc123` (letters and
    // digits). A type or an expression (`token: String,`,
    // `token = get()`, `password = input()`) never matches.
    let plain = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '+' | '='));
    let mixed =
        value.chars().any(|c| c.is_ascii_digit()) && value.chars().any(|c| c.is_ascii_alphabetic());
    let head = code[..i].strip_prefix("export ").unwrap_or(&code[..i]);
    let line_start = head.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let env_line = op == '=' && line_start && !after.starts_with(' ');
    plain && (env_line || (op == ':' && mixed)) && literal_secret(&value)
}

/// A quoted value assigned to a secret-looking name: at least 6
/// characters with a digit, or at least 12 of any kind (spaces and
/// non-ASCII included), and not a placeholder.
fn quoted_secret(value: &str) -> bool {
    let v = value.trim();
    let n = v.chars().count();
    let placeholder = v.starts_with(['$', '<', '{', '%'])
        || matches!(
            v.to_ascii_lowercase().as_str(),
            "changeme" | "password" | "example" | "placeholder" | "redacted" | "xxxxxx"
        )
        || v.chars().all(|c| c == 'x' || c == '*' || c == '.');
    !placeholder && ((n >= 6 && v.chars().any(|c| c.is_ascii_digit())) || n >= 12)
}

/// A credential in a URL query: `?access_token=…`, `&api_key=…`.
fn has_secret_query(lower: &str) -> bool {
    const KEYS: [&str; 10] = [
        "access_token=",
        "token=",
        "api_key=",
        "apikey=",
        "secret=",
        "password=",
        "sig=",
        "signature=",
        "key=",
        "auth=",
    ];
    KEYS.iter().any(|k| {
        lower.match_indices(k).any(|(i, _)| {
            lower[..i].ends_with(['?', '&'])
                && lower[i + k.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '%'))
                    .count()
                    >= 6
        })
    })
}

/// A personal absolute path, such as `/Users/name/…` or `/home/name/…`,
/// which exported text must not carry.
pub fn personal_path(text: &str) -> bool {
    ["/Users/", "/home/", "C:\\Users\\"].iter().any(|p| {
        text.match_indices(p).any(|(i, _)| {
            text[i + p.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
        })
    })
}

/// A literal that looks like a credential: at least 6 visible characters
/// with no spaces, not a placeholder such as `changeme` or `${TOKEN}`.
fn literal_secret(value: &str) -> bool {
    let v = value.trim();
    v.chars().count() >= 6
        && v.chars().all(|c| c.is_ascii_graphic())
        && !v.starts_with(['$', '<', '{', '%'])
        && !matches!(
            v.to_ascii_lowercase().as_str(),
            "changeme" | "password" | "example" | "placeholder" | "redacted" | "xxxxxx"
        )
        && !v.chars().all(|c| c == 'x' || c == '*' || c == '.')
}

fn has_userinfo_url(lower: &str) -> bool {
    lower.split_whitespace().any(|word| {
        word.split("://").skip(1).any(|part| {
            let authority = part.split(['/', '?', '#']).next().unwrap_or_default();
            authority.contains('@')
        })
    })
}

fn has_bearer_value(lower: &str) -> bool {
    lower.match_indices("bearer ").any(|(i, _)| {
        !lower[..i].ends_with(|c: char| c.is_ascii_alphanumeric())
            && lower[i + 7..].split_whitespace().next().is_some_and(|w| {
                let w = w.trim_matches(EDGE_PUNCT);
                w.len() >= 8 && w != "token" && !w.starts_with(['$', '{', '<'])
            })
    })
}

fn has_secret_prefix(text: &str) -> bool {
    SECRET_PREFIXES.iter().any(|p| {
        text.match_indices(p).any(|(i, _)| {
            let boundary = text[..i]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            let run = text[i + p.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .count();
            boundary && run >= 8
        })
    })
}

/// True if `reply` would mask any word as a path, ID or secret.
pub fn needs_masking(text: &str) -> bool {
    text.split_whitespace().any(|word| mask_word(word) != word)
}

/// Sanitizes any text before it is sent to WeChat.
pub fn reply(text: &str) -> String {
    screened(text).map_or_else(|| WITHHELD.to_owned(), |s| cap(&s))
}

/// Removes invisible characters and masks paths, IDs and secrets, without
/// shortening. `None` if the text looks like it carries a credential and
/// must be withheld as a whole.
pub fn screened(text: &str) -> Option<String> {
    let cleaned: String = text.chars().filter(|c| !is_invisible(*c)).collect();
    if high_risk(&cleaned) {
        return None;
    }
    let mut out = String::with_capacity(cleaned.len());
    for piece in cleaned.split_inclusive(char::is_whitespace) {
        let token = piece.trim_end_matches(char::is_whitespace);
        out.push_str(&mask_word(token));
        out.push_str(&piece[token.len()..]);
    }
    Some(out)
}

/// Truncates to `max` characters (never splits a code point).
fn cap(s: &str) -> String {
    const MARKER: &str = "\n...[truncated]";
    let max = MAX_REPLY_CHARS;
    match s.char_indices().nth(max) {
        None => s.to_owned(),
        Some(_) => {
            let prefix: String = s.chars().take(max - MARKER.len()).collect();
            format!("{prefix}{MARKER}")
        }
    }
}

/// A short phone label (title or project name). The full raw text is
/// checked for credentials before anything is cut, then control and bidi
/// characters are removed and paths, IDs and secrets are masked.
pub fn display_label(raw: &str, max: usize) -> Option<String> {
    if high_risk(raw) {
        return None;
    }
    let one_line: String = raw
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !is_invisible(*c))
        .collect();
    let masked: Vec<String> = one_line
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(|w| redact(w).into_owned())
        .collect();
    let joined = masked.join(" ");
    if joined.is_empty() || high_risk(&joined) {
        return None;
    }
    Some(match joined.char_indices().nth(max) {
        None => joined,
        Some((i, _)) => format!("{}…", &joined[..i]),
    })
}

/// True if a phone-supplied label would pass through unchanged.
pub fn label_is_clean(text: &str) -> bool {
    display_label(text, usize::MAX).as_deref() == Some(text)
}

/// Single-line, control-free text for the operator terminal.
pub fn terminal_safe(s: &str, max: usize) -> String {
    let one_line: String = s
        .chars()
        .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
        .filter(|c| !is_invisible(*c))
        .collect();
    match one_line.char_indices().nth(max) {
        None => one_line,
        Some((i, _)) => format!("{}...", &one_line[..i]),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn code_keeps_secret_names_but_refuses_secret_values() {
        for ok in [
            "+    token: String,\n+    let password = input();\n",
            "+const MAX_TOKENS: usize = 4096;\n",
            "+let api_key = std::env::var(\"API_KEY\")?;\n",
            "+password: ${DB_PASSWORD}\n+secret = \"changeme\"\n",
            "+// Authorization: Bearer <token>\n",
            "+fn sk_live() {}\n+let task = \"sk-\";\n",
            "@@ -1 +1 @@\n-before\n+after\n",
            "+tokenizer = \"bert-base-uncased\"\n+    secret_count: u32,\n",
            "+token = get_token(\"web\")\n",
            "+password=input()\n+TOKEN=$API_TOKEN\n",
        ] {
            assert!(!secret_in_code(ok), "{ok}");
        }
        for bad in [
            "+password = \"hunter22\"\n",
            "+  \"api_key\": \"a1b2c3d4e5\",\n",
            "+DB_PASSWORD=s3cretPass\n",
            &format!("+let k = \"{}{}\";\n", "sk-", "abcdefghijklmnop"),
            &format!("+-----{} OPENSSH PRIVATE {}-----\n", "BEGIN", "KEY"),
            "+url = \"postgres://me:pw@db.example/x\"\n",
            "+headers[\"Authorization\"] = \"Bearer abcdefgh12345678\"\n",
            &format!("+hook = \"https://{}/services/T/B/X\"\n", "hooks.slack.com"),
            "+export DB_PASSWORD=fiction1234\n",
            "+password = \"fiction phrase 000\"\n",
            "+password=\"合成测试内容001\"\n",
            "+Cookie: sid=fixtureAlpha123456\n",
            "+fetch(\"https://example.invalid/x?access_token=fixtureTestXX\")\n",
            "+const apiKey: string = \"fixture12345\";\n",
            "+PASSWORD=internal-test-value\n",
            "+export API_TOKEN=generic-example-text\n",
        ] {
            assert!(secret_in_code(bad), "{bad}");
        }
        assert!(personal_path("+let p = \"/Users/someone/notes\";\n"));
        assert!(!personal_path(
            "+// see /Users/ on macOS\n+let p = \"src/main.rs\";\n"
        ));
    }

    use super::*;

    #[test]
    fn labels_check_the_whole_title_before_cutting() {
        let title = format!("{} token: abcdef", "x".repeat(38));
        assert_eq!(display_label(&title, 40), None);
        assert_eq!(
            display_label("Fix /Users/me/app\u{202e} now", 40).as_deref(),
            Some("Fix [path] now")
        );
        assert_eq!(
            display_label("Run 11111111-1111-4111-8111-111111111111", 40).as_deref(),
            Some("Run [id]")
        );
        assert_eq!(display_label("abcdef", 3).as_deref(), Some("abc…"));
        assert_eq!(display_label(" \n ", 10), None);
        assert!(label_is_clean("Release notes"));
        assert!(!label_is_clean("see /Users/me/x"));
    }

    #[test]
    fn withholds_high_risk_bodies() {
        for leak in [
            "Authorization: Bearer wx-canary",
            "use Bearer wx-canary here",
            "api_key = wx-canary",
            "https://api.example.invalid/q?access_token=wx-canary",
            "-----BEGIN PRIVATE KEY-----\nwx-canary\n-----END PRIVATE KEY-----",
            "\u{79c1}\u{5bc6}\u{503c}\u{ff1a}sk-wx-canary",
            "token: hunter2 done",
            "API_KEY=abc",
            "password\u{ff1a}wx-canary",
            "export OPENAI=\"sk-proj-wxcanary\"",
            "key AKIAIOSFODNN7EXAMPLE",
        ] {
            let out = reply(leak);
            assert_eq!(out, WITHHELD, "{leak}");
            assert!(!out.contains("wx-canary"));
        }
    }

    #[test]
    fn withholds_sensitive_headers_and_urls() {
        for text in [
            "See https://user:example@example.invalid/page",
            "postgresql://user:example@db.invalid/demo",
            "X-API-Key: wx-canary",
            "Set-Cookie: sid=sample",
            "Bearer exampleletters",
            "\u{8bf7}Bearer exampleletters",
            "https://storage.invalid/item?sig=sample",
            "https://storage.invalid/item?a=b&sig=sample",
            "password:\n  sample",
            "**Password**: sample",
            "`API key` = sample",
            "privateKey: sample",
            "https://api.example.invalid/data?a=1&key=sample",
            "https://example.invalid/callback?code=sample",
        ] {
            assert_eq!(reply(text), WITHHELD);
        }
        for text in [
            "See https://example.invalid/docs",
            "https://example.invalid/team/@maintainer",
            "How do I configure a bearer token?",
        ] {
            assert_eq!(reply(text), text);
        }
    }

    #[test]
    fn keeps_ordinary_text_useful() {
        for ok in [
            "Use a bearer token from your settings page.",
            "The task-list has 3 tokens: fine.",
            "Ask before risk-free changes.",
            "/help works",
            "\u{5b8c}\u{6210}\u{ff1a}\u{6240}\u{6709}\u{6d4b}\u{8bd5}\u{901a}\u{8fc7}",
        ] {
            assert_eq!(reply(ok), ok, "{ok}");
        }
    }

    #[test]
    fn redacts_paths_secrets_and_ids() {
        let out = reply("See /Users/alice/proj/main.rs and ~/x, ok.");
        assert!(!out.contains("alice"));
        assert!(out.contains("[path]"));
        assert_eq!(reply("id 0193d2a4-1111-7111-8111-111111111111."), "id [id]");
        assert!(reply("aGVsbG8gd29ybGQgdGhpcyBpcyBsb25nIDEyMzQ1Ng==").contains("[secret]"));
        assert_eq!(reply("WX-A-LIME-0a1b2c3d"), "WX-A-LIME-0a1b2c3d");
        assert_eq!(reply("a\u{202E}b\u{0007}c\n"), "abc\n");
    }

    #[test]
    fn finds_paths_and_labels_next_to_chinese_text() {
        assert_eq!(
            reply("日志见/tmp/CASE55555/preview.png，已生成。"),
            "日志见[path]，已生成。"
        );
        assert_eq!(
            reply("诊断文件在~/Downloads/CASE66666/app.log"),
            "诊断文件在[path]"
        );
        for leak in [
            "密码：CASE77777",
            "数据库密码 = CASE77777",
            "验证码: 482913",
            "令牌：\"abcd1234\"",
            "通知地址 https://hooks.slack.com/services/T0/B0/CASE",
            "https://bucket.invalid/o?X-Amz-Signature=CASE",
            "密码：示例Test23456",
            "验证码：１２３４５６",
            "口令＝ＡＢＣＤ１２３４。",
        ] {
            assert_eq!(reply(leak), WITHHELD, "{leak}");
        }
        for ok in [
            "截止 12/15 完成",
            "改了 src/main.rs 和 release_2026_12.txt",
            "2 ** 3 = 8",
            "密码错误时会提示重新输入。",
            "密码：已重置，请重新登录。",
            "修改了 src/gateway/copy/answer.rs。",
            "密码：已重置，请重新登录。验证码：已发送。",
        ] {
            assert_eq!(reply(ok), ok, "{ok}");
        }
        // A path keeps going through Chinese folder and file names.
        assert_eq!(reply("/Users/测试用户/私人/付款申请.pdf"), "[path]");
        assert_eq!(
            reply("日志见/tmp/用户/CASEabcdef/报告数据.png。请查看"),
            "日志见[path]。请查看"
        );
    }

    #[test]
    fn caps_multibyte_safely() {
        let s = "\u{9a8c}\u{8bc1}".repeat(MAX_REPLY_CHARS);
        let out = reply(&s);
        assert!(out.ends_with("[truncated]"));
        assert_eq!(out.chars().count(), MAX_REPLY_CHARS);
        assert_eq!(cap("é😀x"), "é😀x");
        assert_eq!(reply(&out), out);
        assert_eq!(terminal_safe("a\nb\u{1b}[31m", 10), "a b[31m");
    }
}
