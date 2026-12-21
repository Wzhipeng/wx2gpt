//! Grant and revoke whole Codex projects. Separate from individual
//! conversation grants, with an explicit review of everything it opens.

use std::sync::{Arc, Mutex};
use std::thread;

use objc2::DefinedClass;

use crate::codex::projects::{
    list_projects, list_threads_in, project_thread_ok, read_account_tag, root_is_unique,
};
use crate::codex::{Connection, LIST_WAIT};
use crate::desktop::{self, NewProject, Profile};
use crate::gateway::config;
use crate::redaction;

use super::grant_options::id_tail;
use super::picker::{Choice, Request, Reviewed, Terms};
use super::{impact, sheets};
use crate::desktop::macos::localization::{english, say};
use crate::desktop::macos::sheet::{Answer, Intent, Sheet, Tone};
use crate::desktop::macos::{tr, Controller};

/// Projects with more conversations are shown as "200+".
const COUNT_CAP: usize = 200;
/// Counting is best effort: all projects share one wait, and a project
/// whose count is not known in time shows "?".
const COUNT_WAIT: std::time::Duration = LIST_WAIT;

#[derive(Clone)]
pub(in crate::desktop::macos) struct ProjectChoice {
    id: String,
    name: String,
    root: String,
    /// None if Codex could not count them in time.
    conversations: Option<usize>,
}

pub(in crate::desktop::macos) struct ProjectCatalog {
    account: String,
    projects: Vec<ProjectChoice>,
    /// Projects left out because of several, remote, moved or overlapping folders.
    skipped: usize,
}

type CatalogResult = Result<ProjectCatalog, &'static str>;

pub(in crate::desktop::macos) struct ProjectSlot {
    profile: Profile,
    result: Arc<Mutex<Option<CatalogResult>>>,
}

/// Local projects with exactly one canonical, non-overlapping root.
fn load_projects() -> CatalogResult {
    let conn = Connection::spawn(false).map_err(|_| "Codex is unavailable")?;
    let account = match read_account_tag(&conn) {
        Ok(Some(tag)) => tag,
        _ => return Err("Could not confirm the Codex account and workspace."),
    };
    let all = list_projects(&conn).map_err(|_| "Could not list Codex projects.")?;
    let mut projects = Vec::new();
    let mut skipped = 0;
    let deadline = std::time::Instant::now() + COUNT_WAIT;
    for p in &all {
        let Some(root) = p.single_root(&config::real_canon).map(str::to_owned) else {
            skipped += 1;
            continue;
        };
        if !root_is_unique(&all, &p.id, &root) {
            skipped += 1;
            continue;
        }
        let mut counted = 0;
        let complete = list_threads_in(&conn, &root, deadline, |t| {
            if project_thread_ok(t, &p.id, &root) {
                counted += 1;
            }
            counted < COUNT_CAP
        });
        let conversations = matches!(complete, Ok(true)).then_some(counted);
        projects.push(ProjectChoice {
            id: p.id.clone(),
            // A name that failed screening is never resurfaced, not even via the folder.
            name: if p.name.is_empty() {
                "project".to_owned()
            } else {
                p.name.clone()
            },
            root,
            conversations,
        });
    }
    Ok(ProjectCatalog {
        account,
        projects,
        skipped,
    })
}

fn folder_name(root: &str) -> String {
    std::path::Path::new(root)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| redaction::terminal_safe(s, 40))
        .unwrap_or_default()
}

/// The picker entries. The second line gives the folder and the number of
/// chats; projects sharing a name also show the end of their ID.
fn project_choices(projects: &[ProjectChoice], profile: &Profile) -> Vec<Choice> {
    projects
        .iter()
        .map(|p| {
            let folder = folder_name(&p.root);
            let mut context = format!("{folder}  ·  {}", chats_label(p.conversations));
            if projects.iter().filter(|q| q.name == p.name).count() > 1 {
                context.push_str(&format!("  ·  {}", id_tail(&p.id)));
            }
            Choice {
                title: p.name.clone(),
                haystack: format!("{} {folder}", p.name),
                context,
                alias: profile.available_alias(&p.name),
            }
        })
        .collect()
}

/// What the share review shows about one project.
fn project_review<'a>(choice: &'a ProjectChoice, before: &Profile) -> sheets::ProjectReview<'a> {
    sheets::ProjectReview {
        name: &choice.name,
        id: &choice.id,
        root: &choice.root,
        count: count_label(choice.conversations),
        // Grants waiting for a review are listed too: a status-only one
        // still keeps its chat at status only inside the project.
        overlapping: before
            .overlapping_grants(&choice.root)
            .into_iter()
            .map(impact::Line::grant)
            .collect(),
    }
}

fn count_label(n: Option<usize>) -> String {
    match n {
        None => "?".to_owned(),
        Some(n) if n >= COUNT_CAP => format!("{COUNT_CAP}+"),
        Some(n) => n.to_string(),
    }
}

fn chats_label(n: Option<usize>) -> String {
    chats_text(n, english())
}

/// "1 chat", "3 chats", "200+ chats"; "3 个会话" in Chinese.
fn chats_text(n: Option<usize>, english: bool) -> String {
    let count = count_label(n);
    match (english, n) {
        (false, _) => format!("{count} 个会话"),
        (true, Some(1)) => "1 chat".to_owned(),
        (true, _) => format!("{count} chats"),
    }
}

impl Controller {
    pub(in crate::desktop::macos) fn begin_project_grant(&self) {
        let profile = self.meta();
        if profile.binding.is_none()
            || self.core().project_catalog.is_some()
            || self.ivars().in_modal.get()
        {
            return;
        }
        if profile.active_project_grants().len() >= desktop::MAX_PROJECT_GRANTS {
            self.inform(
                Tone::Info,
                say("All 8 project shares are in use", "8 个项目共享已用完"),
                say(
                    "Stop sharing a project on the Conversations page to share another.",
                    "请先在「会话」页面停止共享一个项目，再共享新的。",
                ),
                "",
            );
            return;
        }
        let result = Arc::new(Mutex::new(None));
        self.core_mut().project_catalog = Some(ProjectSlot {
            profile,
            result: result.clone(),
        });
        thread::spawn(move || {
            let catalog = load_projects();
            *crate::platform::lock(&result) = Some(catalog);
        });
        self.refresh_menu(true);
    }

    pub(in crate::desktop::macos) fn poll_project_catalog(&self) {
        let Some(result) = self
            .core()
            .project_catalog
            .as_ref()
            .and_then(|slot| crate::platform::lock(&slot.result).take())
        else {
            return;
        };
        let Some(slot) = self.core_mut().project_catalog.take() else {
            return;
        };
        self.refresh_menu(true);
        let before = slot.profile;
        if !before.same_access(&self.meta()) {
            return;
        }
        let mut catalog = match result {
            Ok(c) => c,
            Err(e) => {
                if self.codex_unreadable(
                    say("Could not read Codex projects", "无法读取 Codex 项目"),
                    e,
                ) {
                    self.begin_project_grant();
                }
                return;
            }
        };
        let granted = before.active_project_grants();
        catalog.projects.retain(|p| {
            !granted
                .iter()
                .any(|g| g.project_id == p.id || g.root == p.root)
        });
        if catalog.projects.is_empty() {
            self.inform(
                Tone::Info,
                say("No projects to share", "没有可共享的项目"),
                say(
                    "A project needs one local folder that overlaps no other.",
                    "项目需只有一个本地目录，且不与其他项目重叠。",
                ),
                say(
                    "Projects already shared are not listed.",
                    "已共享的项目不会列出。",
                ),
            );
            return;
        }
        self.project_dialog(catalog, &before);
    }

    fn project_dialog(&self, catalog: ProjectCatalog, before: &Profile) {
        let mut intro =
            tr("Includes current and future chats. WeChat can start new ones.").to_owned();
        if catalog.skipped > 0 {
            intro.push_str(&format!(
                " {} {}",
                catalog.skipped,
                tr("projects hidden: several, remote, moved or overlapping folders.")
            ));
        }
        let request = Request {
            title: "Share a project",
            intro,
            search: "Search by project or folder name",
            note: "Includes future chats, each with its own permissions.",
            choices: project_choices(&catalog.projects, before),
        };
        let projects = &catalog.projects;
        let taken = before.taken_aliases();
        let picked = self.pick(request, |i, draft| {
            let terms = match Terms::read(draft, &before.available_alias(&projects[i].name), &taken)
            {
                Ok(terms) => terms,
                Err(why) => return Reviewed::Refuse(why),
            };
            match self.review_sheet(sheets::share_project(
                &project_review(&projects[i], before),
                &terms,
                before.phone_english,
            )) {
                Answer::Primary => Reviewed::Accept(terms),
                _ => Reviewed::Back,
            }
        });
        let Some((index, terms)) = picked else {
            return;
        };
        let choice = &projects[index];
        self.apply_access(before, |store| {
            let project = NewProject {
                id: &choice.id,
                root: &choice.root,
                name: &choice.name,
                codex_account: &catalog.account,
            };
            store.add_project_grant(&terms.alias, &project, terms.text_replies, &terms.options)
        });
    }

    /// Phone replies in English or Chinese. Only a running connection
    /// needs a reconnect, so only then is there anything to confirm.
    pub(in crate::desktop::macos) fn toggle_phone_english(&self) {
        let before = self.meta();
        let english = !before.phone_english;
        let running = self.worker_running();
        if running {
            let language = if english { "English" } else { "简体中文" };
            let sheet = Sheet::new(sheets::fill(
                say("Reply on WeChat in {}?", "微信回复改为{}？"),
                language,
            ))
            .subtitle(say(
                "Only WeChat replies change. This window keeps its own language.",
                "只更改微信中的回复语言，此窗口的语言不变。",
            ))
            .callout(
                Tone::Warning,
                say("WeChat reconnects", "微信将重新连接"),
                sheets::reconnect_note(),
            )
            .safe(say("Cancel", "取消"))
            .primary(
                say("Switch and Reconnect", "切换并重新连接"),
                Intent::Confirm,
            );
            if self.show(sheet) != Answer::Primary {
                self.refresh_menu(true);
                return;
            }
            self.stop_worker();
        }
        let result = self.core().desktop.set_phone_english(english);
        self.report(result);
        if running {
            self.start_worker();
        }
        self.refresh_menu(true);
    }

    pub(in crate::desktop::macos) fn revoke_project(&self, alias: &str) {
        let before = self.meta();
        let Some(grant) = before
            .active_project_grants()
            .into_iter()
            .find(|g| g.alias == alias)
            .cloned()
        else {
            self.access_changed();
            return;
        };
        let impact = impact::project_revoke(&before, &grant);
        let left = impact::remaining(&before, None, Some(alias));
        let alias = grant.alias.clone();
        self.change_access(
            &before,
            sheets::revoke_project(&grant, &impact, &left),
            |store| store.revoke_project_grant(&alias),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{chats_text, count_label, project_choices, Profile, ProjectChoice};

    #[test]
    fn duplicate_project_names_stay_distinct() {
        let p = |id: &str, name: &str, root: &str| ProjectChoice {
            id: id.into(),
            name: name.into(),
            root: root.into(),
            conversations: Some(1),
        };
        let choices = project_choices(
            &[
                p("proj-aaaaaa111111", "site", "/w/one/site"),
                p("proj-bbbbbb222222", "site", "/w/two/site-old"),
                p("proj-cccccc333333", "docs", "/w/docs"),
            ],
            &Profile::default(),
        );
        assert!(choices[0].context.contains("site") && choices[0].context.contains("111111"));
        assert!(choices[1].context.contains("site-old") && choices[1].context.contains("222222"));
        assert!(
            !choices[2].context.contains("333333"),
            "unique names stay short"
        );
        assert_ne!(choices[0].context, choices[1].context);
        assert!(
            choices[1].haystack.contains("site-old"),
            "folders are searchable"
        );
        assert_eq!(choices[2].alias, "docs");
    }

    #[test]
    fn counts_are_capped_and_may_be_unknown() {
        assert_eq!(count_label(Some(3)), "3");
        assert_eq!(count_label(Some(200)), "200+");
        assert_eq!(count_label(None), "?");
        assert_eq!(chats_text(Some(1), true), "1 chat");
        assert_eq!(chats_text(Some(2), true), "2 chats");
        assert_eq!(chats_text(None, true), "? chats");
        assert_eq!(chats_text(Some(1), false), "1 个会话");
    }
}
