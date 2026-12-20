//! Strict owner command grammar. Nothing else from WeChat is interpreted.

pub const HELP: &str = "wx2gpt commands:\n\
menu (or /menu) - numbered menu of your chats and projects\n\
In a menu: a number, next, new, rename, back, exit, status, confirm\n\
/say TEXT - send TEXT as is (e.g. a number or a menu word)\n\
/help\n\
/routes (or /projects) - list route aliases\n\
/status [ALIAS]\n\
/ask ALIAS TEXT - send TEXT to a configured route\n\
/use ALIAS - send plain text to ALIAS until idle for {IDLE} min\n\
/leave - stop sending plain text to the selected route\n\
/steer ALIAS CODE TEXT - guide a running managed turn\n\
/stop ALIAS CODE - interrupt a running managed turn";

pub const HELP_ZH: &str = "wx2gpt 指令：\n\
菜单（或 /menu）- 打开编号菜单\n\
菜单中：回复数字 · 下一页 · 新建 · 改名 · 返回 · 退出 · 状态 · 确认\n\
/say 内容 - 原样发送（例如数字或菜单词）\n\
/projects - 查看可用会话和项目\n\
/status [别名] - 查看状态\n\
/ask 别名 内容 - 只发送这一次\n\
/use 别名 - 纯文本发到该会话，空闲 {IDLE} 分钟后结束\n\
/leave - 返回只读的安全聊天\n\
/steer 别名 代码 内容 · /stop 别名 代码 - 控制只读聊天中正在运行的回合";

/// Help text with the actual idle limit filled in.
pub fn help(template: &str, idle_minutes: u32) -> String {
    template.replace("{IDLE}", &idle_minutes.to_string())
}

pub const DOT_HELP: &str = "/dot TEXT - hand TEXT to Dot; Dot can answer once";
pub const DOT_HELP_ZH: &str = "/dot 内容 - 发给 Dot，Dot 可回复一次";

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
    Usage(&'static str),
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
        "/help" => Command::Usage("Usage: /help"),
        "/routes" | "/projects" if rest.is_empty() => Command::Routes,
        "/routes" | "/projects" => Command::Usage("Usage: /routes"),
        "/status" => match split_word(rest) {
            ("", _) => Command::Status(None),
            (alias, "") => Command::Status(Some(alias.to_owned())),
            _ => Command::Usage("Usage: /status [ALIAS]"),
        },
        "/ask" => match split_word(rest) {
            (alias, text) if !alias.is_empty() && payload_ok(text) => Command::Ask {
                alias: alias.to_owned(),
                text: text.to_owned(),
            },
            _ => Command::Usage("Usage: /ask ALIAS TEXT (TEXT must not start with '/')"),
        },
        "/steer" => {
            let (alias, rest) = split_word(rest);
            let (code, text) = split_word(rest);
            if alias.is_empty() || code.is_empty() || !payload_ok(text) {
                Command::Usage("Usage: /steer ALIAS CODE TEXT (TEXT must not start with '/')")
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
                Command::Usage("Usage: /stop ALIAS CODE")
            } else {
                Command::Stop {
                    alias: alias.to_owned(),
                    code: code.to_ascii_uppercase(),
                }
            }
        }
        "/use" => match split_word(rest) {
            (alias, "") if !alias.is_empty() => Command::Use(alias.to_owned()),
            _ => Command::Usage("Usage: /use ALIAS"),
        },
        "/menu" if rest.is_empty() => Command::Menu,
        "/menu" => Command::Usage("Usage: /menu"),
        "/say" if payload_ok(rest) => Command::Say(rest.to_owned()),
        "/say" => Command::Usage("Usage: /say TEXT (TEXT must not start with '/')"),
        "/leave" if rest.is_empty() => Command::Leave,
        "/leave" => Command::Usage("Usage: /leave"),
        "/dot" if payload_ok(rest) => Command::Dot(rest.to_owned()),
        "/dot" => Command::Usage("Usage: /dot TEXT (TEXT must not start with '/')"),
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
