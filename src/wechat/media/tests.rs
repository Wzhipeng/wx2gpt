use super::*;
use crate::platform;

#[test]
fn rejects_untrusted_ticket_destinations_and_ambiguous_errors() {
    for full in [
        "https://novac2c.cdn.weixin.qq.com.evil.test/c2c/upload?x",
        "https://novac2c.cdn.weixin.qq.com@evil.test/c2c/upload?x",
        "http://novac2c.cdn.weixin.qq.com/c2c/upload?x",
        "https://novac2c.cdn.weixin.qq.com/c2c/upload?x#fragment",
        "https://novac2c.cdn.weixin.qq.com/c2c/download?x",
        "https://127.0.0.1/c2c/upload?x",
    ] {
        assert!(upload::upload_url(
            &json!({"upload_full_url":full,"upload_param":"fallback"}),
            "key"
        )
        .is_none());
    }
    for response in [
        json!({"ret":-1,"upload_param":"a"}),
        json!({"errcode":1,"upload_param":"a"}),
        json!({"upload_full_url":false,"upload_param":"a"}),
        json!({"upload_param":" "}),
    ] {
        assert!(upload::upload_url(&response, "key").is_none());
    }
}

#[test]
fn accepts_only_scoped_upload_tickets() {
    let full = "https://novac2c.cdn.weixin.qq.com/c2c/upload?x=1";
    let url = upload::upload_url(&json!({"upload_full_url":full}), "key").unwrap();
    assert_eq!(url.as_str(), full);
    let url = upload::upload_url(&json!({"upload_param":"a&b=1/+%"}), "key").unwrap();
    let parts = url.query_pairs().collect::<Vec<_>>();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].1, "a&b=1/+%");
    assert_eq!(parts[1].1, "key");
}

#[test]
fn cdn_encryption_matches_known_ciphertext_and_pads_full_blocks() {
    let bytes = upload::encrypt(&[0; 16], b"wx2gpt media v1");
    assert_eq!(platform::hex(&bytes), "97e8761958c4f7955f5868ddad894081");
    assert_eq!(upload::encrypt(&[0; 16], &[2; 16]).len(), 32);
}

#[test]
fn media_and_message_types_are_distinct() {
    for (ext, data, upload, item, key) in [
        ("png", &b"\x89PNG\r\n\x1a\npayload"[..], 1, 2, "image_item"),
        ("mp4", b"\0\0\0\x18ftypisom0000", 2, 5, "video_item"),
        ("mp3", b"ID3payload", 3, 4, "file_item"),
        ("silk", b"\x02#!SILK_V3\x02\x00ab", 4, 3, "voice_item"),
    ] {
        let a = Attachment::load(ext, data.to_vec()).unwrap();
        assert_eq!(a.kind.upload_type(), upload);
        let msg = a.message(json!({"fixture":true}), 32);
        assert_eq!(msg["type"], item);
        assert_eq!(msg[key]["media"]["fixture"], true);
        match ext {
            "png" => assert_eq!(msg[key]["mid_size"], 32),
            "mp4" => assert_eq!(msg[key]["video_size"], 32),
            "mp3" => assert_eq!(msg[key]["file_name"], "wx2gpt-audio.mp3"),
            "silk" => assert_eq!(msg[key]["playtime"], 20),
            _ => unreachable!(),
        }
    }
}

#[test]
fn refuses_invalid_or_oversize_media() {
    for ext in ["png", "jpg", "mp3", "mp4", "silk", "sh"] {
        assert!(Attachment::load(ext, b"unexpected content".to_vec()).is_err());
    }
    let mut data = b"\x02#!SILK_V3".to_vec();
    assert_eq!(silk_duration(&data), None);
    data.extend_from_slice(&[1, 0, 1].repeat(3000));
    assert_eq!(silk_duration(&data), Some(60_000));
    data.push(1);
    assert_eq!(silk_duration(&data), None);
    assert!(Attachment::load("mp4", vec![0; MAX_BYTES + 1]).is_err());
}

#[test]
fn documents_use_fixed_names_and_report_the_plaintext_length() {
    let diff = "--- a/hello.txt\n+++ b/hello.txt\n@@ -1 +1 @@\n-你好\n+再见\n";
    let doc = Attachment::document("wx2gpt-changes.diff", diff.as_bytes().to_vec()).unwrap();
    assert_eq!(doc.kind(), MediaKind::Document);
    let item = doc.message(json!({"m":1}), 64);
    assert_eq!(item["type"], 4);
    assert_eq!(item["file_item"]["file_name"], "wx2gpt-changes.diff");
    assert_eq!(item["file_item"]["len"], diff.len().to_string());
    // Only fixed names; text must be UTF-8; a PDF must look like one.
    assert!(Attachment::document("../x.diff", b"x".to_vec()).is_err());
    assert!(Attachment::document("report.md", b"x".to_vec()).is_err());
    assert!(Attachment::document("wx2gpt-file-1.txt", vec![0xff, 0xfe]).is_err());
    assert!(Attachment::document("wx2gpt-file-1.pdf", b"not pdf".to_vec()).is_err());
    assert!(Attachment::document("wx2gpt-file-1.pdf", b"%PDF-1.7\n".to_vec()).is_ok());
    assert!(Attachment::document("wx2gpt-file-1.md", Vec::new()).is_err());
}
