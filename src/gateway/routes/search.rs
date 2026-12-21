//! Finding a project's conversations by name beyond the listed newest 200.
//! Codex is asked for that folder with its title search (`searchTerm`),
//! and every entry is still checked here, so a server that ignores the
//! filter is only slower. The work is bounded: a fixed number of matches,
//! the index page budget, and a total wait in which every page gets only
//! the time left. Anything cut short says so and never selects by itself.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::codex::projects::{self, project_thread_ok, safe_title};
use crate::codex::{self, Connection};
use crate::gateway::copy::NotSent;
use crate::gateway::phone::{catalog_key, ThreadRef};
use crate::gateway::{Gateway, ProjectRoute};

/// Conversations offered for one name; more makes the result partial.
pub(in crate::gateway) const MAX_FOUND: usize = 10;
/// Total time one search may wait for Codex.
const SEARCH_WAIT: Duration = Duration::from_secs(20);

/// What a project search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) struct Matches {
    pub threads: Vec<ThreadRef>,
    /// More may exist: too many matches, the page budget or the deadline.
    pub partial: bool,
}

/// Collects matching conversations of one project from index entries.
pub(in crate::gateway) struct ThreadSearch<'a> {
    project: &'a ProjectRoute,
    query: String,
    seen: HashSet<String>,
    threads: Vec<ThreadRef>,
    partial: bool,
}

impl<'a> ThreadSearch<'a> {
    pub fn new(project: &'a ProjectRoute, query: &str) -> ThreadSearch<'a> {
        ThreadSearch {
            project,
            query: catalog_key(query),
            seen: HashSet::new(),
            threads: Vec::new(),
            partial: false,
        }
    }

    /// One index entry. `titled` says whether this conversation may show
    /// its title at all (status-only ones never match by name). Returns
    /// false to stop.
    pub fn visit(&mut self, t: &Value, titled: impl Fn(&str) -> bool) -> bool {
        let Some(id) = t.get("id").and_then(Value::as_str) else {
            return true;
        };
        if !project_thread_ok(t, &self.project.project_id, &self.project.root)
            || !titled(id)
            || self.seen.contains(id)
        {
            return true;
        }
        let Some(title) = safe_title(t) else {
            return true;
        };
        if self.query.is_empty() || !catalog_key(&title).contains(&self.query) {
            return true;
        }
        if self.threads.len() == MAX_FOUND {
            self.partial = true;
            return false;
        }
        self.seen.insert(id.to_owned());
        self.threads.push(ThreadRef {
            project: self.project.alias.clone(),
            thread_id: id.to_owned(),
            title,
        });
        true
    }

    /// The matches, with equal titles told apart. `complete` is false when
    /// the page budget or the wait ran out.
    pub fn finish(mut self, complete: bool) -> Matches {
        let mut titles: Vec<String> = self.threads.iter().map(|t| t.title.clone()).collect();
        projects::disambiguate(&mut titles);
        for (thread, title) in self.threads.iter_mut().zip(titles) {
            thread.title = title;
        }
        Matches {
            threads: self.threads,
            partial: self.partial || !complete,
        }
    }
}

impl Gateway {
    /// The project's conversations whose title contains `query`, searched
    /// in Codex rather than in the newest-200 listing. The project is
    /// checked after the search, so a change meanwhile discards it.
    pub(in crate::gateway) fn search_project_threads(
        &self,
        p: &ProjectRoute,
        query: &str,
    ) -> Result<Matches, NotSent> {
        let conn = Connection::spawn(false).map_err(|_| NotSent::CodexUnavailable)?;
        self.track(&conn);
        let mut search = ThreadSearch::new(p, query);
        let filters = json!({ "cwd": p.root, "searchTerm": query });
        let deadline = Instant::now() + SEARCH_WAIT;
        let complete = codex::list_index_where(&conn, &filters, deadline, |t| {
            search.visit(t, |id| self.thread_text_allowed(p, id))
        })
        .map_err(|_| NotSent::ListFailed)?;
        self.verify_project(&conn, p)?;
        Ok(search.finish(complete))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shop() -> ProjectRoute {
        ProjectRoute {
            deliver_results: false,
            alias: "shop".into(),
            project_id: "22222222-2222-4222-8222-222222222222".into(),
            root: "/w/shop".into(),
            name: "商城".into(),
            label: None,
            allow_text_reply: true,
            codex_account: "acct".into(),
        }
    }

    fn id(n: usize) -> String {
        format!("33333333-3333-4333-8333-{n:012}")
    }

    /// Conversation #n of a 2000-conversation project, as the index lists it.
    fn entry(n: usize) -> Value {
        json!({"id": id(n), "cwd": "/w/shop", "projectId": null, "source": "vscode",
            "name": format!("退款 #{n}"), "ephemeral": false})
    }

    /// Feeds the whole index, as a server that ignores the filters would.
    fn search_all(query: &str, titled: impl Fn(&str) -> bool) -> Matches {
        let p = shop();
        let mut s = ThreadSearch::new(&p, query);
        for n in 0..2000 {
            if !s.visit(&entry(n), &titled) {
                break;
            }
        }
        s.finish(true)
    }

    #[test]
    fn older_conversations_are_found_by_name() {
        for n in [201, 250, 1999] {
            let found = search_all(&format!("退款 #{n}"), |_| true);
            assert_eq!(found.threads.len(), 1, "#{n}");
            assert_eq!(found.threads[0].thread_id, id(n));
            assert!(!found.partial);
        }
    }

    /// Equal titles on both sides of the newest-200 window are both found,
    /// numbered apart for display but searchable by the shared title.
    #[test]
    fn equal_titles_across_the_window_are_all_found() {
        let p = shop();
        let mut s = ThreadSearch::new(&p, "同名验收");
        for n in 0..250 {
            let mut t = entry(n);
            if n == 1 || n == 219 {
                t["name"] = json!("同名验收");
            }
            assert!(s.visit(&t, |_| true));
        }
        let found = s.finish(true);
        let titles: Vec<&str> = found.threads.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["同名验收", "同名验收 (2)"]);
        assert!(found
            .threads
            .iter()
            .all(|t| crate::gateway::phone::base_title(&t.title) == "同名验收"));
        assert!(!found.partial);
    }

    #[test]
    fn many_matches_are_cut_and_marked_partial() {
        let found = search_all("退款", |_| true);
        assert_eq!(found.threads.len(), MAX_FOUND);
        assert!(found.partial);
    }

    #[test]
    fn status_only_other_projects_and_duplicates_never_match() {
        let hidden = id(1999);
        let found = search_all("退款 #1999", |t| t != hidden);
        assert!(found.threads.is_empty());

        let p = shop();
        let mut s = ThreadSearch::new(&p, "退款");
        let mut other = entry(1);
        other["projectId"] = json!("44444444-4444-4444-8444-444444444444");
        let mut elsewhere = entry(2);
        elsewhere["cwd"] = json!("/w/shop/sub");
        let mut archived = entry(3);
        archived["archived"] = json!(true);
        for t in [&other, &elsewhere, &archived, &entry(4), &entry(4)] {
            assert!(s.visit(t, |_| true));
        }
        let found = s.finish(true);
        assert_eq!(found.threads.len(), 1);
        assert_eq!(found.threads[0].thread_id, id(4));
    }

    #[test]
    fn an_incomplete_walk_is_partial() {
        let p = shop();
        let mut s = ThreadSearch::new(&p, "退款 #1999");
        assert!(s.visit(&entry(1999), |_| true));
        let found = s.finish(false);
        assert_eq!(found.threads.len(), 1);
        assert!(found.partial, "found, but more may exist");
    }
}
