//! Instant search and filtering over a vault's entries.
//!
//! A [`SearchIndex`] keeps lower-cased copies of the searchable text (title, username, address, tags and
//! notes) so that each keystroke is a quick scan with no allocation per entry. **Passwords, custom fields
//! and one-time-password secrets are never indexed or searched.**
//!
//! The index is a snapshot. Build it once after unlocking, and rebuild it when
//! [`Vault::revision`] changes ([`SearchIndex::is_current_for`] tells you).

use std::collections::{HashMap, HashSet};

use crate::{
    ids::{EntryId, GroupId},
    model::Timestamp,
    vault::Vault,
};

/// Which entries to consider with respect to the recycle bin.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Deleted {
    /// Only entries that are not in the recycle bin (the normal view).
    #[default]
    Hide,
    /// Only entries in the recycle bin.
    Only,
    /// Both.
    Include,
}

/// What to look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// Words to find. Every word must match somewhere (title, username, address, tag or notes),
    /// ignoring case. Empty matches everything.
    pub text: String,
    /// Restrict to this group and everything below it.
    pub group: Option<GroupId>,
    /// Restrict to entries carrying this tag (case-insensitive).
    pub tag: Option<String>,
    /// Restrict to starred entries.
    pub favourites_only: bool,
    /// Restrict to entries that expire at or before this time (this includes ones already expired).
    pub expires_by: Option<Timestamp>,
    /// How to treat the recycle bin.
    pub deleted: Deleted,
}

struct Row {
    id: EntryId,
    group: GroupId,
    title: String,
    username: String,
    url: String,
    tags: Vec<String>,
    notes: String,
    favourite: bool,
    expires_at: Option<Timestamp>,
    deleted: bool,
}

/// A searchable snapshot of a vault.
pub struct SearchIndex {
    rows: Vec<Row>,
    parents: HashMap<GroupId, Option<GroupId>>,
    root: GroupId,
    revision: u64,
}

impl core::fmt::Debug for SearchIndex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SearchIndex")
            .field("entries", &self.rows.len())
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl SearchIndex {
    /// Takes a snapshot of the vault's searchable text.
    #[must_use]
    pub fn build(vault: &Vault) -> Self {
        let rows = vault
            .entries()
            .iter()
            .map(|e| Row {
                id: e.id,
                group: e.group,
                title: e.fields.title.to_lowercase(),
                username: e.fields.username.to_lowercase(),
                url: e.fields.url.to_lowercase(),
                tags: e.fields.tags.iter().map(|t| t.to_lowercase()).collect(),
                notes: e.fields.notes.to_lowercase(),
                favourite: e.favourite,
                expires_at: e.fields.expires_at,
                deleted: e.deleted_at.is_some(),
            })
            .collect();
        Self {
            rows,
            parents: vault.groups().iter().map(|g| (g.id, g.parent)).collect(),
            root: vault.root(),
            revision: vault.revision(),
        }
    }

    /// Whether this snapshot still matches the vault (same vault, nothing changed since).
    #[must_use]
    pub fn is_current_for(&self, vault: &Vault) -> bool {
        self.revision == vault.revision() && self.root == vault.root()
    }

    /// Number of entries in the snapshot.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the snapshot has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// `group` and every group below it, from the snapshot's own copy of the tree.
    fn subtree(&self, group: GroupId) -> HashSet<GroupId> {
        let mut set = HashSet::from([group]);
        loop {
            let before = set.len();
            for (id, parent) in &self.parents {
                if parent.is_some_and(|p| set.contains(&p)) {
                    set.insert(*id);
                }
            }
            if set.len() == before {
                return set;
            }
        }
    }

    /// Finds the entries matching `filter`, best matches first (then by title).
    ///
    /// A word found at the start of the title ranks highest, then anywhere in the title, then in the
    /// username, address or a tag, then in the notes. Entries with equal rank are ordered by title.
    #[must_use]
    pub fn query(&self, filter: &Filter) -> Vec<EntryId> {
        let lowered = filter.text.to_lowercase();
        let mut terms: Vec<&str> = lowered.split_whitespace().collect();
        terms.sort_unstable();
        terms.dedup();
        let tag = filter.tag.as_ref().map(|t| t.to_lowercase());
        let groups = filter.group.map(|g| self.subtree(g));

        let mut hits: Vec<(u32, &Row)> = Vec::new();
        'rows: for row in &self.rows {
            match filter.deleted {
                Deleted::Hide if row.deleted => continue,
                Deleted::Only if !row.deleted => continue,
                _ => {}
            }
            if groups.as_ref().is_some_and(|set| !set.contains(&row.group)) {
                continue;
            }
            if filter.favourites_only && !row.favourite {
                continue;
            }
            // With a limit, only entries that expire by then; no expiry date never qualifies.
            if filter
                .expires_by
                .is_some_and(|limit| row.expires_at.is_none_or(|at| at > limit))
            {
                continue;
            }
            if tag
                .as_ref()
                .is_some_and(|tag| !row.tags.iter().any(|t| t == tag))
            {
                continue;
            }
            let mut score = 0;
            for term in &terms {
                let Some(points) = row.score(term) else {
                    continue 'rows;
                };
                score += points;
            }
            hits.push((score, row));
        }
        hits.sort_by(|(sa, a), (sb, b)| {
            sb.cmp(sa)
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.id.cmp(&b.id))
        });
        hits.into_iter().map(|(_, row)| row.id).collect()
    }
}

impl Row {
    /// How well one word matches this row, or `None` if it matches nowhere.
    fn score(&self, term: &str) -> Option<u32> {
        if self.title.starts_with(term) {
            Some(5)
        } else if self.title.contains(term) {
            Some(4)
        } else if self.username.contains(term)
            || self.url.contains(term)
            || self.tags.iter().any(|t| t.contains(term))
        {
            Some(3)
        } else if self.notes.contains(term) {
            Some(1)
        } else {
            None
        }
    }
}

/// Every tag in use by entries that are not in the recycle bin, with how many entries carry it, sorted by
/// name. Tags that differ only in case are counted together and shown the way they were first written.
#[must_use]
pub fn tag_counts(vault: &Vault) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    for entry in vault.entries().iter().filter(|e| e.deleted_at.is_none()) {
        for tag in &entry.fields.tags {
            counts
                .entry(tag.to_lowercase())
                .or_insert_with(|| (tag.clone(), 0))
                .1 += 1;
        }
    }
    let mut out: Vec<(String, usize)> = counts.into_values().collect();
    out.sort_by_key(|(name, _)| name.to_lowercase());
    out
}

#[cfg(test)]
// Short names (`a`, `b`, `c`) for the entries in a small fixture are clearer than long ones here.
#[allow(clippy::many_single_char_names)]
mod tests {
    use super::*;
    use crate::{model::Fields, secret::Secret};

    const T0: i64 = 1_700_000_000;

    fn add(
        v: &mut Vault,
        group: GroupId,
        title: &str,
        user: &str,
        url: &str,
        tags: &[&str],
        notes: &str,
    ) -> EntryId {
        v.add_entry(
            group,
            Fields {
                title: title.into(),
                username: user.into(),
                url: url.into(),
                notes: notes.into(),
                tags: tags.iter().map(|t| (*t).to_owned()).collect(),
                password: Secret::new("never-searched-secret"),
                ..Fields::default()
            },
            T0,
        )
        .unwrap()
    }

    fn sample() -> (Vault, [EntryId; 5]) {
        let mut v = Vault::new("t", T0).unwrap();
        let root = v.root();
        let work = v.add_group(root, "Work", T0).unwrap();
        let a = add(
            &mut v,
            root,
            "GitHub",
            "alice",
            "https://github.com",
            &["dev"],
            "code hosting",
        );
        let b = add(
            &mut v,
            work,
            "Gitea",
            "bob",
            "https://git.example.com",
            &["dev", "Work"],
            "",
        );
        let c = add(
            &mut v,
            root,
            "Bank",
            "alice@mail.com",
            "https://bank.example",
            &["finance"],
            "uses github sso",
        );
        let d = add(
            &mut v,
            work,
            "Café Wi-Fi",
            "guest",
            "",
            &[],
            "password on the wall",
        );
        let e = add(&mut v, root, "Old thing", "x", "", &[], "");
        v.delete_entry(e, T0 + 1).unwrap();
        (v, [a, b, c, d, e])
    }

    fn q(index: &SearchIndex, text: &str) -> Vec<EntryId> {
        index.query(&Filter {
            text: text.into(),
            ..Filter::default()
        })
    }

    #[test]
    fn empty_query_lists_live_entries_by_title() {
        let (v, [a, b, c, d, _e]) = sample();
        let index = SearchIndex::build(&v);
        assert_eq!(
            q(&index, ""),
            [c, d, b, a],
            "Bank, Café, Gitea, GitHub (deleted entry hidden)"
        );
    }

    #[test]
    fn matches_title_username_url_tags_and_notes_ignoring_case() {
        let (v, [a, b, c, d, _]) = sample();
        let index = SearchIndex::build(&v);
        assert_eq!(
            q(&index, "GITHUB"),
            [a, c],
            "title match outranks a notes match"
        );
        assert_eq!(q(&index, "bob"), [b]);
        assert_eq!(q(&index, "example.com"), [b], "address");
        assert_eq!(q(&index, "finance"), [c], "tag");
        assert_eq!(q(&index, "wall"), [d], "notes");
        assert_eq!(q(&index, "café"), [d], "non-ASCII text");
        assert!(q(&index, "nonexistent").is_empty());
    }

    #[test]
    fn every_word_must_match_in_any_order() {
        let (v, [a, _, c, _, _]) = sample();
        let index = SearchIndex::build(&v);
        assert_eq!(q(&index, "alice git"), [a, c]);
        assert_eq!(q(&index, "git alice"), [a, c]);
        assert_eq!(q(&index, "alice bank"), [c]);
        assert!(q(&index, "alice finance wall").is_empty());
    }

    #[test]
    fn ranking_prefers_title_prefix_then_title_then_other_fields() {
        let mut v = Vault::new("t", T0).unwrap();
        let root = v.root();
        let notes = add(
            &mut v,
            root,
            "Zeta",
            "u",
            "",
            &[],
            "contains mail somewhere",
        );
        let user = add(&mut v, root, "Alpha", "mail-user", "", &[], "");
        let inside = add(&mut v, root, "Gmail", "u", "", &[], "");
        let prefix = add(&mut v, root, "Mailbox", "u", "", &[], "");
        let index = SearchIndex::build(&v);
        assert_eq!(q(&index, "mail"), [prefix, inside, user, notes]);
    }

    #[test]
    fn passwords_and_custom_fields_are_never_searched() {
        let (mut v, [a, ..]) = sample();
        v.update_entry(a, T0 + 5, |f| {
            f.custom.push(crate::model::CustomField {
                name: "PIN".into(),
                value: Secret::new("secret-pin-4242"),
                protected: true,
            });
        })
        .unwrap();
        let index = SearchIndex::build(&v);
        assert!(q(&index, "never-searched-secret").is_empty());
        assert!(q(&index, "secret-pin-4242").is_empty());
        assert!(
            q(&index, "pin").is_empty(),
            "custom field names are not searched either"
        );
    }

    #[test]
    fn filters_combine_with_text() {
        let (v, [a, b, c, d, e]) = sample();
        let index = SearchIndex::build(&v);
        let work = v.groups().iter().find(|g| g.name == "Work").unwrap().id;
        let by = |f: Filter| index.query(&f);

        assert_eq!(
            by(Filter {
                group: Some(work),
                ..Filter::default()
            }),
            [d, b]
        );
        assert_eq!(
            by(Filter {
                group: Some(work),
                text: "git".into(),
                ..Filter::default()
            }),
            [b]
        );
        assert_eq!(
            by(Filter {
                group: Some(v.root()),
                ..Filter::default()
            })
            .len(),
            4,
            "root covers everything live"
        );
        assert_eq!(
            by(Filter {
                tag: Some("DEV".into()),
                ..Filter::default()
            }),
            [b, a]
        );
        assert_eq!(
            by(Filter {
                tag: Some("work".into()),
                ..Filter::default()
            }),
            [b]
        );
        assert_eq!(
            by(Filter {
                deleted: Deleted::Only,
                ..Filter::default()
            }),
            [e]
        );
        assert_eq!(
            by(Filter {
                deleted: Deleted::Include,
                ..Filter::default()
            })
            .len(),
            5
        );
        let _ = c;
    }

    #[test]
    fn favourites_and_expiry_filters() {
        let (mut v, [a, b, ..]) = sample();
        v.set_favourite(a, true, T0 + 1).unwrap();
        v.update_entry(b, T0 + 2, |f| f.expires_at = Some(T0 + 100))
            .unwrap();
        let index = SearchIndex::build(&v);
        assert_eq!(
            index.query(&Filter {
                favourites_only: true,
                ..Filter::default()
            }),
            [a]
        );
        assert_eq!(
            index.query(&Filter {
                expires_by: Some(T0 + 100),
                ..Filter::default()
            }),
            [b]
        );
        assert!(
            index
                .query(&Filter {
                    expires_by: Some(T0 + 99),
                    ..Filter::default()
                })
                .is_empty()
        );
    }

    #[test]
    fn staleness_is_detectable() {
        let (mut v, [a, ..]) = sample();
        let index = SearchIndex::build(&v);
        assert!(index.is_current_for(&v));
        v.set_favourite(a, true, T0 + 9).unwrap();
        assert!(!index.is_current_for(&v));
        assert!(SearchIndex::build(&v).is_current_for(&v));
        let other = Vault::new("other", T0).unwrap();
        assert!(!SearchIndex::build(&v).is_current_for(&other));
    }

    #[test]
    fn tag_counts_merge_case_and_skip_deleted() {
        let (mut v, [a, ..]) = sample();
        let tags = tag_counts(&v);
        let names: Vec<_> = tags.iter().map(|(n, c)| (n.as_str(), *c)).collect();
        assert_eq!(names, [("dev", 2), ("finance", 1), ("Work", 1)]);
        v.update_entry(a, T0 + 3, |f| f.tags = vec!["DEV".into()])
            .unwrap();
        // The spelling shown is the first one met in entry order, and `a` is the first entry.
        assert_eq!(tag_counts(&v)[0], ("DEV".to_owned(), 2));
    }
}
