//! Grant and revoke whole Codex projects. Separate from individual
//! conversation grants, with an explicit review of everything it opens.

use std::sync::{Arc, Mutex};
use std::thread;

use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSAlert, NSView};
use objc2_foundation::NSString;

use crate::codex::projects::{
    list_projects, list_threads_in, project_thread_ok, read_account_tag, root_is_unique,
};
use crate::codex::Connection;
use crate::desktop::{self, NewProject, Profile};
use crate::gateway::config;
use crate::redaction;

use super::grant_options::{self, OptionFields};
use super::projects::{alias_field, replies_checkbox};
use super::search::Entry;
use crate::desktop::macos::{ns, tr, window::rect, Controller, FIRST_BUTTON, STATE_ON};

/// Projects with more conversations are shown as "200+".
const COUNT_CAP: usize = 200;

#[derive(Clone)]
pub(in crate::desktop::macos) struct ProjectChoice {
    id: String,
    name: String,
    root: String,
    conversations: usize,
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
    for p in &all {
        let Some(root) = p.single_root(&config::real_canon).map(str::to_owned) else {
            skipped += 1;
            continue;
        };
        if !root_is_unique(&all, &p.id, &root) {
            skipped += 1;
            continue;
        }
        let mut conversations = 0;
        let counted = list_threads_in(&conn, &root, |t| {
            if project_thread_ok(t, &p.id, &root, true) {
                conversations += 1;
            }
            conversations < COUNT_CAP
        });
        if counted.is_err() {
            return Err("Could not list Codex conversations.");
        }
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

/// Unique, numbered labels. Projects sharing a display name also show their
/// folder name and an ID suffix, so the choice and the review stay unambiguous.
fn choice_labels(projects: &[ProjectChoice]) -> Vec<String> {
    projects
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let twins = projects.iter().filter(|q| q.name == p.name).count() > 1;
            let mut label = format!(
                "{} · {} · {} {}",
                i + 1,
                p.name,
                count_label(p.conversations),
                tr("conversations")
            );
            if twins {
                let suffix: String =
                    p.id.chars()
                        .rev()
                        .take(6)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                label.push_str(&format!("  ({} · {suffix})", folder_name(&p.root)));
            }
            label
        })
        .collect()
}

fn count_label(n: usize) -> String {
    if n >= COUNT_CAP {
        format!("{COUNT_CAP}+")
    } else {
        n.to_string()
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
        let mtm = self.mtm();
        let height = 166. + super::grant_options::ROW_HEIGHT;
        let view = NSView::initWithFrame(mtm.alloc(), rect(0., 0., 460., height));
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&ns("Share a Codex project"));
        let mut intro = tr("WeChat can list, continue and create conversations in the project you choose. By default WeChat receives status only.").to_owned();
        if catalog.skipped > 0 {
            intro.push_str(&format!(
                "\n\n{} {}",
                catalog.skipped,
                tr("projects are not offered because they have several, remote, moved or overlapping folders.")
            ));
        }
        alert.setInformativeText(&NSString::from_str(&intro));
        let review = alert.addButtonWithTitle(&ns("Review"));
        alert.addButtonWithTitle(&ns("Cancel"));
        let labels = choice_labels(&catalog.projects);
        let entries = catalog
            .projects
            .iter()
            .zip(&labels)
            .map(|(p, label)| Entry {
                label: label.clone(),
                haystack: format!("{label} {}", folder_name(&p.root)),
            })
            .collect();
        let below = self.install_picker(
            &view,
            height,
            entries,
            "Search by project or folder name",
            review,
        );
        let alias = alias_field(mtm, below - 26.);
        let text_replies = replies_checkbox(mtm, below - 58.);
        let options = OptionFields::new(mtm, below - 90.);
        view.addSubview(&alias);
        view.addSubview(&text_replies);
        options.add_to(&view);
        alert.setAccessoryView(Some(&view));
        let action = self.run_modal(&alert);
        let choice = self.take_picker_choice();
        if action != FIRST_BUTTON {
            return;
        }
        let Some((choice, label)) =
            choice.and_then(|i| Some((catalog.projects.get(i)?.clone(), labels.get(i)?.clone())))
        else {
            return;
        };
        let typed = alias.stringValue().to_string().trim().to_owned();
        let name = if typed.is_empty() {
            before.available_alias(&choice.name)
        } else {
            typed
        };
        if !config::valid_alias(&name)
            || name == desktop::SAFE_ALIAS
            || before.taken_aliases().contains(&name.as_str())
        {
            self.alert("Choose another alias", "Use a unique alias starting with a lowercase letter. Leave it empty for an automatic suggestion.", false);
            return;
        }
        let options = match options.read() {
            Ok(options) => options,
            Err(why) => {
                self.alert("Choose another nickname", why, false);
                return;
            }
        };
        let text = text_replies.state() == STATE_ON;
        let mode = if text {
            "Filtered text replies"
        } else {
            "Status only"
        };
        let mut description = format!(
            "{}\n{}\n{} {}\n\n/use {name}  ·  {}\n\n{}\n\n{}",
            label,
            redaction::terminal_safe(&choice.root, 260),
            count_label(choice.conversations),
            tr("current conversations"),
            tr(mode),
            tr("FUTURE conversations in this folder will be reachable too. Every conversation keeps its full Codex permissions, including any tools and file writes. Status-only mode still runs the task."),
            tr("WeChat can also create new read-only conversations here and rename conversations after a confirmation."),
        );
        if let Some(summary) =
            grant_options::grant_note(options.label.as_deref(), options.expires_ms)
        {
            description.push_str(&format!("\n\n{summary}"));
        }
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
        let account = catalog.account.clone();
        self.change_access(before, "Share this project?", &description, |store| {
            let project = NewProject {
                id: &choice.id,
                root: &choice.root,
                name: &choice.name,
                codex_account: &account,
            };
            store.add_project_grant(&name, &project, text, &options)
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
    use super::{choice_labels, count_label, ProjectChoice};

    #[test]
    fn duplicate_project_names_stay_distinct() {
        let p = |id: &str, name: &str, root: &str| ProjectChoice {
            id: id.into(),
            name: name.into(),
            root: root.into(),
            conversations: 1,
        };
        let labels = choice_labels(&[
            p("proj-aaaaaa111111", "site", "/w/one/site"),
            p("proj-bbbbbb222222", "site", "/w/two/site-old"),
            p("proj-cccccc333333", "docs", "/w/docs"),
        ]);
        assert!(labels[0].contains("site") && labels[0].contains("111111"));
        assert!(labels[1].contains("site-old") && labels[1].contains("222222"));
        assert!(!labels[2].contains("333333"), "unique names stay short");
        assert_ne!(labels[0], labels[1]);
    }

    #[test]
    fn counts_are_capped() {
        assert_eq!(count_label(3), "3");
        assert_eq!(count_label(200), "200+");
    }
}
