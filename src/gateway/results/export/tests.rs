use std::fs::{self, DirBuilder};
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::path::PathBuf;

use super::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsynthetic";

/// A throwaway project folder; removed (only what the test made) at the end.
struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "wx2gpt-export-test-{}",
            hex(&random::<8>().unwrap())
        ));
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        Project(path.canonicalize().unwrap())
    }

    fn root(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_fresh_plain_files_with_allowed_names_and_content_come_back() {
    let project = Project::new();
    let outside = project.0.join("outside.txt");
    fs::write(&outside, "outside the folder\n").unwrap();
    let mut export = ExportDir::create(project.root()).unwrap();
    let dir = export.path().to_path_buf();
    assert!(dir.starts_with(project.0.join(ROOT_NAME)));
    fs::write(dir.join("login.png"), PNG).unwrap();
    fs::write(dir.join("notes.md"), "# Checked\nAll green.\n").unwrap();
    fs::write(dir.join("report.pdf"), b"%PDF-1.7 synthetic").unwrap();
    // Refused, each for its own reason.
    fs::write(dir.join("fake.png"), "not an image").unwrap();
    fs::write(dir.join("with space.txt"), "ok\n").unwrap();
    fs::write(dir.join(".hidden.txt"), "ok\n").unwrap();
    fs::write(dir.join("script.sh"), "echo\n").unwrap();
    fs::write(dir.join("empty.txt"), "").unwrap();
    fs::write(dir.join("home.txt"), "see /Users/someone/x\n").unwrap();
    fs::write(dir.join("env.txt"), "PASSWORD=internal-test-value\n").unwrap();
    symlink(&outside, dir.join("link.txt")).unwrap();
    fs::hard_link(&outside, dir.join("hard.txt")).unwrap();
    fs::create_dir(dir.join("sub.txt")).unwrap();
    let got = export.collect();
    let formats: Vec<Format> = got.files.iter().map(|f| f.format).collect();
    assert_eq!(formats, [Format::Png, Format::Markdown, Format::Pdf]);
    assert_eq!(got.files[0].bytes, PNG);
    assert_eq!(
        got.skipped,
        [
            Skipped::Name,
            Skipped::Name,
            Skipped::Name,
            Skipped::Link,
            Skipped::Link,
            Skipped::NotPlain,
            Skipped::Empty,
            Skipped::Content,
            Skipped::Sensitive,
            Skipped::Sensitive,
        ]
    );
    // The link, the hard link and the folder stay; the target is untouched.
    assert!(export.leftovers());
    drop(export);
    assert_eq!(
        fs::read_to_string(&outside).unwrap(),
        "outside the folder\n"
    );
    let left: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(left, ["hard.txt", "link.txt", "sub.txt"]);
}

#[test]
fn counts_and_sizes_are_bounded_and_cleanup_removes_only_its_files() {
    let project = Project::new();
    let mut export = ExportDir::create(project.root()).unwrap();
    let dir = export.path().to_path_buf();
    for i in 0..7 {
        fs::write(dir.join(format!("shot-{i}.png")), PNG).unwrap();
    }
    let got = export.collect();
    assert_eq!(got.files.len(), MAX_FILES);
    assert_eq!(got.skipped, [Skipped::TooMany, Skipped::TooMany]);
    assert_eq!(export.owned_count(), 7);
    assert!(!export.leftovers());
    drop(export);
    // The task folder and the shared parent are gone; the project stays.
    assert!(!project.0.join(ROOT_NAME).exists());
    assert!(project.0.is_dir());

    let mut export = ExportDir::create(project.root()).unwrap();
    let big = vec![b'a'; MAX_MEDIA_BYTES + 1];
    fs::write(export.path().join("big.txt"), big).unwrap();
    assert_eq!(export.collect().skipped, [Skipped::TooLarge]);
}

#[test]
fn a_linked_or_shared_delivery_parent_is_refused() {
    let project = Project::new();
    let elsewhere = project.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, project.0.join(ROOT_NAME)).unwrap();
    assert!(ExportDir::create(project.root()).is_err());
    fs::remove_file(project.0.join(ROOT_NAME)).unwrap();
    // Set the mode explicitly: a private umask would make it 0700.
    fs::create_dir(project.0.join(ROOT_NAME)).unwrap();
    fs::set_permissions(project.0.join(ROOT_NAME), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(ExportDir::create(project.root()).is_err());
    assert!(ExportDir::create("relative/path").is_err());
    // Two tasks get two different folders.
    fs::remove_dir(project.0.join(ROOT_NAME)).unwrap();
    let a = ExportDir::create(project.root()).unwrap();
    let b = ExportDir::create(project.root()).unwrap();
    assert_ne!(a.path(), b.path());
}

#[test]
fn files_older_than_the_folder_are_stale() {
    let project = Project::new();
    let mut export = ExportDir::create(project.root()).unwrap();
    export.created += 10;
    fs::write(export.path().join("old.png"), PNG).unwrap();
    assert_eq!(export.collect().skipped, [Skipped::Stale]);
}

#[test]
fn a_link_anywhere_on_the_project_path_fails_closed() {
    let project = Project::new();
    let real = project.0.join("real");
    fs::create_dir(&real).unwrap();
    symlink(&real, project.0.join("via")).unwrap();
    let through_link = project.0.join("via");
    assert!(ExportDir::create(through_link.to_str().unwrap()).is_err());
    let nested = project.0.join("via").join("deeper");
    assert!(ExportDir::create(nested.to_str().unwrap()).is_err());
    assert!(ExportDir::create(&format!("{}/../x", project.root())).is_err());
    assert!(!real.join(ROOT_NAME).exists());
}

#[test]
fn cleanup_keeps_what_it_did_not_make() {
    let project = Project::new();
    // A shared parent from before stays, even when empty.
    DirBuilder::new()
        .mode(0o700)
        .create(project.0.join(ROOT_NAME))
        .unwrap();
    let mut export = ExportDir::create(project.root()).unwrap();
    // A user's file moved in from elsewhere is older than the folder.
    let mine = project.0.join("mine.txt");
    fs::write(&mine, "user notes\n").unwrap();
    let moved = export.path().join("mine.txt");
    fs::rename(&mine, &moved).unwrap();
    export.created += 10;
    assert_eq!(export.collect().skipped, [Skipped::Stale]);
    assert!(export.leftovers());
    let dir = export.path().to_path_buf();
    drop(export);
    assert_eq!(fs::read_to_string(&moved).unwrap(), "user notes\n");
    fs::remove_file(&moved).unwrap();
    fs::remove_dir(&dir).unwrap();
    assert!(project.0.join(ROOT_NAME).is_dir());
}

#[test]
fn only_the_first_entries_are_looked_at() {
    let project = Project::new();
    let mut export = ExportDir::create(project.root()).unwrap();
    for i in 0..MAX_ENTRIES + 3 {
        fs::write(export.path().join(format!("junk-{i:03}.bin")), "x").unwrap();
    }
    let got = export.collect();
    assert!(got.files.is_empty());
    assert_eq!(got.skipped.len(), MAX_ENTRIES + 1);
    assert_eq!(got.skipped.last(), Some(&Skipped::TooMany));
    assert!(export.leftovers());
}
