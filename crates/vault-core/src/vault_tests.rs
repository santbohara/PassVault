//! Tests for the vault operations, payload codec and sessions.

use ciborium::Value;

use crate::{
    Credentials, Error, Session, Vault,
    ids::{EntryId, GroupId},
    kdf::KdfParams,
    limits::{MAX_ATTACHMENT_LEN, MAX_GROUP_DEPTH},
    model::{CustomField, Fields, Settings},
    secret::Secret,
};

const T0: i64 = 1_700_000_000;
const DAY: i64 = 86_400;

fn fields(title: &str) -> Fields {
    Fields {
        title: title.to_owned(),
        username: format!("{title}@example.com"),
        password: Secret::new(format!("pw-{title}")),
        url: format!("https://{title}.example.com"),
        ..Fields::default()
    }
}

fn vault() -> Vault {
    Vault::new("Test", T0).unwrap()
}

fn floor_params() -> KdfParams {
    KdfParams::new(KdfParams::MIN_MEM_KIB, KdfParams::MIN_ITERATIONS, 1).unwrap()
}

// ---- construction and tree -------------------------------------------------------------------

#[test]
fn new_vault_is_valid_and_has_only_a_root() {
    let v = vault();
    v.validate().unwrap();
    assert_eq!(v.groups().len(), 1);
    assert_eq!(v.group(v.root()).unwrap().parent, None);
    assert!(v.entries().is_empty());
    assert_eq!(v.revision(), 0);
    assert!(Vault::new("  ", T0).is_err());
}

#[test]
fn groups_nest_and_paths_resolve() {
    let mut v = vault();
    let email = v.add_group(v.root(), "Email", T0).unwrap();
    let work = v.add_group(email, "Work", T0).unwrap();
    assert_eq!(v.group_path(work), ["Email", "Work"]);
    assert!(v.group_path(v.root()).is_empty());
    assert_eq!(v.child_groups(email).count(), 1);
    assert_eq!(v.subtree(email).len(), 2);

    let a = v.add_entry(email, fields("a"), T0).unwrap();
    let b = v.add_entry(work, fields("b"), T0).unwrap();
    let direct: Vec<_> = v.entries_in(email, false).iter().map(|e| e.id).collect();
    let all: Vec<_> = v.entries_in(email, true).iter().map(|e| e.id).collect();
    assert_eq!(direct, [a]);
    assert_eq!(all, [a, b]);
}

#[test]
fn group_moves_are_checked() {
    let mut v = vault();
    let a = v.add_group(v.root(), "A", T0).unwrap();
    let b = v.add_group(a, "B", T0).unwrap();
    assert!(
        matches!(v.move_group(a, b, T0), Err(Error::NotAllowed(_))),
        "into own child"
    );
    assert!(
        matches!(v.move_group(a, a, T0), Err(Error::NotAllowed(_))),
        "into itself"
    );
    assert!(
        matches!(v.move_group(v.root(), a, T0), Err(Error::NotAllowed(_))),
        "the root"
    );
    v.move_group(b, v.root(), T0).unwrap();
    assert_eq!(v.group(b).unwrap().parent, Some(v.root()));
    v.validate().unwrap();
}

#[test]
fn nesting_depth_is_limited() {
    let mut v = vault();
    let mut parent = v.root();
    for i in 1..MAX_GROUP_DEPTH {
        parent = v.add_group(parent, &format!("g{i}"), T0).unwrap();
    }
    assert!(matches!(
        v.add_group(parent, "too deep", T0),
        Err(Error::Limit(_))
    ));

    // Moving a branch so that it would exceed the depth is refused and leaves the tree unchanged.
    let side = v.add_group(v.root(), "side", T0).unwrap();
    let child = v.add_group(side, "child", T0).unwrap();
    let before = v.group(side).unwrap().parent;
    assert!(matches!(
        v.move_group(side, parent, T0),
        Err(Error::Limit(_))
    ));
    assert_eq!(v.group(side).unwrap().parent, before);
    assert!(v.group(child).is_some());
    v.validate().unwrap();
}

// ---- editing and history ---------------------------------------------------------------------

#[test]
fn editing_records_history_and_times() {
    let mut v = vault();
    let id = v.add_entry(v.root(), fields("site"), T0).unwrap();
    let revision = v.revision();

    // No real change: nothing is recorded.
    v.update_entry(id, T0 + 10, |f| f.title = "site".to_owned())
        .unwrap();
    assert_eq!(v.revision(), revision);
    assert!(v.entry(id).unwrap().history.is_empty());

    // Title change only: history grows, password time stays.
    v.update_entry(id, T0 + 20, |f| f.title = "renamed".to_owned())
        .unwrap();
    let e = v.entry(id).unwrap();
    assert_eq!(e.history.len(), 1);
    assert_eq!(e.history[0].fields.title, "site");
    assert_eq!(
        e.history[0].at, T0,
        "a version is stamped with when it was last saved"
    );
    assert_eq!((e.modified_at, e.password_changed_at), (T0 + 20, T0));

    // Password change: both times move.
    v.update_entry(id, T0 + 30, |f| f.password = Secret::new("new"))
        .unwrap();
    let e = v.entry(id).unwrap();
    assert_eq!(e.history.len(), 2);
    assert_eq!((e.modified_at, e.password_changed_at), (T0 + 30, T0 + 30));
    assert_eq!(e.history[1].fields.password.expose(), "pw-site");
}

#[test]
fn invalid_edit_is_rolled_back() {
    let mut v = vault();
    let id = v.add_entry(v.root(), fields("site"), T0).unwrap();
    let before = v.entry(id).unwrap().clone();
    let revision = v.revision();

    let duplicate = |f: &mut Fields| {
        f.title = "changed".to_owned();
        f.custom = vec![
            CustomField {
                name: "pin".into(),
                value: Secret::new("1"),
                protected: true,
            },
            CustomField {
                name: "pin".into(),
                value: Secret::new("2"),
                protected: true,
            },
        ];
    };
    assert!(matches!(
        v.update_entry(id, T0 + 5, duplicate),
        Err(Error::Invalid(_))
    ));
    assert_eq!(*v.entry(id).unwrap(), before, "nothing changed");
    assert_eq!(v.revision(), revision);

    assert!(matches!(
        v.update_entry(id, T0 + 5, |f| f.notes =
            "x".repeat(crate::limits::MAX_NOTES_LEN + 1)),
        Err(Error::Limit(_))
    ));
    assert_eq!(*v.entry(id).unwrap(), before);
}

#[test]
fn history_is_capped_oldest_dropped_and_can_be_disabled() {
    let mut v = vault();
    v.set_settings(
        Settings {
            history_max_versions: 3,
            ..Settings::default()
        },
        T0,
    )
    .unwrap();
    let id = v.add_entry(v.root(), fields("v0"), T0).unwrap();
    for i in 1..=6 {
        v.update_entry(id, T0 + i, |f| f.title = format!("v{i}"))
            .unwrap();
    }
    let titles: Vec<_> = v
        .entry(id)
        .unwrap()
        .history
        .iter()
        .map(|h| h.fields.title.clone())
        .collect();
    assert_eq!(
        titles,
        ["v3", "v4", "v5"],
        "the three newest previous versions"
    );

    v.set_settings(
        Settings {
            history_max_versions: 0,
            ..Settings::default()
        },
        T0,
    )
    .unwrap();
    let other = v.add_entry(v.root(), fields("x"), T0).unwrap();
    v.update_entry(other, T0 + 1, |f| f.title = "y".into())
        .unwrap();
    assert!(v.entry(other).unwrap().history.is_empty());
    assert!(
        v.set_settings(
            Settings {
                history_max_versions: 1_000,
                ..Settings::default()
            },
            T0
        )
        .is_err()
    );
}

#[test]
fn restoring_a_version_keeps_the_current_one_in_history() {
    let mut v = vault();
    let id = v.add_entry(v.root(), fields("original"), T0).unwrap();
    v.update_entry(id, T0 + 1, |f| f.title = "edited".into())
        .unwrap();
    v.restore_version(id, 0, T0 + 2).unwrap();
    let e = v.entry(id).unwrap();
    assert_eq!(e.fields.title, "original");
    assert_eq!(e.history.len(), 2);
    assert_eq!(e.history[1].fields.title, "edited");
    assert!(matches!(
        v.restore_version(id, 9, T0),
        Err(Error::NotFound(_))
    ));
}

// ---- recycle bin -----------------------------------------------------------------------------

#[test]
fn deleted_entries_can_be_restored_but_not_edited() {
    let mut v = vault();
    let id = v.add_entry(v.root(), fields("a"), T0).unwrap();
    v.delete_entry(id, T0 + 1).unwrap();
    assert!(v.entry(id).unwrap().is_deleted());
    assert!(matches!(
        v.update_entry(id, T0 + 2, |f| f.title = "x".into()),
        Err(Error::NotAllowed(_))
    ));
    assert!(matches!(
        v.delete_entry(id, T0 + 2),
        Err(Error::NotAllowed(_))
    ));
    assert!(matches!(
        v.duplicate_entry(id, T0 + 2),
        Err(Error::NotAllowed(_))
    ));
    v.restore_entry(id, T0 + 3).unwrap();
    assert!(!v.entry(id).unwrap().is_deleted());
    assert!(matches!(
        v.restore_entry(id, T0 + 4),
        Err(Error::NotAllowed(_))
    ));
}

#[test]
fn deleting_a_group_deletes_its_contents_and_restore_is_precise() {
    let mut v = vault();
    let g = v.add_group(v.root(), "G", T0).unwrap();
    let sub = v.add_group(g, "Sub", T0).unwrap();
    let early = v.add_entry(g, fields("early"), T0).unwrap();
    let kept = v.add_entry(g, fields("kept"), T0).unwrap();
    let nested = v.add_entry(sub, fields("nested"), T0).unwrap();

    v.delete_entry(early, T0 + 10).unwrap(); // deleted on its own, earlier
    v.delete_group(g, T0 + 20).unwrap();
    v.validate().unwrap();
    assert!(v.group(g).unwrap().deleted_at.is_some() && v.group(sub).unwrap().deleted_at.is_some());
    assert_eq!(
        v.entry(early).unwrap().deleted_at,
        Some(T0 + 10),
        "keeps its own, earlier time"
    );
    assert_eq!(v.entry(kept).unwrap().deleted_at, Some(T0 + 20));
    assert!(matches!(
        v.add_entry(g, fields("x"), T0 + 21),
        Err(Error::NotAllowed(_))
    ));

    v.restore_group(g, T0 + 30).unwrap();
    v.validate().unwrap();
    assert!(v.group(g).unwrap().deleted_at.is_none() && v.group(sub).unwrap().deleted_at.is_none());
    assert!(!v.entry(kept).unwrap().is_deleted() && !v.entry(nested).unwrap().is_deleted());
    assert!(
        v.entry(early).unwrap().is_deleted(),
        "was deleted separately, stays deleted"
    );
}

#[test]
fn restoring_an_entry_restores_its_deleted_group_chain() {
    let mut v = vault();
    let a = v.add_group(v.root(), "A", T0).unwrap();
    let b = v.add_group(a, "B", T0).unwrap();
    let id = v.add_entry(b, fields("deep"), T0).unwrap();
    v.delete_group(a, T0 + 1).unwrap();
    v.restore_entry(id, T0 + 2).unwrap();
    v.validate().unwrap();
    assert!(v.group(a).unwrap().deleted_at.is_none() && v.group(b).unwrap().deleted_at.is_none());
}

#[test]
fn the_root_group_is_protected() {
    let mut v = vault();
    let root = v.root();
    assert!(matches!(
        v.delete_group(root, T0),
        Err(Error::NotAllowed(_))
    ));
    assert!(matches!(v.purge_group(root, T0), Err(Error::NotAllowed(_))));
}

#[test]
fn purging_respects_age_and_retention() {
    let mut v = vault();
    let old = v.add_entry(v.root(), fields("old"), T0).unwrap();
    let recent = v.add_entry(v.root(), fields("recent"), T0).unwrap();
    let live = v.add_entry(v.root(), fields("live"), T0).unwrap();
    v.delete_entry(old, T0).unwrap();
    v.delete_entry(recent, T0 + 29 * DAY).unwrap();

    let now = T0 + 31 * DAY; // retention 30 days: `old` is 31 days in the bin, `recent` 2
    assert_eq!(v.purge_expired_deleted(now), 1);
    assert!(v.entry(old).is_none());
    assert!(v.entry(recent).is_some() && v.entry(live).is_some());

    v.set_settings(
        Settings {
            recycle_bin_retention_days: 0,
            ..Settings::default()
        },
        now,
    )
    .unwrap();
    assert_eq!(
        v.purge_expired_deleted(now + 1000 * DAY),
        0,
        "0 means keep forever"
    );

    assert_eq!(v.empty_recycle_bin(now), 1);
    assert!(v.entry(recent).is_none() && v.entry(live).is_some());
    v.validate().unwrap();
}

#[test]
fn purging_a_group_removes_everything_inside() {
    let mut v = vault();
    let g = v.add_group(v.root(), "G", T0).unwrap();
    let sub = v.add_group(g, "S", T0).unwrap();
    let e = v.add_entry(sub, fields("x"), T0).unwrap();
    let outside = v.add_entry(v.root(), fields("y"), T0).unwrap();
    v.purge_group(g, T0).unwrap();
    assert!(v.group(g).is_none() && v.group(sub).is_none() && v.entry(e).is_none());
    assert!(v.entry(outside).is_some());
    v.validate().unwrap();
}

// ---- bulk, attachments, misc -----------------------------------------------------------------

#[test]
fn bulk_moves_are_all_or_nothing() {
    let mut v = vault();
    let dest = v.add_group(v.root(), "Dest", T0).unwrap();
    let a = v.add_entry(v.root(), fields("a"), T0).unwrap();
    let b = v.add_entry(v.root(), fields("b"), T0).unwrap();
    let ghost = EntryId::random().unwrap();
    assert!(matches!(
        v.move_entries(&[a, ghost, b], dest, T0),
        Err(Error::NotFound(_))
    ));
    assert_eq!(v.entry(a).unwrap().group, v.root(), "nothing moved");
    v.move_entries(&[a, b], dest, T0).unwrap();
    assert_eq!(v.entries_in(dest, false).len(), 2);
    assert!(matches!(
        v.delete_entries(&[a, ghost], T0),
        Err(Error::NotFound(_))
    ));
    assert!(!v.entry(a).unwrap().is_deleted());
    assert!(matches!(
        v.move_entry(a, GroupId::random().unwrap(), T0),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn moving_is_not_an_edit() {
    let mut v = vault();
    let g = v.add_group(v.root(), "G", T0).unwrap();
    let id = v.add_entry(v.root(), fields("a"), T0).unwrap();
    v.move_entry(id, g, T0 + 50).unwrap();
    let e = v.entry(id).unwrap();
    assert!(e.history.is_empty());
    assert_eq!(e.modified_at, T0);
}

#[test]
fn attachments_are_limited_and_unique() {
    let mut v = vault();
    let id = v.add_entry(v.root(), fields("a"), T0).unwrap();
    v.add_attachment(id, "key.txt", b"data".to_vec(), T0 + 1)
        .unwrap();
    assert!(matches!(
        v.add_attachment(id, "key.txt", vec![], T0),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        v.add_attachment(id, "big", vec![0; MAX_ATTACHMENT_LEN + 1], T0),
        Err(Error::Limit(_))
    ));
    assert!(matches!(
        v.add_attachment(id, "", vec![], T0),
        Err(Error::Invalid(_))
    ));
    assert_eq!(v.entry(id).unwrap().attachments[0].data.expose(), b"data");
    v.remove_attachment(id, "key.txt", T0 + 2).unwrap();
    assert!(matches!(
        v.remove_attachment(id, "key.txt", T0),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn duplicate_copies_content_but_not_history_or_favourite() {
    let mut v = vault();
    let id = v.add_entry(v.root(), fields("a"), T0).unwrap();
    v.update_entry(id, T0 + 1, |f| f.notes = "n".into())
        .unwrap();
    v.set_favourite(id, true, T0 + 1).unwrap();
    v.set_color(id, Some(3), T0 + 1).unwrap();
    v.add_attachment(id, "f", vec![1], T0 + 1).unwrap();
    let copy = v.duplicate_entry(id, T0 + 5).unwrap();
    let (a, b) = (v.entry(id).unwrap(), v.entry(copy).unwrap());
    assert_ne!(a.id, b.id);
    assert_eq!(a.fields, b.fields);
    assert_eq!(
        (b.color, b.favourite, b.created_at),
        (Some(3), false, T0 + 5)
    );
    assert!(b.history.is_empty());
    assert_eq!(b.attachments.len(), 1);
    assert!(matches!(
        v.set_color(id, Some(16), T0),
        Err(Error::Invalid(_))
    ));
}

// ---- validation catches corrupt structure -----------------------------------------------------

#[test]
fn validation_rejects_broken_structure() {
    let base = {
        let mut v = vault();
        let g = v.add_group(v.root(), "G", T0).unwrap();
        v.add_entry(g, fields("a"), T0).unwrap();
        v
    };
    base.validate().unwrap();

    let mut v = base.clone();
    let loop_id = v.groups[1].id;
    v.groups[1].parent = Some(loop_id);
    assert!(v.validate().is_err(), "a group that is its own parent");

    let mut v = base.clone();
    v.groups[1].parent = Some(GroupId::random().unwrap());
    assert!(v.validate().is_err(), "parent does not exist");

    let mut v = base.clone();
    v.entries[0].group = GroupId::random().unwrap();
    assert!(v.validate().is_err(), "entry in a missing group");

    let mut v = base.clone();
    let dup = v.groups[1].clone();
    v.groups.push(dup);
    assert!(v.validate().is_err(), "duplicate group id");

    let mut v = base.clone();
    let dup = v.entries[0].clone();
    v.entries.push(dup);
    assert!(v.validate().is_err(), "duplicate entry id");

    let mut v = base.clone();
    v.groups[1].deleted_at = Some(T0);
    assert!(v.validate().is_err(), "live entry inside a deleted group");

    let mut v = base.clone();
    v.groups[0].parent = Some(v.groups[1].id);
    assert!(v.validate().is_err(), "root with a parent");

    let mut v = base.clone();
    v.schema = 99;
    assert!(matches!(v.validate(), Err(Error::UnsupportedSchema(99))));

    let mut v = base;
    v.entries[0].color = Some(200);
    assert!(v.validate().is_err(), "colour out of range");
}

// ---- payload codec -----------------------------------------------------------------------------

fn rich_vault() -> Vault {
    let mut v = vault();
    let g = v.add_group(v.root(), "Banking", T0).unwrap();
    let mut f = fields("bank");
    f.tags = vec!["finance".into(), "Important".into()];
    f.notes = "line one\nline two — ünïcode ✓".into();
    f.custom = vec![CustomField {
        name: "PIN".into(),
        value: Secret::new("pin-7391"),
        protected: true,
    }];
    f.totp = Some(crate::Totp::from_base32("JBSWY3DPEHPK3PXP").unwrap());
    f.expires_at = Some(T0 + 90 * DAY);
    let id = v.add_entry(g, f, T0).unwrap();
    v.update_entry(id, T0 + 1, |f| f.username = "new-user".into())
        .unwrap();
    v.set_favourite(id, true, T0 + 1).unwrap();
    v.set_color(id, Some(7), T0 + 1).unwrap();
    v.add_attachment(id, "scan.bin", (0..=255).collect(), T0 + 2)
        .unwrap();
    let trash = v.add_entry(v.root(), fields("trash"), T0).unwrap();
    v.delete_entry(trash, T0 + 3).unwrap();
    v
}

#[test]
fn payload_roundtrips_everything() {
    let v = rich_vault();
    let bytes = v.to_payload().unwrap();
    let back = Vault::from_payload(&bytes).unwrap();
    assert_eq!(back.entries(), v.entries());
    assert_eq!(back.groups(), v.groups());
    assert_eq!((back.name(), back.root()), (v.name(), v.root()));
    assert_eq!(
        &back.to_payload().unwrap()[..],
        &bytes[..],
        "encoding is stable"
    );
}

#[test]
fn empty_fields_are_not_stored() {
    let mut v = vault();
    v.add_entry(
        v.root(),
        Fields {
            title: "only a title".into(),
            ..Fields::default()
        },
        T0,
    )
    .unwrap();
    let value: Value = ciborium::from_reader(&v.to_payload().unwrap()[..]).unwrap();
    let Value::Map(top) = value else {
        panic!("payload is a map")
    };
    let entries = top
        .iter()
        .find(|(k, _)| *k == Value::Text("entries".into()))
        .map(|(_, v)| v)
        .unwrap();
    let Value::Array(entries) = entries else {
        panic!("entries is an array")
    };
    let Value::Map(entry) = &entries[0] else {
        panic!("entry is a map")
    };
    let fields = entry
        .iter()
        .find(|(k, _)| *k == Value::Text("fields".into()))
        .map(|(_, v)| v)
        .unwrap();
    let Value::Map(fields) = fields else {
        panic!("fields is a map")
    };
    let keys: Vec<_> = fields
        .iter()
        .map(|(k, _)| k.as_text().unwrap().to_owned())
        .collect();
    assert_eq!(keys, ["title"], "only non-empty fields are written");
    let entry_keys: Vec<_> = entry
        .iter()
        .map(|(k, _)| k.as_text().unwrap().to_owned())
        .collect();
    for absent in ["history", "attachments", "favourite", "color", "deleted_at"] {
        assert!(
            !entry_keys.iter().any(|k| k == absent),
            "{absent} should be omitted when unset"
        );
    }
}

fn mutate(v: &Vault, change: impl FnOnce(&mut Vec<(Value, Value)>)) -> Vec<u8> {
    let mut value: Value = ciborium::from_reader(&v.to_payload().unwrap()[..]).unwrap();
    let Value::Map(map) = &mut value else {
        panic!("payload is a map")
    };
    change(map);
    let mut out = Vec::new();
    ciborium::into_writer(&value, &mut out).unwrap();
    out
}

#[test]
fn payload_rejects_unknown_fields_wrong_schema_and_garbage() {
    let v = rich_vault();

    let extra = mutate(&v, |m| {
        m.push((Value::Text("surprise".into()), Value::Integer(1.into())));
    });
    assert_eq!(Vault::from_payload(&extra).unwrap_err(), Error::Malformed);

    let newer = mutate(&v, |m| {
        for (k, val) in m.iter_mut() {
            if *k == Value::Text("schema".into()) {
                *val = Value::Integer(2.into());
            }
        }
    });
    assert_eq!(
        Vault::from_payload(&newer).unwrap_err(),
        Error::UnsupportedSchema(2)
    );

    let mut trailing = v.to_payload().unwrap().to_vec();
    trailing.push(0);
    assert_eq!(
        Vault::from_payload(&trailing).unwrap_err(),
        Error::Malformed
    );

    assert_eq!(Vault::from_payload(b"").unwrap_err(), Error::Malformed);
    assert_eq!(
        Vault::from_payload(b"not cbor at all").unwrap_err(),
        Error::Malformed
    );
    let truncated = v.to_payload().unwrap();
    assert_eq!(
        Vault::from_payload(&truncated[..truncated.len() / 2]).unwrap_err(),
        Error::Malformed
    );
}

#[test]
fn payload_rejects_duplicate_keys() {
    // Two values for one field would let a reader and a checker disagree about which one counts.
    let v = rich_vault();
    let doubled = mutate(&v, |m| {
        let name = m
            .iter()
            .find(|(k, _)| *k == Value::Text("name".into()))
            .cloned()
            .unwrap();
        m.push((name.0, Value::Text("Another name".into())));
    });
    assert_eq!(Vault::from_payload(&doubled).unwrap_err(), Error::Malformed);
    let doubled_schema = mutate(&v, |m| {
        m.push((Value::Text("schema".into()), Value::Integer(1.into())));
    });
    assert_eq!(
        Vault::from_payload(&doubled_schema).unwrap_err(),
        Error::Malformed
    );
}

#[test]
fn payload_rejects_deep_nesting_and_broken_rules() {
    // 200 nested one-element arrays: must hit the recursion limit, not the stack.
    let mut deep = vec![0x81u8; 200];
    deep.push(0x00);
    assert_eq!(Vault::from_payload(&deep).unwrap_err(), Error::Malformed);

    // Decodes fine as CBOR but breaks a data-model rule (an entry in a group that does not exist).
    let v = rich_vault();
    let bad = mutate(&v, |m| {
        for (k, val) in m.iter_mut() {
            if *k == Value::Text("entries".into()) {
                let Value::Array(entries) = val else { panic!() };
                let Value::Map(entry) = &mut entries[0] else {
                    panic!()
                };
                for (ek, ev) in entry.iter_mut() {
                    if *ek == Value::Text("group".into()) {
                        *ev = Value::Bytes(vec![9; 16]);
                    }
                }
            }
        }
    });
    assert!(matches!(Vault::from_payload(&bad), Err(Error::Invalid(_))));
}

#[test]
fn saving_refuses_an_invalid_vault() {
    let mut v = rich_vault();
    v.entries[0].group = GroupId::random().unwrap();
    assert!(v.to_payload().is_err());
}

#[test]
fn debug_output_never_contains_secrets() {
    let text = format!("{:?}", rich_vault());
    for secret in ["pw-bank", "pin-7391", "JBSWY3DP", "Hello"] {
        assert!(!text.contains(secret), "{secret} leaked into Debug output");
    }
}

// ---- sessions ------------------------------------------------------------------------------------

#[test]
fn session_roundtrip_with_normalised_password_and_keyfile() {
    let creds = Credentials::new("caf\u{00e9} pass", Some(b"key file contents"));
    let session = Session::create(rich_vault(), &creds, floor_params()).unwrap();
    assert!(session.is_dirty(), "a new vault is unsaved");
    let sealed = session.seal().unwrap();

    // The same password spelled with a decomposed accent opens it.
    let again = Credentials::new("cafe\u{0301} pass", Some(b"key file contents"));
    let reopened = Session::open(&sealed.bytes, &again).unwrap();
    assert!(!reopened.is_dirty());
    assert_eq!(reopened.vault().entries(), session.vault().entries());
    assert_eq!(reopened.kdf_params(), floor_params());
}

#[test]
fn session_rejects_wrong_or_missing_credentials() {
    let creds = Credentials::new("right", Some(b"kf"));
    let sealed = Session::create(vault(), &creds, floor_params())
        .unwrap()
        .seal()
        .unwrap();
    for wrong in [
        Credentials::new("wrong", Some(b"kf")),
        Credentials::new("right", None),
        Credentials::new("right", Some(b"other")),
        Credentials::new("RIGHT", Some(b"kf")),
    ] {
        assert_eq!(
            Session::open(&sealed.bytes, &wrong).unwrap_err(),
            Error::Authentication
        );
    }
    assert!(matches!(
        Session::create(vault(), &Credentials::new("", None), floor_params()),
        Err(Error::EmptyCredentials)
    ));
}

#[test]
fn dirty_tracking_follows_saves_and_edits() {
    let creds = Credentials::new("pw", None);
    let mut s = Session::create(vault(), &creds, floor_params()).unwrap();
    let first = s.seal().unwrap();
    s.mark_saved(first.revision);
    assert!(!s.is_dirty());

    let root = s.vault().root();
    s.vault_mut().add_entry(root, fields("a"), T0 + 1).unwrap();
    assert!(s.is_dirty());

    // An edit that lands while a save is in flight must not be marked as saved.
    let in_flight = s.seal().unwrap();
    s.vault_mut().add_entry(root, fields("b"), T0 + 2).unwrap();
    s.mark_saved(in_flight.revision);
    assert!(s.is_dirty());

    let last = s.seal().unwrap();
    s.mark_saved(last.revision);
    assert!(!s.is_dirty());
    assert_ne!(first.bytes, last.bytes);
    assert_eq!(
        Session::open(&last.bytes, &creds)
            .unwrap()
            .vault()
            .entries()
            .len(),
        2
    );
}

#[test]
fn every_seal_is_different_but_opens_the_same() {
    let creds = Credentials::new("pw", None);
    let s = Session::create(rich_vault(), &creds, floor_params()).unwrap();
    let (a, b) = (s.seal().unwrap(), s.seal().unwrap());
    assert_ne!(a.bytes, b.bytes);
    assert_eq!(a.revision, b.revision);
}

#[test]
fn changing_credentials_locks_out_the_old_ones() {
    let old = Credentials::new("old password", None);
    let new = Credentials::new("new password", Some(b"new key"));
    let mut s = Session::create(rich_vault(), &old, floor_params()).unwrap();
    let before = s.seal().unwrap();
    s.mark_saved(before.revision);

    s.change_credentials(&new, floor_params()).unwrap();
    assert!(s.is_dirty(), "changing credentials has to be saved");
    let after = s.seal().unwrap();

    assert_eq!(
        Session::open(&after.bytes, &old).unwrap_err(),
        Error::Authentication
    );
    assert!(Session::open(&after.bytes, &new).is_ok());
    assert!(
        Session::open(&before.bytes, &old).is_ok(),
        "the old file is untouched"
    );
    assert_ne!(
        &before.bytes[24..56],
        &after.bytes[24..56],
        "a fresh Argon2 salt is used"
    );
    assert!(matches!(
        s.change_credentials(&Credentials::new("", None), floor_params()),
        Err(Error::EmptyCredentials)
    ));
}

#[test]
fn a_file_with_a_valid_container_but_garbage_payload_is_rejected() {
    // Encrypt bytes that are not a vault; the container is fine, the payload is not.
    let creds = Credentials::new("pw", None);
    let (_, file) =
        crate::format::create(b"pw", None, floor_params(), b"definitely not cbor").unwrap();
    assert_eq!(Session::open(&file, &creds).unwrap_err(), Error::Malformed);
}

// ---- performance budget (run with: cargo test -p vault-core --release -- --ignored --nocapture) ----

/// Checks the plan's budget: decode + index 10k entries in under 150 ms, a search keystroke in under
/// 16 ms. Ignored by default because timings depend on the machine; run it in release mode.
#[test]
#[ignore = "timing test: run in release mode with --ignored"]
// Printing the measured times is the point of this test.
#[allow(clippy::print_stdout, clippy::cast_precision_loss)]
fn performance_budget_with_10k_entries() {
    use std::time::Instant;

    use crate::search::{Filter, SearchIndex};

    let mut v = vault();
    let root = v.root();
    let groups: Vec<_> = (0..40)
        .map(|i| v.add_group(root, &format!("Group {i}"), T0).unwrap())
        .collect();
    for i in 0..10_000 {
        let f = Fields {
            title: format!("Service number {i} account"),
            username: format!("user{i}@example.com"),
            password: Secret::new(format!("Pw-{i}-xK9#mQ2$vL7!nB4&")),
            url: format!("https://service{i}.example.com/login"),
            notes: format!(
                "Notes for item {i}: security question answers, recovery hints, and some more text."
            ),
            tags: vec![format!("tag{}", i % 25), "shared".to_owned()],
            custom: vec![CustomField {
                name: "PIN".into(),
                value: Secret::new("1234"),
                protected: true,
            }],
            ..Fields::default()
        };
        v.add_entry(groups[i % groups.len()], f, T0 + i64::try_from(i).unwrap())
            .unwrap();
    }

    let t = Instant::now();
    let payload = v.to_payload().unwrap();
    let encode = t.elapsed();

    let t = Instant::now();
    let loaded = Vault::from_payload(&payload).unwrap();
    let decode = t.elapsed();

    let t = Instant::now();
    let index = SearchIndex::build(&loaded);
    let build = t.elapsed();

    let queries = [
        "serv",
        "user77",
        "example.com",
        "tag7 shared",
        "recovery hints",
        "zzzz-no-match",
        "9999 account",
    ];
    let t = Instant::now();
    let mut found = 0;
    for _ in 0..20 {
        for text in queries {
            found += index
                .query(&Filter {
                    text: text.into(),
                    ..Filter::default()
                })
                .len();
        }
    }
    let per_query = t.elapsed() / (20 * u32::try_from(queries.len()).unwrap());

    println!(
        "payload size        : {:.1} MiB",
        payload.len() as f64 / 1_048_576.0
    );
    println!("encode (validate+CBOR): {encode:?}");
    println!("decode+validate     : {decode:?}   (budget with index: < 150 ms)");
    println!("index build         : {build:?}");
    println!("decode + index      : {:?}", decode + build);
    println!("search per keystroke: {per_query:?}   (budget: < 16 ms)   [{found} total hits]");

    assert!(
        decode + build < std::time::Duration::from_millis(150),
        "open + index over budget"
    );
    assert!(
        per_query < std::time::Duration::from_millis(16),
        "search over budget"
    );
}
