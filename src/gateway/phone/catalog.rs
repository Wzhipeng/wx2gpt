//! Search over names the owner granted: sanitized project and conversation
//! names, local nicknames and route aliases. Only cached, already-authorized
//! entries are searched; nothing is fetched for a search.

use super::Item;

/// One searchable entry. `names` are already normalized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) struct Entry {
    pub names: Vec<String>,
    pub item: Item,
}

impl Entry {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>, item: Item) -> Entry {
        let mut names: Vec<String> = names
            .into_iter()
            .map(normalize)
            .filter(|n| !n.is_empty())
            .collect();
        names.dedup();
        Entry { names, item }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) enum Found {
    One(Item),
    Several(Vec<Item>),
    Nothing,
}

/// Lowercase without spaces or separators, so "数据平台 · 昨日报表",
/// "数据平台昨日报表" and "Data-Platform" compare as written by hand.
pub(in crate::gateway) fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !c.is_whitespace() && !matches!(c, '·' | '-' | '_' | '.' | '　' | '「' | '」' | '"')
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Exact matches win; otherwise every entry containing the query. Each
/// item appears once.
pub(in crate::gateway) fn search(entries: &[Entry], query: &str) -> Found {
    let q = normalize(query);
    if q.is_empty() {
        return Found::Nothing;
    }
    let pick = |exact: bool| {
        let mut out: Vec<Item> = Vec::new();
        for e in entries {
            let hit = e
                .names
                .iter()
                .any(|n| if exact { *n == q } else { n.contains(&q) });
            if hit && !out.contains(&e.item) {
                out.push(e.item.clone());
            }
        }
        out
    };
    let exact = pick(true);
    let found = if exact.is_empty() { pick(false) } else { exact };
    match found.as_slice() {
        [] => Found::Nothing,
        [one] => Found::One(one.clone()),
        _ => Found::Several(found),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::phone::{Target, ThreadRef};

    fn thread(project: &str, title: &str) -> Item {
        Item::Target(Target::Thread(ThreadRef {
            project: project.into(),
            thread_id: format!("{project}-{title}"),
            title: title.into(),
        }))
    }

    #[test]
    fn exact_project_partial_and_duplicates() {
        let entries = vec![
            Entry::new(["商城", "shop"], Item::Project("shop".into())),
            Entry::new(["商城 · 支付异常", "支付异常"], thread("shop", "支付异常")),
            Entry::new(
                ["数据平台 · 昨日报表", "昨日报表"],
                thread("data", "昨日报表"),
            ),
            Entry::new(
                ["数据平台 · 昨日报表 (2)", "昨日报表 (2)"],
                thread("data", "昨日报表 (2)"),
            ),
        ];
        assert_eq!(
            search(&entries, "商城"),
            Found::One(Item::Project("shop".into()))
        );
        assert_eq!(
            search(&entries, "SHOP"),
            Found::One(Item::Project("shop".into()))
        );
        assert_eq!(
            search(&entries, "支付"),
            Found::One(thread("shop", "支付异常"))
        );
        assert!(matches!(search(&entries, "昨日"), Found::Several(v) if v.len() == 2));
        assert_eq!(
            search(&entries, "昨日报表"),
            Found::One(thread("data", "昨日报表"))
        );
        assert_eq!(search(&entries, "物流"), Found::Nothing);
        assert_eq!(search(&entries, " · "), Found::Nothing);
    }
}
