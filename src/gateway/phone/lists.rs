//! Numbered lists of destinations: everything granted, recent ones,
//! favorites, search results and a project's conversations, with paging.
//! Every list shows only what is still granted, and opening one pauses
//! forwarding until a choice is confirmed or cancelled.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use crate::gateway::copy::{Message, Outcome, PhoneLanguage};
use crate::gateway::intake::Arrival;
use crate::gateway::Gateway;
use crate::platform::lock;

use super::catalog::{self, Entry, Found};
use super::nav::LoadingGuard;
use super::state::MAX_PINS;
use super::{Form, Item, Listing, PinError, Purpose, Snapshot, Stamp, Target};

impl Gateway {
    /// Everything the owner can switch to and is still granted, recent
    /// ones first.
    pub(super) fn destinations(&self, purpose: &Purpose) -> Vec<Item> {
        let mut items: Vec<Item> = Vec::new();
        let mut add = |item: Item| {
            if !items.contains(&item) {
                items.push(item);
            }
        };
        for t in lock(&self.phone).recents().to_vec() {
            add(Item::Target(t));
        }
        if let Some(d) = &self.default_alias {
            add(Item::Target(Target::Route(d.clone())));
        }
        for s in &self.routes {
            add(Item::Target(Target::Route(s.config.alias.clone())));
        }
        for p in &self.projects {
            add(Item::Project(p.alias.clone()));
        }
        if *purpose == Purpose::Switch && (self.dot.is_some() || self.events.is_some()) {
            add(Item::DotPrompt);
        }
        items.retain(|item| self.item_granted(item));
        items
    }

    /// The switch or one-message menu. Opening it pauses forwarding.
    pub(super) fn show_menu(&self, purpose: Purpose, context: &str) {
        let entries = self.destinations(&purpose);
        self.offer_destinations(purpose, entries, context);
    }

    /// "最近": only the recently used conversations that are still granted.
    pub(super) fn show_recents(&self, context: &str) {
        let recents: Vec<Item> = lock(&self.phone)
            .recents()
            .to_vec()
            .into_iter()
            .filter(|t| self.still_granted(t))
            .map(Item::Target)
            .collect();
        if recents.is_empty() {
            return self.refuse_navigation(
                Message::head(self.t("还没有最近用过的会话", "No recent conversations")),
                context,
            );
        }
        self.offer_destinations(Purpose::Switch, recents, context);
    }

    /// "收藏": keeps the selected conversation among favorites for this run.
    pub(super) fn pin_selection(&self, context: &str) {
        let pinned = {
            let mut phone = lock(&self.phone);
            phone
                .selection(Stamp::now())
                .map(|target| (self.target_label(&target), phone.pin(target)))
        };
        let msg = match pinned {
            None => {
                return self.refuse_navigation(
                    Message::head(self.t("先选一个会话再收藏", "Choose a conversation first")),
                    context,
                )
            }
            Some((label, Ok(()))) => Message::head(label).line(self.t(
                "已收藏。发「常用」可以选回来，wx2gpt 重启后清空。",
                "Added to favorites. Send \"favorites\" to pick it; cleared when wx2gpt restarts.",
            )),
            Some((label, Err(PinError::Already))) => {
                Message::head(label).line(self.t("已经在收藏里。", "Already a favorite."))
            }
            Some((label, Err(PinError::Full))) => Message::head(label).line(match self.lang {
                PhoneLanguage::Chinese => {
                    format!("收藏最多 {MAX_PINS} 个，请先发{}。", self.q("取消收藏"))
                }
                PhoneLanguage::English => format!(
                    "Up to {MAX_PINS} favorites; send {} on one first.",
                    self.q("unfavorite")
                ),
            }),
            Some((label, Err(PinError::NotPinnable))) => Message::head(label)
                .line(self.t("小点消息不能收藏。", "Dot messages cannot be favorites.")),
        };
        self.say(context, &msg);
    }

    /// "取消收藏": removes the selected conversation from favorites.
    pub(super) fn unpin_selection(&self, context: &str) {
        let removed = {
            let mut phone = lock(&self.phone);
            phone
                .selection(Stamp::now())
                .map(|target| (self.target_label(&target), phone.unpin(&target)))
        };
        match removed {
            Some((label, true)) => self.say(
                context,
                &Message::head(label).line(self.t("已取消收藏。", "Removed from favorites.")),
            ),
            Some((label, false)) => self.say(
                context,
                &Message::head(label).line(self.t("不在收藏里。", "Not a favorite.")),
            ),
            None => self.refuse_navigation(
                Message::head(self.t("先选中要取消收藏的会话", "Choose the conversation first")),
                context,
            ),
        }
    }

    /// "常用": favorites that are still granted, in a numbered menu.
    pub(super) fn show_pins(&self, context: &str) {
        let pins: Vec<Item> = lock(&self.phone)
            .pins()
            .to_vec()
            .into_iter()
            .filter(|t| self.still_granted(t))
            .map(Item::Target)
            .collect();
        if pins.is_empty() {
            return self.refuse_navigation(
                Message::head(self.t("还没有收藏", "No favorites yet")).line(self.t(
                    "选中会话后发「收藏」。",
                    "Select a conversation, then send \"favorite\".",
                )),
                context,
            );
        }
        self.offer_destinations(Purpose::Switch, pins, context);
    }

    pub(super) fn offer_destinations(&self, purpose: Purpose, entries: Vec<Item>, context: &str) {
        self.begin_switch();
        if entries.is_empty() {
            return self.refuse_navigation(
                Message::head(self.t("没有可用的会话", "Nothing to choose")).line(self.t(
                    "请先在 Mac 上授权会话。",
                    "Grant a conversation on the Mac first.",
                )),
                context,
            );
        }
        let shown = purpose.clone();
        self.offer_menu(purpose, entries, None, context, |items| {
            self.menu_text(&shown, items)
        });
    }

    /// Searchable names of everything still granted, plus conversations
    /// listed in this run.
    pub(super) fn catalog(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        if let Some(d) = &self.default_alias {
            let label = self.route_label(d);
            entries.push(Entry::new(
                [label.as_str(), d.as_str()],
                Item::Target(Target::Route(d.clone())),
            ));
        }
        for s in &self.routes {
            let alias = &s.config.alias;
            let label = self.route_label(alias);
            entries.push(Entry::new(
                [
                    label.as_str(),
                    alias.as_str(),
                    s.config.label.as_deref().unwrap_or_default(),
                ],
                Item::Target(Target::Route(alias.clone())),
            ));
        }
        for p in &self.projects {
            let label = self.project_label(&p.alias);
            entries.push(Entry::new(
                [
                    label.as_str(),
                    p.name.as_str(),
                    p.alias.as_str(),
                    p.label.as_deref().unwrap_or_default(),
                ],
                Item::Project(p.alias.clone()),
            ));
        }
        for t in lock(&self.phone).seen_threads().to_vec() {
            let target = Target::Thread(t.clone());
            let label = self.target_label(&target);
            entries.push(Entry::new(
                [label.as_str(), t.title.as_str()],
                Item::Target(target),
            ));
        }
        if self.dot.is_some() || self.events.is_some() {
            entries.push(Entry::new(["小点", "dot"], Item::DotPrompt));
        }
        entries.retain(|e| self.item_granted(&e.item));
        entries
    }

    pub(super) fn item_granted(&self, item: &Item) -> bool {
        match item {
            Item::Target(t) => self.still_granted(t),
            Item::Project(alias) => self.project_granted(alias),
            _ => true,
        }
    }

    /// "切到商城": an exact match opens or selects it, several give a menu,
    /// none is a local refusal. Forwarding pauses either way.
    pub(super) fn find(self: &Arc<Self>, query: &str, context: String) {
        self.begin_switch();
        match catalog::search(&self.catalog(), query) {
            Found::One(item) => self.on_choice(Purpose::Switch, item, context),
            Found::Several(items) => {
                self.offer_menu(Purpose::Switch, items, None, &context, |numbered| {
                    self.menu_text(&Purpose::Switch, numbered)
                })
            }
            Found::Nothing => self.not_found(query, &context),
        }
    }

    pub(super) fn not_found(&self, query: &str, context: &str) {
        let head = match self.lang {
            PhoneLanguage::Chinese => format!("没有找到{}", self.q(query)),
            PhoneLanguage::English => format!("Nothing named {}", self.q(query)),
        };
        self.refuse_navigation(Message::head(head), context);
    }

    /// `/use ALIAS`: the exact alias, like a menu choice.
    pub(in crate::gateway) fn use_alias(self: &Arc<Self>, alias: &str, context: String) {
        self.begin_switch();
        let item = if self.project(alias).is_some() {
            Some(Item::Project(alias.to_owned()))
        } else {
            self.slot(alias)
                .map(|_| Item::Target(Target::Route(alias.to_owned())))
        }
        .filter(|item| self.item_granted(item));
        match item {
            Some(item) => self.on_choice(Purpose::Switch, item, context),
            None => self.not_found(alias, &context),
        }
    }

    /// Lists a project's conversations in the background. Plain text is
    /// refused meanwhile; the list is shown only if the user has not moved on.
    pub(super) fn open_project(self: &Arc<Self>, alias: &str, purpose: Purpose, context: String) {
        let Some(p) = self
            .project(alias)
            .filter(|_| self.project_granted(alias))
            .cloned()
        else {
            return self.refuse_navigation(self.denied(), &context);
        };
        if self.loading.swap(true, Ordering::SeqCst) {
            return self.refuse_navigation(
                self.not_sent(self.t(
                    "列表还在加载，请稍候。",
                    "A list is still loading; please wait.",
                )),
                &context,
            );
        }
        let epoch = lock(&self.phone).begin_load(Stamp::now());
        let gateway = self.clone();
        thread::spawn(move || {
            let _loading = LoadingGuard(&gateway);
            match gateway.load_project_threads(&p) {
                Ok(threads) => {
                    lock(&gateway.phone).remember_threads(&p.alias, &threads);
                    let snapshot = Snapshot {
                        listing: Listing::Project {
                            project: p.alias.clone(),
                            threads,
                        },
                        page: 0,
                        page_size: gateway.timing().page(),
                    };
                    gateway.show_page(purpose, snapshot, &context, Some(epoch));
                }
                Err(why) => {
                    if lock(&gateway.phone).end_load(epoch) {
                        let label = gateway.project_label(&p.alias);
                        gateway.say(
                            &context,
                            &Outcome::NotSent(why).message(gateway.lang, &label),
                        );
                    }
                }
            }
        });
    }

    /// Shows one page of a snapshot. With `epoch`, only if nothing changed
    /// since the load began.
    pub(super) fn show_page(
        &self,
        purpose: Purpose,
        snapshot: Snapshot,
        context: &str,
        epoch: Option<u64>,
    ) {
        if let Some(epoch) = epoch {
            if !lock(&self.phone).end_load(epoch) {
                return;
            }
        }
        let entries = snapshot.page_items();
        let shown = (purpose.clone(), snapshot.clone());
        let since = self.topics.as_ref().and_then(|t| lock(t).since());
        self.offer_menu(
            purpose,
            entries,
            Some(snapshot),
            context,
            |items| match &shown.1.listing {
                Listing::Project { .. } => self.project_page_text(&shown.0, &shown.1, items),
                Listing::Topics(_) => self.inbox_text(&shown.1, items, since),
            },
        );
    }

    /// "下一页" (+1) or "上一页" (-1) in the live paged list.
    pub(super) fn turn_page(&self, step: isize, context: &str, a: Arrival) {
        let revision = self.access.revision();
        let current = lock(&self.phone).snapshot(a, Stamp::now(), revision);
        let Some((purpose, snapshot)) = current else {
            return self.refuse_navigation(
                Message::head(self.t("没有可翻页的列表", "No list to page")),
                context,
            );
        };
        match snapshot
            .page
            .checked_add_signed(step)
            .filter(|p| *p < snapshot.pages())
        {
            Some(page) => self.show_page(purpose, Snapshot { page, ..snapshot }, context, None),
            None if step > 0 => self.say(
                context,
                &Message::head(self.t("已经是最后一页", "This is the last page")),
            ),
            None => self.say(
                context,
                &Message::head(self.t("已经是第一页", "This is the first page")),
            ),
        }
    }

    /// One level up: from a project list to the menu, from a preview to the
    /// inbox. Anything else is a cancel.
    pub(super) fn back(self: &Arc<Self>, context: String, a: Arrival) {
        let now = Stamp::now();
        let revision = self.access.revision();
        let (snapshot, form) = {
            let phone = lock(&self.phone);
            (
                phone.snapshot(a, now, revision),
                phone.form(a, now, revision),
            )
        };
        match (snapshot, form) {
            (Some((purpose, s)), _) if s.project().is_some() => self.show_menu(purpose, &context),
            (_, Some(Form::Preview(_))) => self.show_inbox(&context),
            _ => self.cancel(&context),
        }
    }
}
