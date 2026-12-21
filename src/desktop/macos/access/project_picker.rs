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
use super::picker::{Choice, Request, Terms};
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
            let mut context = format!(
                "{folder}  ·  {} {}",
                count_label(p.conversations),
                tr("conversations")
            );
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

fn count_label(n: Option<usize>) -> String {
    match n {
        None => "?".to_owned(),
        Some(n) if n >= COUNT_CAP => format!("{COUNT_CAP}+"),
        Some(n) => n.to_string(),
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
            self.alert(
                "Project limit reached",
                "Revoke one of the 8 projects to add another.",
                false,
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
                self.alert("Could not load projects", e, false);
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
            self.alert(
                "No projects to add",
                "Only Codex projects with exactly one local folder that does not overlap another project can be shared. Already granted projects are hidden.",
                false,
            );
            return;
        }
        self.project_dialog(catalog, &before);
    }

    fn project_dialog(&self, catalog: ProjectCatalog, before: &Profile) {
        let mut intro =
            tr("WeChat can open, continue and start chats in this project, including chats created later.").to_owned();
        if catalog.skipped > 0 {
            intro.push_str(&format!(
                " {} {}",
                catalog.skipped,
                tr("projects are not offered because they have several, remote, moved or overlapping folders.")
            ));
        }
        let request = Request {
            title: "Share a project",
            intro,
            search: "Search by project or folder name",
            note: "Includes FUTURE chats in this folder, each with its own tools and write permissions. Status only still runs the task.",
            choices: project_choices(&catalog.projects, before),
        };
        let projects = &catalog.projects;
        let taken = before.taken_aliases();
        let picked = self.pick(request, |i, draft| {
            Terms::read(draft, &before.available_alias(&projects[i].name), &taken)
        });
        let Some((index, terms)) = picked else {
            return;
        };
        let choice = &projects[index];
        let mut description = format!(
            "{}  ({})\n{}\n{} {}\n\n{}\n\n{}\n\n{}",
            choice.name,
            id_tail(&choice.id),
            redaction::terminal_safe(&choice.root, 260),
            count_label(choice.conversations),
            tr("current conversations"),
            terms.summary(),
            tr("FUTURE conversations in this folder will be reachable too. Every conversation keeps its full Codex permissions, including any tools and file writes. Status-only mode still runs the task."),
            tr("WeChat can also create new read-only conversations here and rename conversations after a confirmation."),
        );
        let overlapping = before.overlapping_grants(&choice.root);
        if !overlapping.is_empty() {
            description.push_str("\n\n");
            description.push_str(tr(
                "Individually shared conversations in this folder keep their own reply mode:",
            ));
            for g in overlapping {
                let mode = if g.allow_text_reply {
                    "Filtered replies"
                } else {
                    "Status only"
                };
                description.push_str(&format!("\n/use {}  ·  {}", g.alias, tr(mode)));
            }
        }
        self.change_access(before, "Share this project?", &description, |store| {
            let project = NewProject {
                id: &choice.id,
                root: &choice.root,
                name: &choice.name,
                codex_account: &catalog.account,
            };
            store.add_project_grant(&terms.alias, &project, terms.text_replies, &terms.options)
        });
    }

    /// Phone replies in English or Chinese. A running worker reconnects to apply it.
    pub(in crate::desktop::macos) fn toggle_phone_english(&self) {
        let before = self.meta();
        let running = self.worker_running();
        if running
            && !self.alert(
                "Change the WeChat reply language?",
                "Continuing reconnects WeChat, clears /use and may interrupt pending replies.",
                true,
            )
        {
            return;
        }
        if running {
            self.stop_worker();
        }
        let result = self.core().desktop.set_phone_english(!before.phone_english);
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
            self.alert(
                "Access changed",
                "Review the current settings and try again.",
                false,
            );
            return;
        };
        let mut details = format!(
            "{} · {}\n/use {}\n\n{}",
            grant.name,
            redaction::terminal_safe(&grant.root, 260),
            grant.alias,
            tr("WeChat will lose access to this project's conversations. Tasks already submitted to Codex can still run.")
        );
        let surviving = before.overlapping_grants(&grant.root);
        if !surviving.is_empty() {
            details.push_str("\n\n");
            details.push_str(tr(
                "These individually shared conversations in the same folder stay reachable:",
            ));
            for g in surviving {
                details.push_str(&format!("\n/use {}", g.alias));
            }
        }
        details.push_str(&crate::desktop::macos::access::projects::remaining_access(
            &before,
            None,
            Some(alias),
        ));
        let alias = grant.alias.clone();
        self.change_access(&before, "Revoke project access?", &details, |store| {
            store.revoke_project_grant(&alias)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{count_label, project_choices, Profile, ProjectChoice};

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
    }
}
