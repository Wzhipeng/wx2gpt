//! Strict owner command grammar. Nothing else from WeChat is interpreted.

pub const HELP: &str = "Slash commands (advanced; send help for everyday words):\n\
/menu - choose a conversation by number\n\
/use ALIAS - send plain text to ALIAS until idle for {IDLE} min\n\
/leave - back to the default destination\n\
/say TEXT - send TEXT as is, even a number or a word\n\
/ask ALIAS TEXT - send one message to ALIAS\n\
/routes (or /projects) - list aliases\n\
/status [ALIAS]\n\
/steer ALIAS CODE TEXT · /stop ALIAS CODE - the running task of the default or safe chat (code under tasks)";

pub const HELP_ZH: &str = "斜杠命令（进阶，日常用法发「帮助」）：\n\
/menu - 按编号选会话\n\
/use 别名 - 纯文本发到该会话，空闲 {IDLE} 分钟后结束\n\
/leave - 回到默认会话\n\
/say 内容 - 原样发送，数字或保留词也一样\n\
/ask 别名 内容 - 只发这一条\n\
/routes（或 /projects）- 查看别名\n\
/status [别名]\n\
/steer 别名 代码 内容 · /stop 别名 代码 - 默认聊天或安全聊天中进行中的任务（代码见「任务」详情）";

/// Help text with the actual idle limit filled in.
pub fn help(template: &str, idle_minutes: u32) -> String {
    template.replace("{IDLE}", &idle_minutes.to_string())
}

pub const DOT_HELP: &str = "/dot TEXT - send one message to Dot; Dot can answer once";
pub const DOT_HELP_ZH: &str = "/dot 内容 - 发一条给 Dot，Dot 可回复一次";

/// A known command written the wrong way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Usage {
    Help,
    Routes,
    Status,
    Ask,
    Steer,
    Stop,
    Use,
    Menu,
    Say,
    Leave,
    Dot,
}

impl Usage {
    /// The correct form, in the phone language.
    pub fn line(self, lang: super::PhoneLanguage) -> String {
        let (syntax_zh, syntax_en, payload) = match self {
            Usage::Help => ("/help", "/help", false),
            Usage::Routes => ("/routes", "/routes", false),
            Usage::Status => ("/status [别名]", "/status [ALIAS]", false),
            Usage::Ask => ("/ask 别名 内容", "/ask ALIAS TEXT", true),
            Usage::Steer => ("/steer 别名 代码 内容", "/steer ALIAS CODE TEXT", true),
            Usage::Stop => ("/stop 别名 代码", "/stop ALIAS CODE", false),
            Usage::Use => ("/use 别名", "/use ALIAS", false),
            Usage::Menu => ("/menu", "/menu", false),
            Usage::Say => ("/say 内容", "/say TEXT", true),
            Usage::Leave => ("/leave", "/leave", false),
            Usage::Dot => ("/dot 内容", "/dot TEXT", true),
        };
        match (lang, payload) {
            (super::PhoneLanguage::Chinese, false) => format!("用法：{syntax_zh}"),
            (super::PhoneLanguage::Chinese, true) => {
                format!("用法：{syntax_zh}（内容不能以 / 开头）")
            }
            (super::PhoneLanguage::English, false) => format!("Usage: {syntax_en}"),
            (super::PhoneLanguage::English, true) => {
                format!("Usage: {syntax_en} (TEXT must not start with /)")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Routes,
    Status(Option<String>),
    Ask {
        alias: String,
        text: String,
    },
    Steer {
        alias: String,
        code: String,
        text: String,
    },
    Stop {
        alias: String,
        code: String,
    },
    Dot(String),
    Use(String),
    Leave,
    Menu,
    /// Literal text for the current target, bypassing menu words.
    Say(String),
    Usage(Usage),
    Unknown,
    Plain,
}

/// Splits off the first whitespace-delimited word; the rest is trimmed.
fn split_word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], s[i..].trim()),
        None => (s, ""),
    }
}

/// Payload text forwarded to Codex or Dot must not itself look like a command.
fn payload_ok(text: &str) -> bool {
    !text.is_empty() && !text.starts_with('/')
}

pub fn parse(input: &str) -> Command {
    let t = input.trim();
    if !t.starts_with('/') {
        return Command::Plain;
    }
    let (head, rest) = split_word(t);
    match head {
        "/help" if rest.is_empty() => Command::Help,
        "/help" => Command::Usage(Usage::Help),
        "/routes" | "/projects" if rest.is_empty() => Command::Routes,
        "/routes" | "/projects" => Command::Usage(Usage::Routes),
        "/status" => match split_word(rest) {
            ("", _) => Command::Status(None),
            (alias, "") => Command::Status(Some(alias.to_owned())),
            _ => Command::Usage(Usage::Status),
        },
        "/ask" => match split_word(rest) {
            (alias, text) if !alias.is_empty() && payload_ok(text) => Command::Ask {
                alias: alias.to_owned(),
                text: text.to_owned(),
            },
            _ => Command::Usage(Usage::Ask),
        },
        "/steer" => {
            let (alias, rest) = split_word(rest);
            let (code, text) = split_word(rest);
            if alias.is_empty() || code.is_empty() || !payload_ok(text) {
                Command::Usage(Usage::Steer)
            } else {
                Command::Steer {
                    alias: alias.to_owned(),
                    code: code.to_ascii_uppercase(),
                    text: text.to_owned(),
                }
            }
        }
        "/stop" => {
            let (alias, rest) = split_word(rest);
            let (code, extra) = split_word(rest);
            if alias.is_empty() || code.is_empty() || !extra.is_empty() {
                Command::Usage(Usage::Stop)
            } else {
                Command::Stop {
                    alias: alias.to_owned(),
                    code: code.to_ascii_uppercase(),
                }
            }
        }
        "/use" => match split_word(rest) {
            (alias, "") if !alias.is_empty() => Command::Use(alias.to_owned()),
            _ => Command::Usage(Usage::Use),
        },
        "/menu" if rest.is_empty() => Command::Menu,
        "/menu" => Command::Usage(Usage::Menu),
        "/say" if payload_ok(rest) => Command::Say(rest.to_owned()),
        "/say" => Command::Usage(Usage::Say),
        "/leave" if rest.is_empty() => Command::Leave,
        "/leave" => Command::Usage(Usage::Leave),
        "/dot" if payload_ok(rest) => Command::Dot(rest.to_owned()),
        "/dot" => Command::Usage(Usage::Dot),
        _ => Command::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        assert_eq!(parse(" /help "), Command::Help);
        assert_eq!(parse("/use web"), Command::Use("web".into()));
        assert_eq!(parse("/leave"), Command::Leave);
        assert!(matches!(parse("/use"), Command::Usage(_)));
        assert!(matches!(parse("/use a b"), Command::Usage(_)));
        assert!(matches!(parse("/leave now"), Command::Usage(_)));
        assert_eq!(parse("/projects"), Command::Routes);
        assert_eq!(parse("/status"), Command::Status(None));
        assert_eq!(parse("/status web"), Command::Status(Some("web".into())));
        assert_eq!(
            parse("/ask web fix the\nbug "),
            Command::Ask {
                alias: "web".into(),
                text: "fix the\nbug".into()
            }
        );
        assert_eq!(
            parse("/steer web k7q2mx focus tests"),
            Command::Steer {
                alias: "web".into(),
                code: "K7Q2MX".into(),
                text: "focus tests".into()
            }
        );
        assert_eq!(
            parse("/stop web K7Q2MX"),
            Command::Stop {
                alias: "web".into(),
                code: "K7Q2MX".into()
            }
        );
        assert_eq!(parse("/dot hello"), Command::Dot("hello".into()));
        assert_eq!(parse("/menu"), Command::Menu);
        assert_eq!(parse("/say 3"), Command::Say("3".into()));
        assert!(matches!(parse("/say /stop"), Command::Usage(_)));
        assert_eq!(parse("菜单"), Command::Plain);
        assert_eq!(parse("hello"), Command::Plain);
        assert_eq!(parse("/shell rm -rf"), Command::Unknown);
        assert_eq!(parse("/HELP"), Command::Unknown);
        assert_eq!(parse("/helpme"), Command::Unknown);
    }

    #[test]
    fn rejects_malformed_and_nested_commands() {
        for bad in [
            "/help x",
            "/status a b",
            "/ask",
            "/ask web",
            "/ask web /approve",
            "/steer web CODE",
            "/steer web CODE /stop",
            "/stop web",
            "/stop web CODE extra",
            "/dot",
            "/dot /ask web x",
        ] {
            assert!(matches!(parse(bad), Command::Usage(_)), "{bad}");
        }
    }
}
