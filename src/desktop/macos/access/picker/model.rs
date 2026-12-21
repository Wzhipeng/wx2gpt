//! The picker's list, without AppKit: what is shown for a query, which
//! entry is chosen, and whether that choice is still current. Filtering only
//! narrows the list already loaded; it never asks Codex again. The choice
//! is kept by entry identity, never by its position in the shown list.

/// One entry: what the row shows and the text searched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub title: String,
    /// Project, folder or count, on the row's second line.
    pub context: String,
    pub haystack: String,
    /// The alias used when none is typed.
    pub alias: String,
}

/// Longer searches (a stray paste) match nothing rather than stall.
pub const MAX_QUERY: usize = 2048;

/// Prefer entries containing the whole phrase. Fall back to entries with
/// every word only if none does. Case-insensitive; an empty query shows all.
pub fn matching(choices: &[Choice], query: &str) -> Vec<usize> {
    if query.len() > MAX_QUERY {
        return Vec::new();
    }
    let phrase = query.trim().to_lowercase();
    let mut exact = Vec::new();
    let mut words = Vec::new();
    for (index, choice) in choices.iter().enumerate() {
        let hay = choice.haystack.to_lowercase();
        if hay.contains(&phrase) {
            exact.push(index);
        } else if exact.is_empty() && phrase.split_whitespace().all(|w| hay.contains(w)) {
            words.push(index);
        }
    }
    if exact.is_empty() {
        words
    } else {
        exact
    }
}

#[derive(Debug, Default)]
pub struct Model {
    choices: Vec<Choice>,
    /// Indexes into `choices`, in order, for the current query.
    shown: Vec<usize>,
    query: String,
    /// The chosen entry, by identity. Set only by a deliberate selection.
    chosen: Option<usize>,
}

impl Model {
    pub fn new(choices: Vec<Choice>) -> Model {
        let shown = (0..choices.len()).collect();
        Model {
            choices,
            shown,
            query: String::new(),
            chosen: None,
        }
    }

    pub fn chosen(&self) -> Option<&Choice> {
        self.chosen.map(|i| &self.choices[i])
    }

    pub fn total(&self) -> usize {
        self.choices.len()
    }

    pub fn shown(&self) -> usize {
        self.shown.len()
    }

    /// The entry on a shown row.
    pub fn at(&self, row: usize) -> Option<&Choice> {
        self.shown.get(row).map(|&i| &self.choices[i])
    }

    /// Filters for `query`. The choice stays if it is still shown;
    /// otherwise nothing is chosen.
    pub fn filter(&mut self, query: &str) {
        self.query = query.to_owned();
        self.shown = matching(&self.choices, query);
        if self.chosen.is_some_and(|c| !self.shown.contains(&c)) {
            self.chosen = None;
        }
    }

    /// The shown row of the choice, to select it in the table.
    pub fn chosen_row(&self) -> Option<usize> {
        let chosen = self.chosen?;
        self.shown.iter().position(|&i| i == chosen)
    }

    /// A click or arrow key on a shown row; `None` clears the choice.
    pub fn choose_row(&mut self, row: Option<usize>) {
        self.chosen = row.and_then(|r| self.shown.get(r).copied());
    }

    /// Arrow keys from the search field: the next or previous shown row,
    /// starting at the first. Returns the row now chosen.
    pub fn step(&mut self, down: bool) -> Option<usize> {
        if self.shown.is_empty() {
            return None;
        }
        let last = self.shown.len() - 1;
        let row = match (self.chosen_row(), down) {
            (None, _) => 0,
            (Some(r), true) => (r + 1).min(last),
            (Some(r), false) => r.saturating_sub(1),
        };
        self.choose_row(Some(row));
        Some(row)
    }

    /// The chosen entry, only if `typed` is the query it was chosen under.
    /// A search typed after the last filter chooses nothing.
    pub fn chosen_for(&self, typed: &str) -> Option<usize> {
        (typed == self.query).then_some(self.chosen?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(title: &str, context: &str) -> Choice {
        Choice {
            title: title.into(),
            context: context.into(),
            haystack: format!("{title} {context}"),
            alias: "auto".into(),
        }
    }

    fn model() -> Model {
        Model::new(vec![
            choice("结算页交互", "shop"),
            choice("结算服务监控", "pulse"),
            choice("Release notes", "maple"),
        ])
    }

    #[test]
    fn a_phrase_match_wins_over_scattered_words() {
        let list = ["B", "A"].map(|l| choice(&format!("Test {l}"), "app"));
        assert_eq!(matching(&list, "test A"), [1]);
        assert_eq!(matching(&list, "TEST"), [0, 1]);
        assert_eq!(matching(&list, "app b"), [0]);
        assert_eq!(matching(&list, "  "), [0, 1]);
        assert!(matching(&list, "billing").is_empty());
    }

    #[test]
    fn nothing_is_chosen_until_a_row_is_picked() {
        let mut m = model();
        assert_eq!(m.chosen_for(""), None);
        m.filter("结算");
        assert_eq!(m.shown(), 2);
        assert_eq!(m.chosen_for("结算"), None, "matches alone choose nothing");
        m.choose_row(Some(1));
        assert_eq!(m.chosen_for("结算"), Some(1));
        assert_eq!(m.at(1).map(|c| c.title.as_str()), Some("结算服务监控"));
    }

    #[test]
    fn the_choice_follows_identity_across_queries() {
        let mut m = model();
        m.choose_row(Some(1));
        m.filter("服务");
        assert_eq!(m.chosen_row(), Some(0), "same entry, new position");
        assert_eq!(m.chosen_for("服务"), Some(1));
        m.filter("release");
        assert_eq!(m.chosen_row(), None, "hidden: nothing chosen");
        m.filter("");
        assert_eq!(m.chosen_for(""), None, "it does not come back by itself");
    }

    #[test]
    fn a_query_typed_after_the_filter_chooses_nothing() {
        let mut m = model();
        m.filter("结算");
        m.choose_row(Some(0));
        assert_eq!(m.chosen_for("结算服"), None);
        assert_eq!(m.chosen_for("结算"), Some(0));
    }

    #[test]
    fn arrow_keys_walk_the_shown_rows() {
        let mut m = model();
        assert_eq!(m.step(false), Some(0), "starts at the first row");
        assert_eq!(m.step(true), Some(1));
        assert_eq!(m.step(true), Some(2));
        assert_eq!(m.step(true), Some(2), "stays at the end");
        m.filter("nothing like this");
        assert_eq!(m.step(true), None);
        m.choose_row(Some(7));
        assert_eq!(m.chosen_for("nothing like this"), None);
    }

    #[test]
    fn a_huge_paste_matches_nothing_and_drops_the_choice() {
        let mut m = model();
        m.choose_row(Some(0));
        let paste = "结算".repeat(MAX_QUERY);
        m.filter(&paste);
        assert_eq!(m.shown(), 0);
        assert_eq!(m.chosen_for(&paste), None);
        assert_eq!(m.step(true), None);
        m.filter("");
        assert_eq!(m.chosen_for(""), None, "never restored silently");
    }

    #[test]
    fn large_lists_filter_quickly() {
        let choices: Vec<Choice> = (0..2000)
            .map(|i| choice(&format!("会话 {i}"), &format!("project-{}", i % 40)))
            .collect();
        let mut m = Model::new(choices);
        let started = std::time::Instant::now();
        for q in ["会话", "project-3", "1999", "会话 19", ""] {
            m.filter(q);
        }
        assert!(started.elapsed().as_millis() < 500);
        m.filter("1999");
        assert_eq!(m.shown(), 1);
    }
}
