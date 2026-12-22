use super::fakes::Rig;
use crate::gateway::phone::Target;

fn preview(rig: &Rig, text: &str) {
    rig.voice(text);
    let reply = rig.last();
    assert!(reply.contains("语音待确认"), "{reply}");
    assert!(reply.contains(text));
    assert!(reply.contains("回「发送语音」"));
    assert!(!reply.contains("确认码"));
}

#[test]
fn transcripts_are_not_commands_and_require_a_fresh_confirmation() {
    let rig = Rig::new();
    preview(&rig, "切换");
    assert!(rig.codex.jobs().is_empty());
    let mark = rig.mark();
    rig.send("发送语音。");
    rig.reply_after(mark);
    rig.send("发送语音");
    assert!(rig.last().contains("没有待发送"));
    assert_eq!(
        rig.codex.jobs(),
        [(Target::Route("safe".into()), "切换".into())]
    );
}

#[test]
fn navigating_or_cancelling_invalidates_a_voice_preview() {
    for command in ["取消", "切换", "退出", "/use web", "暂停"] {
        let rig = Rig::new();
        preview(&rig, "check tests");
        rig.send(command);
        rig.send("发送语音");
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

#[test]
fn refused_file_operations_never_unlock_the_active_one() {
    let rig = Rig::new();
    let guard = rig.gateway.claim_results().unwrap();
    assert!(rig.gateway.claim_results().is_none());
    assert!(rig.gateway.claim_results().is_none());
    drop(guard);
    assert!(rig.gateway.claim_results().is_some());
}

#[test]
fn sample_file_never_reads_a_project_or_sends_a_prompt() {
    let rig = Rig::new();
    let mark = rig.mark();
    rig.send("测试文件");
    assert!(rig.reply_after(mark).contains("转发回这里"));
    assert_eq!(crate::platform::lock(&rig.phone.files).len(), 1);
    assert!(rig.codex.jobs().is_empty());
}

#[test]
fn a_second_voice_preview_cannot_be_confirmed_by_mistake() {
    let rig = Rig::new();
    preview(&rig, "first message");
    rig.voice("second message");
    assert!(rig.last().contains("两条语音都未发送"));
    rig.send("发送语音");
    assert_eq!(rig.tasks(), 0);
}

#[test]
fn built_in_image_and_documents_do_not_run_codex() {
    let rig = Rig::new();
    for (command, tip) in [
        ("测试文件 Word", "转发回这里"),
        ("测试文件 PDF", "转发回这里"),
        ("测试文件 csv", "转发回这里"),
        ("测试图片", "橙色圆形"),
    ] {
        let mark = rig.mark();
        rig.send(command);
        assert!(rig.reply_after(mark).contains(tip));
    }
    let files = crate::platform::lock(&rig.phone.files);
    assert_eq!(
        files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(),
        ["file", "file", "file", "image"]
    );
    assert!(rig.codex.jobs().is_empty());
}
