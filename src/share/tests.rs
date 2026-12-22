use super::*;
use crate::platform::private_fs::{testdir::TempDir, write_private_atomic};
use std::os::unix::fs::symlink;

#[test]
fn request_is_exact_and_cannot_choose_a_path_or_recipient() {
    let expected = "/receive 1234";
    let batch = |s: &str| {
        vec![(
            "k".into(),
            Inbound {
                text: s.into(),
                oversize: false,
                incoming: None,
                context: "fixture".into(),
                message_id: 1,
                create_ms: 1,
            },
        )]
    };
    assert!(matching_request(batch(expected), expected).is_some());
    for s in [
        "/receive 1234 other",
        "/receive 1234\n",
        "/receive 1234 /etc/hosts",
        "/receive 2345",
    ] {
        assert!(matching_request(batch(s), expected).is_none());
    }
}

#[test]
fn files_are_preflighted_before_any_upload() {
    let dir = TempDir::new();
    let path = dir.0.join("note.txt");
    let link = dir.0.join("link.txt");
    write_private_atomic(&dir.0, "note.txt", b"Okay").unwrap();
    symlink(&path, &link).unwrap();
    let note = path.to_str().unwrap();
    assert!(Bundle::read(&[note]).is_ok());
    assert!(Bundle::read(&[note, link.to_str().unwrap()]).is_err());
    assert!(Bundle::read(&[]).is_err());
    assert!(Bundle::read(&[note; 6]).is_err());
    write_private_atomic(&dir.0, "note.txt", b"Bearer wx-test-fixture").unwrap();
    assert!(Bundle::read(&[note]).is_err());
}
