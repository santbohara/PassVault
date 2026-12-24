//! What the sidebar, list and table show, and how selection behaves, as plain data.
//!
//! Nothing here knows about the interface toolkit; the controller converts these values for display.
//! That keeps the rules (what counts as "expiring soon", how shift-click selects a range, where entries
//! with no expiry sort) testable without a window.

use std::collections::{HashMap, HashSet};

use vault_core::search::{Deleted, Filter, tag_counts};
use vault_core::{Entry, EntryId, GroupId, Timestamp, Vault};

use crate::timefmt;

/// An entry "expires soon" when it expires within this many days (or already has).
pub const SOON_DAYS: i64 = 30;

/// Which slice of the vault the list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nav {
    /// Every entry that is not deleted.
    All,
    /// Starred entries.
    Favourites,
    /// Entries expiring within [`SOON_DAYS`], including expired ones.
    Expiring,
    /// A group and everything below it.
    Group(GroupId),
    /// Entries carrying a tag.
    Tag(String),
    /// The recycle bin.
    Bin,
}

impl Nav {
    /// The identifier the interface uses for this choice.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::All => "all".to_owned(),
            Self::Favourites => "fav".to_owned(),
            Self::Expiring => "exp".to_owned(),
            Self::Group(g) => format!("g:{g}"),
            Self::Tag(t) => format!("t:{t}"),
            Self::Bin => "bin".to_owned(),
        }
    }

    /// The inverse of [`Nav::id`].
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "all" => Some(Self::All),
            "fav" => Some(Self::Favourites),
            "exp" => Some(Self::Expiring),
            "bin" => Some(Self::Bin),
            _ => {
                if let Some(rest) = id.strip_prefix("g:") {
                    rest.parse().ok().map(Self::Group)
                } else {
                    id.strip_prefix("t:").map(|t| Self::Tag(t.to_owned()))
                }
            }
        }
    }

    /// The heading above the list.
    #[must_use]
    pub fn title(&self, vault: &Vault) -> String {
        match self {
            Self::All => "All entries".to_owned(),
            Self::Favourites => "Favourites".to_owned(),
            Self::Expiring => "Expiring soon".to_owned(),
            Self::Group(g) => vault
                .group(*g)
                .map_or_else(|| "Group".to_owned(), |g| g.name.clone()),
            Self::Tag(t) => format!("Tagged \"{t}\""),
            Self::Bin => "Recycle bin".to_owned(),
        }
    }

    /// The search filter for this slice plus what the user typed.
    #[must_use]
    pub fn filter(&self, text: &str, now: Timestamp) -> Filter {
        let mut filter = Filter {
            text: text.to_owned(),
            ..Filter::default()
        };
        match self {
            Self::All => {}
            Self::Favourites => filter.favourites_only = true,
            Self::Expiring => filter.expires_by = Some(now + SOON_DAYS * 86_400),
            Self::Group(g) => filter.group = Some(*g),
            Self::Tag(t) => filter.tag = Some(t.clone()),
            Self::Bin => filter.deleted = Deleted::Only,
        }
        filter
    }

    /// Whether this slice is the recycle bin.
    #[must_use]
    pub const fn is_bin(&self) -> bool {
        matches!(self, Self::Bin)
    }
}

/// One line of the sidebar. `kind`: 0 heading, 1 smart filter, 2 group, 3 tag, 4 recycle bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavLine {
    /// See [`Nav::id`]; empty for headings.
    pub id: String,
    /// The text.
    pub label: String,
    /// Number of entries, or -1 for none shown.
    pub count: i32,
    /// 0 heading, 1 smart filter, 2 group, 3 tag, 4 recycle bin.
    pub kind: i32,
    /// How far the line is indented.
    pub depth: i32,
    /// The icon's name.
    pub icon: &'static str,
}

fn line(
    id: String,
    label: &str,
    count: usize,
    kind: i32,
    depth: i32,
    icon: &'static str,
) -> NavLine {
    NavLine {
        id,
        label: label.to_owned(),
        count: i32::try_from(count).unwrap_or(i32::MAX),
        kind,
        depth,
        icon,
    }
}

fn heading(label: &str) -> NavLine {
    NavLine {
        id: String::new(),
        label: label.to_owned(),
        count: -1,
        kind: 0,
        depth: 0,
        icon: "",
    }
}

/// Live (not deleted) groups below `parent`, alphabetical ignoring case.
fn live_children(vault: &Vault, parent: GroupId) -> Vec<GroupId> {
    let mut children: Vec<_> = vault
        .child_groups(parent)
        .filter(|g| g.deleted_at.is_none())
        .map(|g| (g.name.to_lowercase(), g.id))
        .collect();
    children.sort();
    children.into_iter().map(|(_, id)| id).collect()
}

/// Everything the sidebar shows, in order.
#[must_use]
pub fn nav_lines(vault: &Vault, now: Timestamp) -> Vec<NavLine> {
    let soon = now + SOON_DAYS * 86_400;
    let (mut all, mut favourites, mut expiring, mut deleted) = (0, 0, 0, 0);
    // Direct live entries per group, rolled up the tree below.
    let mut direct: HashMap<GroupId, usize> = HashMap::new();
    for entry in vault.entries() {
        if entry.is_deleted() {
            deleted += 1;
            continue;
        }
        all += 1;
        favourites += usize::from(entry.favourite);
        expiring += usize::from(entry.fields.expires_at.is_some_and(|t| t <= soon));
        *direct.entry(entry.group).or_default() += 1;
    }

    let mut lines = vec![
        heading("Library"),
        line(Nav::All.id(), "All entries", all, 1, 0, "list"),
        line(Nav::Favourites.id(), "Favourites", favourites, 1, 0, "star"),
        line(Nav::Expiring.id(), "Expiring soon", expiring, 1, 0, "clock"),
        // The interface puts "new group" beside this heading, so it has to know which one it is.
        NavLine {
            id: "groups".to_owned(),
            ..heading("Groups")
        },
    ];

    fn walk(
        vault: &Vault,
        id: GroupId,
        depth: i32,
        direct: &HashMap<GroupId, usize>,
        out: &mut Vec<NavLine>,
    ) -> usize {
        let name = vault.group(id).map_or("", |g| g.name.as_str());
        let at = out.len();
        out.push(line(Nav::Group(id).id(), name, 0, 2, depth, "folder"));
        let mut total = direct.get(&id).copied().unwrap_or(0);
        if depth < 32 {
            for child in live_children(vault, id) {
                total += walk(vault, child, depth + 1, direct, out);
            }
        }
        out[at].count = i32::try_from(total).unwrap_or(i32::MAX);
        total
    }
    for top in live_children(vault, vault.root()) {
        walk(vault, top, 0, &direct, &mut lines);
    }

    let tags = tag_counts(vault);
    if !tags.is_empty() {
        lines.push(heading("Tags"));
        for (tag, count) in tags {
            lines.push(line(Nav::Tag(tag.clone()).id(), &tag, count, 3, 0, "tag"));
        }
    }
    lines.push(line(Nav::Bin.id(), "Recycle bin", deleted, 4, 0, "trash"));
    lines
}

/// A choice in a group drop-down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupChoice {
    /// The group.
    pub id: GroupId,
    /// Its own name.
    pub label: String,
    /// The whole path, "Work › Cloud".
    pub path: String,
    /// Indentation level.
    pub depth: i32,
}

/// Every live group for a drop-down. The root comes first as "No group".
#[must_use]
pub fn group_choices(vault: &Vault) -> Vec<GroupChoice> {
    fn walk(vault: &Vault, id: GroupId, depth: i32, out: &mut Vec<GroupChoice>) {
        let path = vault.group_path(id).join(" › ");
        let label = vault.group(id).map_or(String::new(), |g| g.name.clone());
        out.push(GroupChoice {
            id,
            label,
            path,
            depth,
        });
        if depth < 32 {
            for child in live_children(vault, id) {
                walk(vault, child, depth + 1, out);
            }
        }
    }
    let root = vault.root();
    let mut out = vec![GroupChoice {
        id: root,
        label: "No group".to_owned(),
        path: "No group".to_owned(),
        depth: 0,
    }];
    for top in live_children(vault, root) {
        walk(vault, top, 0, &mut out);
    }
    out
}

/// The column the list is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// Title.
    Title,
    /// User name.
    Username,
    /// Address.
    Url,
    /// Group name.
    Group,
    /// Expiry date.
    Expires,
    /// Last modified.
    Modified,
    /// When the entry was created.
    Created,
}

impl SortKey {
    /// The name the interface uses.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Username => "username",
            Self::Url => "url",
            Self::Group => "group",
            Self::Expires => "expires",
            Self::Modified => "modified",
            Self::Created => "created",
        }
    }

    /// The inverse of [`SortKey::key`].
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        [
            Self::Title,
            Self::Username,
            Self::Url,
            Self::Group,
            Self::Expires,
            Self::Modified,
            Self::Created,
        ]
        .into_iter()
        .find(|k| k.key() == key)
    }

    /// For "sorted by ...".
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Username => "user name",
            Self::Url => "address",
            Self::Group => "group",
            Self::Expires => "expiry",
            Self::Modified => "date modified",
            Self::Created => "date created",
        }
    }
}

/// How the list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    /// The column.
    pub key: SortKey,
    /// Largest first.
    pub descending: bool,
    /// False until the user clicks a column; until then a search shows best matches first.
    pub explicit: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            key: SortKey::Title,
            descending: false,
            explicit: false,
        }
    }
}

impl Sort {
    /// Clicking a column title: the same column flips direction, a new one starts ascending (newest first
    /// for dates).
    pub fn click(&mut self, key: SortKey) {
        if self.key == key && self.explicit {
            self.descending = !self.descending;
        } else {
            self.key = key;
            self.descending = matches!(key, SortKey::Modified | SortKey::Created);
        }
        self.explicit = true;
    }
}

/// Orders `ids` by `sort`. Ties are broken by title, then id, so the order never jumps around. Entries
/// without an expiry go last whichever way the expiry column is sorted.
pub fn sort_ids(vault: &Vault, ids: &mut [EntryId], sort: Sort, names: &GroupNames) {
    let entry = |id: &EntryId| vault.entry(*id);
    ids.sort_by(|a, b| {
        let (Some(ea), Some(eb)) = (entry(a), entry(b)) else {
            return std::cmp::Ordering::Equal;
        };
        let by_title = |x: &Entry, y: &Entry| {
            x.fields
                .title
                .to_lowercase()
                .cmp(&y.fields.title.to_lowercase())
        };
        let primary = match sort.key {
            SortKey::Title => by_title(ea, eb),
            SortKey::Username => ea
                .fields
                .username
                .to_lowercase()
                .cmp(&eb.fields.username.to_lowercase()),
            SortKey::Url => ea
                .fields
                .url
                .to_lowercase()
                .cmp(&eb.fields.url.to_lowercase()),
            SortKey::Group => names
                .get(ea.group)
                .to_lowercase()
                .cmp(&names.get(eb.group).to_lowercase()),
            SortKey::Modified => ea.modified_at.cmp(&eb.modified_at),
            SortKey::Created => ea.created_at.cmp(&eb.created_at),
            SortKey::Expires => {
                return match (ea.fields.expires_at, eb.fields.expires_at) {
                    (None, None) => by_title(ea, eb).then(a.cmp(b)),
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (Some(x), Some(y)) => {
                        let o = x.cmp(&y);
                        (if sort.descending { o.reverse() } else { o })
                            .then_with(|| by_title(ea, eb))
                            .then(a.cmp(b))
                    }
                };
            }
        };
        let primary = if sort.descending {
            primary.reverse()
        } else {
            primary
        };
        primary
            .then_with(|| by_title(ea, eb))
            .then_with(|| a.cmp(b))
    });
}

/// Group names by id, built once per refresh.
#[derive(Debug, Default)]
pub struct GroupNames(HashMap<GroupId, String>);

impl GroupNames {
    /// Collects the names (the root has none: entries directly in it show no group).
    #[must_use]
    pub fn new(vault: &Vault) -> Self {
        let root = vault.root();
        Self(
            vault
                .groups()
                .iter()
                .map(|g| {
                    (
                        g.id,
                        if g.id == root {
                            String::new()
                        } else {
                            g.name.clone()
                        },
                    )
                })
                .collect(),
        )
    }

    /// The name of a group, empty if unknown or the root.
    #[must_use]
    pub fn get(&self, id: GroupId) -> &str {
        self.0.get(&id).map_or("", String::as_str)
    }
}

/// One entry as the list and table show it. The password is never part of this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The entry.
    pub id: EntryId,
    /// Title.
    pub title: String,
    /// First letter for the avatar.
    pub initial: String,
    /// User name.
    pub username: String,
    /// Address.
    pub url: String,
    /// Group name.
    pub group: String,
    /// Expiry text ("12 days", "expired", a date, or empty).
    pub expires: String,
    /// 0 not near, 1 soon, 2 expired.
    pub expiry_level: i32,
    /// Date last modified.
    pub modified: String,
    /// Has a one-time-password secret.
    pub has_totp: bool,
    /// Starred.
    pub favourite: bool,
    /// Avatar colour index.
    pub color: i32,
    /// Tags, separated by commas.
    pub tags: String,
    /// Date created.
    pub created: String,
    /// The first line of the notes, cut short.
    pub notes: String,
    /// How many files are attached.
    pub attachments: i32,
}

/// The first letter of a title, capitalised, for the avatar; "?" if there is none.
#[must_use]
pub fn initial(title: &str) -> String {
    title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

/// Builds the display row for an entry.
#[must_use]
pub fn row(entry: &Entry, names: &GroupNames, now: Timestamp) -> Row {
    let (expires, expiry_level) = timefmt::expiry(entry.fields.expires_at, now);
    Row {
        id: entry.id,
        title: entry.fields.title.clone(),
        initial: initial(&entry.fields.title),
        username: entry.fields.username.clone(),
        url: entry.fields.url.clone(),
        group: names.get(entry.group).to_owned(),
        expires,
        expiry_level,
        modified: timefmt::date(entry.modified_at),
        tags: entry.fields.tags.join(", "),
        created: timefmt::date(entry.created_at),
        notes: entry
            .fields
            .notes
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(120)
            .collect(),
        attachments: i32::try_from(entry.attachments.len()).unwrap_or(i32::MAX),
        has_totp: entry.fields.totp.is_some(),
        favourite: entry.favourite,
        color: i32::from(
            entry
                .color
                .unwrap_or_else(|| default_color(&entry.fields.title)),
        ),
    }
}

/// Entries without a chosen colour get one derived from the title, so the same title always looks the same.
#[must_use]
pub fn default_color(title: &str) -> u8 {
    let sum: u32 = title.bytes().map(u32::from).sum();
    u8::try_from(sum % 6).unwrap_or(0)
}

/// Which entries are selected.
#[derive(Debug, Default, Clone)]
pub struct Selection {
    selected: Vec<EntryId>,
    anchor: Option<EntryId>,
}

impl Selection {
    /// The selected entries, in the order they were selected.
    #[must_use]
    pub fn ids(&self) -> &[EntryId] {
        &self.selected
    }

    /// How many are selected.
    #[must_use]
    pub fn len(&self) -> usize {
        self.selected.len()
    }

    /// Whether nothing is selected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// Whether `id` is selected.
    #[must_use]
    pub fn contains(&self, id: EntryId) -> bool {
        self.selected.contains(&id)
    }

    /// The one selected entry, if exactly one is.
    #[must_use]
    pub fn single(&self) -> Option<EntryId> {
        match self.selected.as_slice() {
            [only] => Some(*only),
            _ => None,
        }
    }

    /// Deselects everything.
    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// Selects just `id`.
    pub fn select_only(&mut self, id: EntryId) {
        self.selected = vec![id];
        self.anchor = Some(id);
    }

    /// Adds or removes `id` (the check box, or a click with Ctrl).
    pub fn toggle(&mut self, id: EntryId) {
        if let Some(at) = self.selected.iter().position(|s| *s == id) {
            self.selected.remove(at);
        } else {
            self.selected.push(id);
        }
        self.anchor = Some(id);
    }

    /// A click on a row. Plain: select only it. Ctrl: toggle it. Shift: select the range from the last
    /// clicked row to this one, in the order shown.
    pub fn click(&mut self, id: EntryId, ctrl: bool, shift: bool, order: &[EntryId]) {
        if shift && let Some(anchor) = self.anchor {
            let from = order.iter().position(|e| *e == anchor);
            let to = order.iter().position(|e| *e == id);
            if let (Some(a), Some(b)) = (from, to) {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                self.selected = order[lo..=hi].to_vec();
                return; // the anchor stays, so the range can be adjusted
            }
        }
        if ctrl {
            self.toggle(id);
        } else {
            self.select_only(id);
        }
    }

    /// Moves a single selection up or down the list (the arrow keys). With nothing selected, Down picks the
    /// first row and Up the last.
    pub fn step(&mut self, delta: i32, order: &[EntryId]) {
        if order.is_empty() {
            return;
        }
        let current = self
            .selected
            .last()
            .and_then(|id| order.iter().position(|e| e == id));
        let last = order.len() - 1;
        let next = match (current, delta.signum()) {
            (None, d) if d < 0 => last,
            (None, _) => 0,
            (Some(i), d) if d < 0 => i.saturating_sub(1),
            (Some(i), _) => (i + 1).min(last),
        };
        self.select_only(order[next]);
    }

    /// Selects every row, in the order shown.
    pub fn select_all(&mut self, order: &[EntryId]) {
        self.selected = order.to_vec();
        self.anchor = order.first().copied();
    }

    /// Selects the first or the last row (the Home and End keys).
    pub fn jump(&mut self, to_end: bool, order: &[EntryId]) {
        if let Some(id) = if to_end { order.last() } else { order.first() } {
            self.select_only(*id);
        }
    }

    /// Drops anything no longer in the list (after a search, a delete, a lock).
    pub fn keep_only(&mut self, order: &[EntryId]) {
        let shown: HashSet<EntryId> = order.iter().copied().collect();
        self.selected.retain(|id| shown.contains(id));
        if self.anchor.is_some_and(|a| !shown.contains(&a)) {
            self.anchor = self.selected.last().copied();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vault_core::{Fields, Secret};

    const NOW: Timestamp = 1_794_096_000; // 2026-11-08
    const DAY: i64 = 86_400;

    struct Fixture {
        vault: Vault,
        work: GroupId,
        cloud: GroupId,
        personal: GroupId,
        ids: Vec<EntryId>,
    }

    fn add(
        v: &mut Vault,
        g: GroupId,
        title: &str,
        user: &str,
        tags: &[&str],
        expires: Option<i64>,
        t: i64,
    ) -> EntryId {
        v.add_entry(
            g,
            Fields {
                title: title.into(),
                username: user.into(),
                password: Secret::new("pw"),
                tags: tags.iter().map(|s| (*s).to_owned()).collect(),
                expires_at: expires,
                ..Fields::default()
            },
            t,
        )
        .unwrap()
    }

    fn fixture() -> Fixture {
        let mut v = Vault::new("Test", NOW - 1000 * DAY).unwrap();
        let root = v.root();
        let work = v.add_group(root, "Work", NOW).unwrap();
        let cloud = v.add_group(work, "cloud", NOW).unwrap();
        let personal = v.add_group(root, "Personal", NOW).unwrap();
        let ids = vec![
            add(
                &mut v,
                cloud,
                "Console",
                "root",
                &["2fa", "Work"],
                None,
                NOW - 10 * DAY,
            ),
            add(
                &mut v,
                work,
                "Code hosting",
                "amorgan",
                &["work"],
                Some(NOW + 5 * DAY),
                NOW - 5 * DAY,
            ),
            add(
                &mut v,
                personal,
                "bank",
                "alex",
                &["2FA"],
                Some(NOW - DAY),
                NOW - 50 * DAY,
            ),
            add(
                &mut v,
                personal,
                "Email",
                "alex@example.com",
                &[],
                Some(NOW + 400 * DAY),
                NOW - DAY,
            ),
            add(&mut v, root, "Loose", "", &[], None, NOW),
        ];
        v.set_favourite(ids[0], true, NOW).unwrap();
        v.set_favourite(ids[2], true, NOW).unwrap();
        v.delete_entry(ids[4], NOW).unwrap();
        Fixture {
            vault: v,
            work,
            cloud,
            personal,
            ids,
        }
    }

    #[test]
    fn nav_ids_round_trip() {
        let f = fixture();
        for nav in [
            Nav::All,
            Nav::Favourites,
            Nav::Expiring,
            Nav::Bin,
            Nav::Group(f.work),
            Nav::Tag("2fa".into()),
            Nav::Tag("a:b".into()),
        ] {
            assert_eq!(Nav::parse(&nav.id()).as_ref(), Some(&nav));
        }
        for bad in ["", "g:zz", "x", "g:"] {
            assert_eq!(Nav::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn sidebar_counts_and_structure() {
        let f = fixture();
        let lines = nav_lines(&f.vault, NOW);
        let find = |label: &str| lines.iter().find(|l| l.label == label).unwrap();
        assert_eq!(find("All entries").count, 4);
        assert_eq!(find("Favourites").count, 2);
        // Code hosting (5 days) and bank (already expired); Email is far off.
        assert_eq!(find("Expiring soon").count, 2);
        assert_eq!(find("Recycle bin").count, 1);
        // Groups: counts roll up; children are indented and sorted ignoring case.
        assert_eq!(find("Work").count, 2);
        assert_eq!((find("cloud").count, find("cloud").depth), (1, 1));
        assert_eq!(find("Personal").count, 2);
        let order: Vec<_> = lines
            .iter()
            .filter(|l| l.kind == 2)
            .map(|l| l.label.as_str())
            .collect();
        assert_eq!(order, ["Personal", "Work", "cloud"]);
        // Tags are merged ignoring case and sorted.
        let tags: Vec<_> = lines
            .iter()
            .filter(|l| l.kind == 3)
            .map(|l| (l.label.as_str(), l.count))
            .collect();
        // Merged ignoring case and shown the way the first one was written.
        assert_eq!(tags, [("2fa", 2), ("Work", 2)]);
        assert_eq!(lines.first().unwrap().kind, 0);
        assert_eq!(lines.last().unwrap().kind, 4);
    }

    #[test]
    fn sidebar_has_no_tags_heading_without_tags() {
        let v = Vault::new("Empty", NOW).unwrap();
        let lines = nav_lines(&v, NOW);
        assert!(lines.iter().all(|l| l.label != "Tags"));
        assert_eq!(
            lines
                .iter()
                .find(|l| l.label == "All entries")
                .unwrap()
                .count,
            0
        );
    }

    #[test]
    fn deleted_groups_are_not_listed() {
        let mut f = fixture();
        let cloud = f.cloud;
        let id = f.ids[0];
        f.vault.delete_entry(id, NOW).unwrap();
        f.vault.delete_group(cloud, NOW).unwrap();
        let lines = nav_lines(&f.vault, NOW);
        assert!(lines.iter().all(|l| l.label != "cloud"));
        assert!(group_choices(&f.vault).iter().all(|c| c.label != "cloud"));
    }

    #[test]
    fn group_choices_start_with_no_group_and_carry_paths() {
        let f = fixture();
        let choices = group_choices(&f.vault);
        assert_eq!(choices[0].id, f.vault.root());
        assert_eq!(choices[0].label, "No group");
        let cloud = choices.iter().find(|c| c.id == f.cloud).unwrap();
        assert_eq!((cloud.path.as_str(), cloud.depth), ("Work › cloud", 1));
        assert!(choices.iter().any(|c| c.id == f.personal));
    }

    #[test]
    fn filters_match_the_navigation() {
        let f = fixture();
        let ids = |nav: Nav, text: &str| {
            let index = vault_core::search::SearchIndex::build(&f.vault);
            let mut found = index.query(&nav.filter(text, NOW));
            found.sort();
            found
        };
        let sorted = |v: &[usize]| {
            let mut x: Vec<_> = v.iter().map(|i| f.ids[*i]).collect();
            x.sort();
            x
        };
        assert_eq!(ids(Nav::All, "").len(), 4);
        assert_eq!(ids(Nav::Favourites, ""), sorted(&[0, 2]));
        assert_eq!(ids(Nav::Expiring, ""), sorted(&[1, 2]));
        assert_eq!(ids(Nav::Group(f.work), ""), sorted(&[0, 1]));
        assert_eq!(ids(Nav::Tag("2FA".into()), ""), sorted(&[0, 2]));
        assert_eq!(ids(Nav::Bin, ""), sorted(&[4]));
        assert_eq!(ids(Nav::All, "alex"), sorted(&[2, 3]));
        assert!(Nav::Bin.is_bin() && !Nav::All.is_bin());
    }

    fn sorted_titles(f: &Fixture, sort: Sort) -> Vec<String> {
        let names = GroupNames::new(&f.vault);
        let mut ids: Vec<_> = f.ids[..4].to_vec();
        sort_ids(&f.vault, &mut ids, sort, &names);
        ids.iter()
            .map(|i| f.vault.entry(*i).unwrap().fields.title.clone())
            .collect()
    }

    #[test]
    fn sorting_by_each_column() {
        let f = fixture();
        let by = |key, descending| Sort {
            key,
            descending,
            explicit: true,
        };
        // Title ignores case
        assert_eq!(
            sorted_titles(&f, by(SortKey::Title, false)),
            ["bank", "Code hosting", "Console", "Email"]
        );
        assert_eq!(
            sorted_titles(&f, by(SortKey::Title, true)),
            ["Email", "Console", "Code hosting", "bank"]
        );
        assert_eq!(
            sorted_titles(&f, by(SortKey::Username, false)),
            ["bank", "Email", "Code hosting", "Console"]
        );
        // Group, ignoring case: cloud (Console), Personal (bank, Email), Work (Code hosting)
        assert_eq!(
            sorted_titles(&f, by(SortKey::Group, false)),
            ["Console", "bank", "Email", "Code hosting"]
        );
        // Newest first
        assert_eq!(
            sorted_titles(&f, by(SortKey::Modified, true)),
            ["Email", "Code hosting", "Console", "bank"]
        );
    }

    #[test]
    fn entries_without_an_expiry_sort_last_in_both_directions() {
        let f = fixture();
        let asc = sorted_titles(
            &f,
            Sort {
                key: SortKey::Expires,
                descending: false,
                explicit: true,
            },
        );
        let desc = sorted_titles(
            &f,
            Sort {
                key: SortKey::Expires,
                descending: true,
                explicit: true,
            },
        );
        assert_eq!(asc, ["bank", "Code hosting", "Email", "Console"]);
        assert_eq!(desc, ["Email", "Code hosting", "bank", "Console"]);
    }

    #[test]
    fn clicking_a_column_toggles_direction() {
        let mut s = Sort::default();
        assert!(!s.explicit);
        s.click(SortKey::Title);
        assert_eq!(
            (s.key, s.descending, s.explicit),
            (SortKey::Title, false, true)
        );
        s.click(SortKey::Title);
        assert!(s.descending);
        s.click(SortKey::Modified);
        assert!(s.descending, "dates start newest first");
        s.click(SortKey::Username);
        assert!(!s.descending);
        assert_eq!(SortKey::parse("url"), Some(SortKey::Url));
        assert_eq!(SortKey::parse("password"), None);
    }

    #[test]
    fn rows_show_what_the_list_needs() {
        let f = fixture();
        let names = GroupNames::new(&f.vault);
        let bank = row(f.vault.entry(f.ids[2]).unwrap(), &names, NOW);
        assert_eq!(
            (
                bank.title.as_str(),
                bank.initial.as_str(),
                bank.group.as_str()
            ),
            ("bank", "B", "Personal")
        );
        assert_eq!((bank.expires.as_str(), bank.expiry_level), ("expired", 2));
        assert!(bank.favourite && !bank.has_totp);
        let code = row(f.vault.entry(f.ids[1]).unwrap(), &names, NOW);
        assert_eq!((code.expires.as_str(), code.expiry_level), ("5 days", 1));
        let loose = row(f.vault.entry(f.ids[4]).unwrap(), &names, NOW);
        assert_eq!(loose.group, "", "entries in the root show no group");
        // Colour: stable for the same title, always within the avatar palette
        assert_eq!(default_color("abc"), default_color("abc"));
        assert!((0..6).contains(&bank.color));
    }

    #[test]
    fn initials() {
        assert_eq!(initial("cloud"), "C");
        assert_eq!(initial("  élan"), "É");
        assert_eq!(initial("(x)"), "X");
        assert_eq!(initial(""), "?");
        assert_eq!(initial("***"), "?");
    }

    fn order() -> (Vec<EntryId>, Selection) {
        let ids: Vec<_> = (0u8..6).map(|n| EntryId::from_bytes([n; 16])).collect();
        (ids, Selection::default())
    }

    #[test]
    fn plain_click_selects_one_and_ctrl_click_toggles() {
        let (o, mut s) = order();
        s.click(o[1], false, false, &o);
        assert_eq!(s.single(), Some(o[1]));
        s.click(o[3], true, false, &o);
        assert_eq!(s.len(), 2);
        assert_eq!(s.single(), None);
        s.click(o[1], true, false, &o);
        assert_eq!(s.ids(), [o[3]]);
        s.click(o[4], false, false, &o);
        assert_eq!(s.ids(), [o[4]]);
        s.clear();
        assert!(s.is_empty());
    }

    #[test]
    fn shift_click_selects_a_range_either_way_and_keeps_the_anchor() {
        let (o, mut s) = order();
        s.click(o[2], false, false, &o);
        s.click(o[4], false, true, &o);
        assert_eq!(s.ids(), &o[2..=4]);
        s.click(o[0], false, true, &o);
        assert_eq!(
            s.ids(),
            &o[0..=2],
            "the range is measured from the first click"
        );
        // Shift with no anchor behaves like a plain click
        let mut fresh = Selection::default();
        fresh.click(o[3], false, true, &o);
        assert_eq!(fresh.ids(), [o[3]]);
    }

    #[test]
    fn arrow_keys_move_and_stop_at_the_ends() {
        let (o, mut s) = order();
        s.step(1, &o);
        assert_eq!(s.single(), Some(o[0]));
        s.step(1, &o);
        s.step(1, &o);
        assert_eq!(s.single(), Some(o[2]));
        for _ in 0..10 {
            s.step(1, &o);
        }
        assert_eq!(s.single(), Some(o[5]));
        s.step(-1, &o);
        assert_eq!(s.single(), Some(o[4]));
        let mut up = Selection::default();
        up.step(-1, &o);
        assert_eq!(
            up.single(),
            Some(o[5]),
            "Up with nothing selected starts at the bottom"
        );
        let mut empty = Selection::default();
        empty.step(1, &[]);
        assert!(empty.is_empty());
    }

    #[test]
    fn keep_only_drops_rows_that_disappeared() {
        let (o, mut s) = order();
        s.click(o[1], false, false, &o);
        s.click(o[2], true, false, &o);
        s.keep_only(&o[2..]);
        assert_eq!(s.ids(), [o[2]]);
        s.keep_only(&[]);
        assert!(s.is_empty());
        assert!(!s.contains(o[2]));
    }
}
