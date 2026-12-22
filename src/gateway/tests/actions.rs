use super::fakes::Rig;
use crate::gateway::phone::Target;

fn preview(rig: &Rig, text: &str) -> String {
    rig.voice(text);
    let reply = rig.last();
    assert!(reply.contains("语音待确认"), "{reply}");
    assert!(reply.contains(text));
    let code = reply.split_whitespace().last().unwrap();
    assert_eq!(code.len(), 6);
    format!("发送语音 {code}")
}

#[test]
fn transcripts_are_not_commands_and_require_a_fresh_confirmation() {
    let rig = Rig::new();
    let confirm = preview(&rig, "切换");
    assert!(rig.codex.jobs().is_empty());
    let mark = rig.mark();
    rig.send(&confirm);
    rig.reply_after(mark);
    rig.send(&confirm);
    assert!(rig.last().contains("失效"));
    assert_eq!(
        rig.codex.jobs(),
        [(Target::Route("safe".into()), "切换".into())]
    );
}

#[test]
fn navigating_or_cancelling_invalidates_a_voice_preview() {
    for command in ["取消", "切换", "退出", "/use web", "暂停"] {
        let rig = Rig::new();
        let confirm = preview(&rig, "check tests");
        rig.send(command);
        rig.send(&confirm);
        assert_eq!(rig.tasks(), 0, "{command}");
    }
}

#[test]
fn normal_chat_is_not_an_attachment_or_alert_confirmation() {
    for text in ["analyze my code", "investigate the build", "排查 编译错误"] {
        let rig = Rig::new();
        let mark = rig.mark();
        rig.send(text);
        rig.reply_after(mark);
        assert_eq!(
            rig.codex.jobs(),
            [(Target::Route("safe".into()), text.into())]
        );
    }
}
