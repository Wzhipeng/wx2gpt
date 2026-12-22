//! Small built-in samples for a phone round-trip check. No path or file
//! contents from the chat are used for a sample.
use super::*;
use crate::gateway::{ports::FileDelivery, runtime};
use crate::wechat::{Attachment, Delivery};

type Sample = Result<Attachment, &'static str>;

fn file_sample(format: &str) -> Option<Sample> {
    let (name, bytes): (&str, &[u8]) = match format {
        "" | "txt" => ("wx2gpt-file-1.txt", b"Maple 4376\nwx2gpt file check\n"),
        "word" | "docx" => ("wx2gpt-sample.docx", include_bytes!("sample.docx")),
        "pdf" => ("wx2gpt-sample.pdf", include_bytes!("sample.pdf")),
        "csv" => ("wx2gpt-sample.csv", b"item,count\nMaple,3247\n"),
        _ => return None,
    };
    Some(Attachment::document(name, bytes.to_vec()))
}

impl Gateway {
    pub(super) fn sample_file(self: &Arc<Self>, format: &str, ctx: &str) {
        match file_sample(&format.to_ascii_lowercase()) {
            Some(sample) => self.send_sample(sample, ctx, true),
            None => self.say(
                ctx,
                &Message::head(self.t(
                    "用法　测试文件 Word / PDF / CSV",
                    "Use sample-file word, sample-file pdf or sample-file csv.",
                )),
            ),
        }
    }

    pub(super) fn sample_image(self: &Arc<Self>, ctx: &str) {
        self.send_sample(
            Attachment::load("png", include_bytes!("sample.png").to_vec()),
            ctx,
            false,
        );
    }

    fn send_sample(self: &Arc<Self>, sample: Sample, ctx: &str, document: bool) {
        if self.default_alias.is_none() || self.dispatch_paused() || self.access.paused() {
            return self.unavailable(ctx);
        }
        let gateway = Arc::clone(self);
        let ctx = ctx.to_owned();
        std::thread::spawn(move || {
            let Some(_guard) = gateway.claim_results() else {
                return gateway.say(
                    &ctx,
                    &gateway
                        .not_sent(gateway.t("文件发送中，请稍等。", "Another file is being sent.")),
                );
            };
            let allowed = || {
                !runtime::stopping()
                    && gateway.access_current()
                    && !gateway.dispatch_paused()
                    && !gateway.access.paused()
            };
            if !allowed() {
                return;
            }
            let sent = sample
                .ok()
                .map(|f| gateway.outbox.send_file(&ctx, &f, &allowed));
            if !allowed() {
                return;
            }
            let tip = match sent {
                Some(FileDelivery::Sent(Delivery::Confirmed)) if document => gateway.t(
                    "把测试文件转发回这里，等提示后另发一句你想让 Codex 做什么。",
                    "Forward the sample back here. Send your instructions separately after the prompt.",
                ),
                Some(FileDelivery::Sent(Delivery::Confirmed)) => gateway.t(
                    "测试图里有一个绿色方块和一个橙色圆形。",
                    "The test image shows a green square and an orange circle.",
                ),
                Some(FileDelivery::Sent(Delivery::Uncertain)) => gateway.t(
                    "微信未确认送达，请先检查聊天记录。",
                    "Delivery is unconfirmed. Check your chat first.",
                ),
                _ => gateway.t("测试附件发送失败。", "Could not send the test attachment."),
            };
            gateway.say(&ctx, &Message::head(tip));
        });
    }
}
