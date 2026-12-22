//! One voice preview at a time. A plain confirmation uses only that preview
//! after WeChat has acknowledged it and while the same chat is selected.
use super::*;

pub(super) struct VoicePreview {
    pub(super) created: Stamp,
    after: Boundary,
    target: Target,
    text: String,
}

impl Gateway {
    pub(super) fn offer_voice(&self, transcript: Option<String>, ctx: &str, a: Arrival) {
        let previous = lock(&self.actions).voice.take();
        self.clear_media();
        if previous.is_some_and(|p| p.created.fresh(TTL, Stamp::now())) {
            return self.say(
                ctx,
                &self.not_sent(self.t(
                    "两条语音都未发送。请重发要用的那一条。",
                    "Both voice previews were cancelled. Resend the one you want to use.",
                )),
            );
        }

        let Some(text) = transcript
            .filter(|s| !s.chars().any(char::is_control) && crate::redaction::reply(s) == *s)
        else {
            return self.say(
                ctx,
                &self.not_sent(self.t(
                    "微信没有提供可用的语音转写。请改发文字。",
                    "WeChat did not provide a usable transcript. Please type your message.",
                )),
            );
        };
        let Some(target) = self.current_chat(a).filter(|t| self.still_granted(t)) else {
            return self.unavailable(ctx);
        };
        let msg = Message::head(format!(
            "{} · {}",
            self.t("语音待确认", "Review voice message"),
            self.target_label(&target)
        ))
        .section(&text)
        .next(self.t(
            "核对后回「发送语音」，2 分钟内有效。发「取消」放弃。",
            "Review, then send send-voice within 2 minutes, or send cancel.",
        ));
        if let Some(after) = self.send_marked(ctx, &msg) {
            lock(&self.actions).voice = Some(VoicePreview {
                after,
                created: Stamp::now(),
                target,
                text,
            });
        }
    }

    pub(super) fn confirm_voice(self: &Arc<Self>, args: &str, ctx: &str, a: Arrival) {
        if !args.is_empty() {
            return self.say(
                ctx,
                &self.not_sent(self.t("直接回「发送语音」即可。", "Send only send-voice.")),
            );
        }
        let preview = {
            let mut actions = lock(&self.actions);
            if actions
                .voice
                .as_ref()
                .is_some_and(|p| p.created.fresh(TTL, Stamp::now()) && !p.after.admits(a))
            {
                drop(actions);
                return self.say(
                    ctx,
                    &self.not_sent(self.t(
                        "请等看到转写，再发一次「发送语音」。",
                        "Send send-voice again after the transcript appears.",
                    )),
                );
            }
            actions
                .voice
                .take()
                .filter(|p| p.created.fresh(TTL, Stamp::now()))
        };
        let Some(VoicePreview { target, text, .. }) = preview else {
            return self.say(
                ctx,
                &self.not_sent(self.t(
                    "没有待发送的语音。请先发一条语音。",
                    "No pending voice message. Record a voice message first.",
                )),
            );
        };
        if self.current_chat(a) != Some(target.clone()) {
            return self.unavailable(ctx);
        }
        // A transcript is only a user prompt. It cannot approve, switch or schedule.
        self.deliver_to(target, text, ctx.to_owned(), Via::Voice);
    }
}
