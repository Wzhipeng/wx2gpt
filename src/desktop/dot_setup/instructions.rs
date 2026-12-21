//! The one message the user pastes into their own Dot conversation, and the
//! test message for WeChat. Nothing is ever sent automatically.

/// How long a code works, once.
pub const ACTIVATION_MINUTES: u64 = 10;

/// The complete instructions for Dot, with the one-time `code`. `None` if
/// the code is not in the form this Mac creates.
pub fn instructions(code: &str, english: bool) -> Option<String> {
    let plain = !code.is_empty()
        && code.len() <= 32
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
    if !plain {
        return None;
    }
    Some(if english {
        format!(
            "Please connect wx2gpt in this conversation (once):\n\
             1. With the wx2gpt plugin, subscribe to the event wx.requested with webhook delivery and the arguments {{\"activation_code\": \"{code}\"}}.\n\
             2. For each wx.requested event, answer data.text as a message I sent from WeChat, then call wx_reply once with request_id set to the event's data.request_id and text set to your answer.\n\
             3. The code works once, within {ACTIVATION_MINUTES} minutes. Tell me when the subscription is active."
        )
    } else {
        format!(
            "请在这个对话里连接 wx2gpt（只需一次）：\n\
             1. 用 wx2gpt 插件订阅事件 wx.requested，投递方式选 webhook，参数为 {{\"activation_code\": \"{code}\"}}。\n\
             2. 每收到一条 wx.requested 事件，把 data.text 当作我从微信发来的消息来回答，然后调用一次 wx_reply：request_id 填事件里的 data.request_id，text 填你的回答。\n\
             3. 激活码只能用一次，{ACTIVATION_MINUTES} 分钟内有效。订阅成功后告诉我。"
        )
    })
}

/// What to send in WeChat to see a Dot reply arrive.
pub fn wechat_test(english: bool) -> &'static str {
    if english {
        "/dot Reply with READY"
    } else {
        "/dot 请回复 READY"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_carry_everything_dot_needs() {
        let code = "K7Q2-MX9P";
        for english in [true, false] {
            let text = instructions(code, english).unwrap();
            for needed in [
                "wx.requested",
                "webhook",
                "{\"activation_code\": \"K7Q2-MX9P\"}",
                "wx_reply",
                "data.request_id",
                "data.text",
                "10",
            ] {
                assert!(text.contains(needed), "{english}: {needed}");
            }
            assert!(wechat_test(english).starts_with("/dot "));
        }
    }

    #[test]
    fn only_a_plain_code_is_embedded() {
        for bad in ["", "abc", "K7Q2\"}", "K7Q2 MX", &"A".repeat(40)] {
            assert_eq!(instructions(bad, true), None, "{bad}");
        }
    }
}
