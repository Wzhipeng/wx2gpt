//! Setup instructions live next to the fields they describe. Only the
//! connection helper can establish that the key may use this tunnel.

use crate::desktop::macos::localization::say;
use crate::desktop::macos::setup_page::SetupPage;
use crate::desktop::macos::sheet::{Field, Intent, Invalid, Sheet};
use crate::desktop::tunnel::{KeyProblem, RuntimeKey, TunnelId};
use crate::desktop::DotCloud;

pub(super) fn sheet(current: &DotCloud) -> Sheet {
    let tunnel = Field::text(
        say("1. Tunnel ID", "1. 隧道 ID（Tunnel ID）"),
        current.tunnel.as_deref().unwrap_or_default(),
        80,
        say(
            "Paste the ID starting with tunnel_",
            "粘贴以 tunnel_ 开头的 ID",
        ),
    )
    .guided(
        SetupPage::Tunnels,
        say("Open Tunnels", "打开隧道页面"),
        say(
            "Create or select a tunnel. You can name it wx2gpt. Paste the Tunnel ID that OpenAI gives you.",
            "新建或选择隧道。名称可以自定，例如 wx2gpt。这里粘贴 OpenAI 生成的 Tunnel ID。",
        ),
    );
    let mut key = Field::secure(say("2. Restricted API key", "2. 受限 API 密钥"));
    key.placeholder = say("Paste the key starting with sk-", "粘贴以 sk- 开头的密钥").to_owned();
    let key = key.guided(
        SetupPage::ApiKeys,
        say("Open API keys", "打开密钥页面"),
        say(
            "Choose Restricted. Allow only Read and Use for Tunnels. Copy the new key now. It’s shown only once.",
            "新建密钥时选 Restricted（受限），只开 Tunnels 的 Read 和 Use。密钥只显示一次，请立即复制。",
        ),
    );
    Sheet::new(say("Connect to OpenAI", "连接 OpenAI"))
        .subtitle(say(
            "Sign in to OpenAI in your browser. Use the same organization for both steps.",
            "请在浏览器登录 OpenAI。以下两项都从同一个 OpenAI 组织复制。",
        ))
        .field(tunnel)
        .field(key)
        .field(Field::choice(
            say("Keep the key", "密钥保存方式"),
            vec![
                say("Until wx2gpt quits", "仅本次使用，退出后清除").to_owned(),
                say("Save in this Mac’s Keychain", "存入本机钥匙串，下次免填").to_owned(),
            ],
            usize::from(current.key_saved), 0,
        ))
        .note(say(
            "Keep the key out of chat. Can’t create a tunnel? Your account needs Tunnels Read and Manage.",
            "不要把密钥发到聊天里。无法创建隧道？请检查账号是否有 Tunnels 的 Read 和 Manage 权限。",
        ))
        .safe(say("Cancel", "取消"))
        .primary(say("Connect and verify", "连接并验证"), Intent::Grant)
}

pub(super) fn validate(values: &[String]) -> Result<(TunnelId, RuntimeKey, bool), Invalid> {
    let [id, secret, save] = values else {
        return Err(Invalid::at(
            0,
            say("Reopen setup and try again.", "请重新打开设置窗口。"),
        ));
    };
    let tunnel = TunnelId::parse(id).map_err(|_| {
        let why = if id.trim().starts_with("sk-") {
            say(
                "That looks like a key. Paste the Tunnel ID here.",
                "这里填隧道 ID。密钥请粘贴到第 2 项。",
            )
        } else {
            say(
                "Copy the full tunnel_ ID from Tunnels.",
                "请在隧道页面复制完整的 ID，以 tunnel_ 开头。",
            )
        };
        Invalid::at(0, why)
    })?;
    let key = RuntimeKey::parse(secret).map_err(|problem| {
        let why = match problem {
            KeyProblem::Admin => say(
                "Admin keys are not accepted. Create a Restricted key.",
                "不接受管理员密钥。请新建受限密钥。",
            ),
            KeyProblem::Incomplete if secret.trim().starts_with("tunnel_") =>
                say("Paste the API key here, not the Tunnel ID.", "这里填 API 密钥。隧道 ID 请粘贴到第 1 项。"),
            KeyProblem::Incomplete => say(
                "Paste the full sk- key. If you closed the page without copying it, create a new one.",
                "请粘贴完整的 sk- 密钥。若已关闭页面且没有保存，请重新创建。",
            ),
        };
        Invalid::at(1, why)
    })?;
    Ok((tunnel, key, save == "1"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::macos::sheet::FieldKind;

    #[test]
    fn credential_sources_follow_the_paste_order_and_do_not_prefill_the_key() {
        let current = DotCloud {
            tunnel: Some(format!("tunnel_{}", "a".repeat(32))),
            ..DotCloud::default()
        };
        let form = sheet(&current);
        assert_eq!(form.fields.len(), 3);
        let id = &form.fields[0];
        let key = &form.fields[1];
        assert_eq!(id.guide.as_ref().unwrap().page, SetupPage::Tunnels);
        assert_eq!(key.guide.as_ref().unwrap().page, SetupPage::ApiKeys);
        assert_eq!(id.value, current.tunnel.unwrap());
        assert!(key.value.is_empty() && key.default.is_empty());
        assert_eq!(key.kind, FieldKind::Secure);
        assert_eq!(form.fields[2].value, "0");
        assert!(form.keys().enter.is_none());
    }

    #[test]
    fn wrong_values_point_to_the_right_field_without_echoing_inputs() {
        let id = format!("tunnel_{}", "a".repeat(32));
        let secret = format!("sk-proj-{}", "x".repeat(32));
        for (i, k, field) in [
            ("wx2gpt", "", 0),
            (&secret[..], &id[..], 0),
            (&id, &id, 1),
            (&id, "sk-admin-placeholder", 1),
            (&id, "", 1),
        ] {
            let err = validate(&[i.into(), k.into(), "0".into()]).unwrap_err();
            assert_eq!(err.field, Some(field));
            assert!(!err.why.contains(&secret) && !err.why.contains(&id));
        }
        for keep in ["0", "1", ""] {
            let (tid, key, saved) = validate(&[id.clone(), secret.clone(), keep.into()]).unwrap();
            assert_eq!(tid.as_str(), id);
            assert_eq!(key.expose(), secret);
            assert_eq!(saved, keep == "1");
        }
    }
}
