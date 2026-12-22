//! The rows of the Conversations page, without AppKit: one per active
//! grant, each carrying its real identity (kind and alias). Search and
//! scope only choose which rows are shown; they never renumber or merge
//! grants, so an action on a shown row always reaches the grant it names.

use std::collections::HashMap;
use std::path::Path;

use crate::desktop::macos::access::grant_options::phone_command;
use crate::desktop::Profile;
use crate::redaction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Chat,
    Project,
}

/// Which grants the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    All,
    Chats,
    Projects,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::All, Scope::Chats, Scope::Projects];

    pub fn index(self) -> isize {
        match self {
            Scope::All => 0,
            Scope::Chats => 1,
            Scope::Projects => 2,
        }
    }

    pub fn at(index: isize) -> Scope {
        Scope::ALL
            .into_iter()
            .find(|s| s.index() == index)
            .unwrap_or_default()
    }

    fn admits(self, kind: Kind) -> bool {
        match self {
            Scope::All => true,
            Scope::Chats => kind == Kind::Chat,
            Scope::Projects => kind == Kind::Project,
        }
    }
}

/// The grant a row stands for: its kind, alias, the thread or project it
/// opens and the owner it belongs to. An alias alone is not enough, since a
/// later grant may reuse it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantKey {
    pub kind: Kind,
    pub alias: String,
    pub id: String,
    pub owner_tag: String,
}

/// The grant behind a button tag of the last render, if the tag is one.
pub fn key_at(keys: &[GrantKey], tag: isize) -> Option<&GrantKey> {
    usize::try_from(tag).ok().and_then(|i| keys.get(i))
}

/// True if `key` still names an active grant: same alias, same thread or
/// project, same owner, and not expired.
pub fn still_current(profile: &Profile, key: &GrantKey) -> bool {
    match key.kind {
        Kind::Chat => profile
            .active_grants()
            .into_iter()
            .any(|g| g.alias == key.alias && g.thread_id == key.id && g.owner_tag == key.owner_tag),
        Kind::Project => profile.active_project_grants().into_iter().any(|g| {
            g.alias == key.alias && g.project_id == key.id && g.owner_tag == key.owner_tag
        }),
    }
}

/// A desktop Codex link for the exact conversation in this row.
pub(super) fn codex_url(profile: &Profile, key: &GrantKey) -> Option<String> {
    if key.kind != Kind::Chat
        || !crate::platform::canonical_uuid(&key.id)
        || !still_current(profile, key)
    {
        return None;
    }
    Some(format!("codex://threads/{}", key.id))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: GrantKey,
    /// Conversation title or project name.
    pub title: String,
    /// The chat's folder; empty for a project.
    pub context: String,
    /// The shared project a chat's folder belongs to, if any. Only helps
    /// search find the chat; it grants nothing.
    pub project: Option<String>,
    pub label: Option<String>,
    pub text_replies: bool,
    /// Changes and delivered files come back (opted in, with text replies).
    pub results: bool,
    pub expires_ms: Option<u64>,
    /// Saved by an earlier version without its Codex account; it cannot be
    /// used until the owner reviews it on this Mac.
    pub needs_review: bool,
    /// What to send on the phone to switch here.
    pub command: String,
}

impl Row {
    /// Everything a search may match: title, folder or project, alias,
    /// nickname and the phone command. Lowercased.
    fn haystack(&self) -> String {
        format!(
            "{} {} {} {} {} {}",
            self.title,
            self.context,
            self.project.as_deref().unwrap_or_default(),
            self.key.alias,
            self.label.as_deref().unwrap_or_default(),
            self.command
        )
        .to_lowercase()
    }
}

/// Rows for the active (unexpired, current owner) grants only: chats first,
/// then projects, each in saved order. `titles` maps thread IDs to the
/// screened titles Codex reported.
pub fn rows(profile: &Profile, titles: &HashMap<String, String>) -> Vec<Row> {
    let english = profile.phone_english;
    let projects = profile.active_project_grants();
    let chats = profile.active_grants().into_iter().map(|g| {
        let folder = Path::new(&g.cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("/");
        Row {
            key: GrantKey {
                kind: Kind::Chat,
                alias: g.alias.clone(),
                id: g.thread_id.clone(),
                owner_tag: g.owner_tag.clone(),
            },
            title: titles
                .get(&g.thread_id)
                .cloned()
                .unwrap_or_else(|| g.alias.clone()),
            context: redaction::terminal_safe(folder, 40),
            project: projects
                .iter()
                .find(|p| p.root == g.cwd)
                .map(|p| p.name.clone()),
            label: g.label.clone(),
            text_replies: g.allow_text_reply,
            results: g.returns_results(),
            expires_ms: g.expires_ms,
            needs_review: g.needs_review(),
            command: phone_command(english, &g.alias),
        }
    });
    let projects = projects.iter().map(|g| Row {
        key: GrantKey {
            kind: Kind::Project,
            alias: g.alias.clone(),
            id: g.project_id.clone(),
            owner_tag: g.owner_tag.clone(),
        },
        title: g.name.clone(),
        context: String::new(),
        project: None,
        label: g.label.clone(),
        text_replies: g.allow_text_reply,
        results: g.returns_results(),
        expires_ms: g.expires_ms,
        needs_review: false,
        command: phone_command(english, &g.alias),
    });
    chats.chain(projects).collect()
}

/// The rows a query and scope show, in their original order. Every word of
/// the query must appear; case does not matter.
pub fn visible<'a>(rows: &'a [Row], query: &str, scope: Scope) -> Vec<&'a Row> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    rows.iter()
        .filter(|r| scope.admits(r.key.kind))
        .filter(|r| {
            let hay = r.haystack();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}

/// Grant counts for the scope control. They count grants, not matches, and
/// never include the safe chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub all: usize,
    pub chats: usize,
    pub projects: usize,
}

impl Counts {
    pub fn of(rows: &[Row]) -> Counts {
        let chats = rows.iter().filter(|r| r.key.kind == Kind::Chat).count();
        Counts {
            all: rows.len(),
            chats,
            projects: rows.len() - chats,
        }
    }

    pub fn get(&self, scope: Scope) -> usize {
        match scope {
            Scope::All => self.all,
            Scope::Chats => self.chats,
            Scope::Projects => self.projects,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::profile::{BindingMeta, Grant, ProjectGrant};
    use crate::platform;
    use crate::wechat::checkpoint::owner_tag;

    fn profile() -> Profile {
        let mut p = Profile {
            binding: Some(BindingMeta {
                bot: "bot-im-bot".into(),
                owner: "owner@fake".into(),
                paired_ms: 1,
                base: None,
                chat: None,
                chat_since_ms: 0,
            }),
            ..Profile::default()
        };
        let tag = owner_tag("bot-im-bot", "owner@fake");
        let chat = |alias: &str, label: Option<&str>, expires_ms: Option<u64>| Grant {
            results: false,
            alias: alias.into(),
            thread_id: format!("thread-{alias}"),
            cwd: if alias == "notice" {
                "/work/shop".into()
            } else {
                format!("/work/{alias}-folder")
            },
            allow_text_reply: alias != "notice",
            generation: 0,
            owner_tag: tag.clone(),
            label: label.map(str::to_owned),
            expires_ms,
            codex_account: None,
        };
        let past = platform::now_ms() - 1_000;
        let later = platform::now_ms() + 86_400_000;
        p.grants = vec![
            chat("checkout", Some("结算"), None),
            chat("gone", None, Some(past)),
            chat("notice", None, Some(later)),
        ];
        p.project_grants = vec![ProjectGrant {
            results: false,
            alias: "shop".into(),
            project_id: "p1".into(),
            root: "/work/shop".into(),
            name: "商城".into(),
            allow_text_reply: false,
            generation: 0,
            owner_tag: tag,
            codex_account: "acct".into(),
            label: None,
            expires_ms: None,
        }];
        p
    }

    fn titles() -> HashMap<String, String> {
        HashMap::from([("thread-checkout".to_owned(), "结算页交互".to_owned())])
    }

    fn aliases(rows: &[&Row]) -> Vec<String> {
        rows.iter().map(|r| r.key.alias.clone()).collect()
    }

    #[test]
    fn codex_link_uses_the_current_local_conversation_only() {
        let mut profile = profile();
        let id = "11111111-1111-4111-8111-111111111111";
        profile.grants[0].thread_id = id.into();
        let list = rows(&profile, &titles());
        let chat = &list[0].key;
        assert_eq!(
            codex_url(&profile, chat),
            Some(format!("codex://threads/{id}"))
        );
        assert_eq!(codex_url(&profile, &list[1].key), None);
        assert_eq!(codex_url(&profile, &list[2].key), None);
        profile.grants[0].owner_tag.clear();
        assert_eq!(codex_url(&profile, chat), None);
    }

    #[test]
    fn only_active_grants_become_rows_with_their_identity() {
        let rows = rows(&profile(), &titles());
        let all: Vec<&Row> = rows.iter().collect();
        assert_eq!(aliases(&all), ["checkout", "notice", "shop"]);
        assert_eq!(rows[0].title, "结算页交互");
        assert_eq!(rows[0].command, "切到 checkout");
        assert_eq!(rows[1].title, "notice", "no Codex title: the alias");
        assert_eq!(rows[2].key.kind, Kind::Project);
    }

    #[test]
    fn search_and_scope_hide_rows_but_keep_identity() {
        let rows = rows(&profile(), &titles());
        // By nickname, title, folder, alias or project name.
        for query in ["结算", "交互", "checkout-folder", "CHECKOUT"] {
            assert_eq!(
                aliases(&visible(&rows, query, Scope::All)),
                ["checkout"],
                "{query}"
            );
        }
        assert_eq!(aliases(&visible(&rows, "商城", Scope::Projects)), ["shop"]);
        assert_eq!(aliases(&visible(&rows, "", Scope::Projects)), ["shop"]);
        assert_eq!(
            aliases(&visible(&rows, "", Scope::Chats)),
            ["checkout", "notice"]
        );
        assert!(visible(&rows, "结算", Scope::Projects).is_empty());
        // A hidden row never shifts another row's grant.
        let shown = visible(&rows, "notice", Scope::All);
        assert_eq!(shown[0].key.alias, "notice");
        assert_eq!(shown[0].key.id, "thread-notice");
    }

    #[test]
    fn a_chat_in_a_shared_project_is_found_by_the_project_name() {
        let rows = rows(&profile(), &titles());
        // "notice" lives in the shop project's folder.
        assert_eq!(aliases(&visible(&rows, "商城", Scope::Chats)), ["notice"]);
        assert_eq!(
            aliases(&visible(&rows, "商城", Scope::All)),
            ["notice", "shop"]
        );
        assert_eq!(rows[0].project, None);
    }

    #[test]
    fn button_tags_only_name_drawn_rows() {
        let rows = rows(&profile(), &titles());
        let keys: Vec<GrantKey> = rows.iter().map(|r| r.key.clone()).collect();
        assert_eq!(key_at(&keys, 0).map(|k| k.alias.as_str()), Some("checkout"));
        assert_eq!(key_at(&keys, 2).map(|k| k.alias.as_str()), Some("shop"));
        for tag in [-1, 3, 15, 1000, isize::MIN, isize::MAX] {
            assert_eq!(key_at(&keys, tag), None, "{tag}");
        }
    }

    #[test]
    fn a_drawn_row_acts_only_while_its_exact_grant_lives() {
        let p = profile();
        let rows = rows(&p, &titles());
        for row in &rows {
            assert!(still_current(&p, &row.key), "{:?}", row.key);
        }
        let key = rows[0].key.clone();
        // The alias now names another conversation.
        let mut reused = p.clone();
        reused.grants[0].thread_id = "thread-other".into();
        assert!(!still_current(&reused, &key));
        // The grant ended.
        let mut ended = p.clone();
        ended.grants[0].expires_ms = Some(1);
        assert!(!still_current(&ended, &key));
        // Revoked.
        let mut revoked = p.clone();
        revoked.grants.remove(0);
        assert!(!still_current(&revoked, &key));
        // Another owner paired.
        let mut other = p.clone();
        other.binding.as_mut().unwrap().owner = "someone@fake".into();
        assert!(!still_current(&other, &key));
        // A project key never matches a chat with the same alias.
        let mut project_key = key;
        project_key.kind = Kind::Project;
        assert!(!still_current(&p, &project_key));
    }

    #[test]
    fn counts_are_grants_not_matches() {
        let rows = rows(&profile(), &titles());
        let counts = Counts::of(&rows);
        assert_eq!((counts.all, counts.chats, counts.projects), (3, 2, 1));
        assert_eq!(counts.get(Scope::Projects), 1);
        for scope in Scope::ALL {
            assert_eq!(Scope::at(scope.index()), scope);
        }
        assert_eq!(Scope::at(9), Scope::All);
    }

    #[test]
    fn the_phone_language_picks_the_command() {
        let mut p = profile();
        p.phone_english = true;
        let rows = rows(&p, &titles());
        assert_eq!(rows[0].command, "switch to checkout");
        assert_eq!(rows[2].command, "switch to shop");
    }
}
