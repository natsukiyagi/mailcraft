// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The folders of a server that keeps them all under `INBOX.` (its personal namespace, #2268),
//! which an earlier version put under the Inbox or at the top under their path
//! (`INBOX › Drafts`), go to the top under their own names once the listing has them there:
//! the same folders, following the same mailboxes, nothing made twice.
use mailcraft_model::sync::{FolderDelta, ListedFolder, SyncResult};
use mailcraft_model::{FolderKind, Id};
use mailcraft_time::{Date, DateTime};
use serde_json::json;

use crate::*;

fn now() -> i64 {
    DateTime::new(Date::new(2026, 10, 14).unwrap(), 16, 0, 0).unwrap().to_timestamp(0)
}

fn listed(remote: &str, kind: FolderKind, parent: &str, name: &str) -> ListedFolder {
    ListedFolder { remote: remote.into(), kind, parent: parent.into(), name: name.into(), holds_only: false, theirs: false }
}

fn delta(remote: &str, kind: FolderKind) -> FolderDelta {
    FolderDelta { remote: remote.into(), kind, uid_validity: 7, complete: true, ..Default::default() }
}

/// The account's folders that follow the server, as (path, parent's path, name).
fn tree(s: &Session, account: Id) -> Vec<(String, String, String)> {
    let folders: Vec<_> = s.mailbox.folders.iter().filter(|f| f.account == account && !f.remote.is_empty()).collect();
    let path = |id: Option<Id>| id.and_then(|id| folders.iter().find(|f| f.id == id)).map(|f| f.remote.clone()).unwrap_or_default();
    let mut out: Vec<_> = folders.iter().map(|f| (f.remote.clone(), path(f.parent), f.name.clone())).collect();
    out.sort();
    out
}

fn ids(s: &Session, account: Id) -> Vec<(String, Id)> {
    let mut out: Vec<_> =
        s.mailbox.folders.iter().filter(|f| f.account == account && !f.remote.is_empty()).map(|f| (f.remote.clone(), f.id)).collect();
    out.sort();
    out
}

fn want(r: &str, p: &str, n: &str) -> (String, String, String) {
    (r.to_string(), p.to_string(), n.to_string())
}

#[test]
fn folders_an_earlier_version_put_under_the_inbox_go_to_the_top() {
    for d in ['.', '/'] {
        let mut s = Session::at(sample::mailbox(now(), 0), now(), 0);
        let added = s.run("account.add", &json!({"email": "ada@example.org", "incoming": {"host": "imap.example.org"}})).unwrap();
        let a = added["id"].as_u64().unwrap();
        let (projects, year, drafts) = (format!("INBOX{d}Projects"), format!("INBOX{d}Projects{d}2024"), format!("INBOX{d}Drafts"));
        // What an earlier version listed: every folder under the Inbox.
        let old = SyncResult {
            account: a,
            listed: vec![
                listed("INBOX", FolderKind::Inbox, "", "INBOX"),
                listed(&projects, FolderKind::Custom, "INBOX", "Projects"),
                listed(&year, FolderKind::Custom, &projects, "2024"),
                listed(&drafts, FolderKind::Drafts, "INBOX", "Drafts"),
            ],
            folders: vec![
                delta("INBOX", FolderKind::Inbox),
                delta(&projects, FolderKind::Custom),
                delta(&year, FolderKind::Custom),
                delta(&drafts, FolderKind::Drafts),
            ],
            ..Default::default()
        };
        cmd::account::apply_sync(&mut s, old).unwrap();
        assert!(tree(&s, a).contains(&want(&projects, "INBOX", "Projects")), "{:?}", tree(&s, a));
        let before = ids(&s, a);

        // The listing now has them at the top, as the server's namespace says.
        let new = vec![
            listed("INBOX", FolderKind::Inbox, "", "INBOX"),
            listed(&projects, FolderKind::Custom, "", "Projects"),
            listed(&year, FolderKind::Custom, &projects, "2024"),
            listed(&drafts, FolderKind::Drafts, "", "Drafts"),
        ];
        for _ in 0..2 {
            cmd::account::apply_sync(&mut s, SyncResult { account: a, listed: new.clone(), partial: true, ..Default::default() }).unwrap();
            let tree = tree(&s, a);
            assert!(tree.contains(&want(&projects, "", "Projects")), "{tree:?}");
            assert!(tree.contains(&want(&year, &projects, "2024")), "{tree:?}");
            assert_eq!(ids(&s, a), before);
        }
    }
}

#[test]
fn a_folder_kept_at_the_top_under_its_path_takes_its_own_name() {
    let mut s = Session::at(sample::mailbox(now(), 0), now(), 0);
    let added = s.run("account.add", &json!({"email": "ada@example.org", "incoming": {"host": "imap.example.org"}})).unwrap();
    let a = added["id"].as_u64().unwrap();
    // A folder made before its parent was known: at the top, named by its whole path.
    let old = SyncResult {
        account: a,
        listed: vec![listed("INBOX/Clients", FolderKind::Custom, "INBOX", "Clients")],
        folders: vec![delta("INBOX/Clients", FolderKind::Custom)],
        ..Default::default()
    };
    cmd::account::apply_sync(&mut s, old).unwrap();
    let flat = tree(&s, a);
    assert!(flat.iter().any(|(remote, parent, name)| remote == "INBOX/Clients" && parent.is_empty() && name != "Clients"), "{flat:?}");
    let new = vec![listed("INBOX", FolderKind::Inbox, "", "INBOX"), listed("INBOX/Clients", FolderKind::Custom, "", "Clients")];
    cmd::account::apply_sync(&mut s, SyncResult { account: a, listed: new, partial: true, ..Default::default() }).unwrap();
    assert!(tree(&s, a).contains(&want("INBOX/Clients", "", "Clients")), "{:?}", tree(&s, a));
}

/// A folder the owner keeps under the Inbox on a server whose folders are at the top stays there,
/// and one whose name is taken at the top stays where it is.
#[test]
fn a_folder_the_listing_keeps_under_the_inbox_stays_there() {
    let mut s = Session::at(sample::mailbox(now(), 0), now(), 0);
    let added = s.run("account.add", &json!({"email": "ada@example.org", "incoming": {"host": "imap.example.org"}})).unwrap();
    let a = added["id"].as_u64().unwrap();
    let listing = vec![
        listed("INBOX", FolderKind::Inbox, "", "INBOX"),
        listed("INBOX/Projects", FolderKind::Custom, "INBOX", "Projects"),
        listed("INBOX/Notes", FolderKind::Custom, "INBOX", "Notes"),
        listed("Notes", FolderKind::Custom, "", "Notes"),
    ];
    let folders = vec![
        delta("INBOX", FolderKind::Inbox),
        delta("INBOX/Projects", FolderKind::Custom),
        delta("INBOX/Notes", FolderKind::Custom),
        delta("Notes", FolderKind::Custom),
    ];
    cmd::account::apply_sync(&mut s, SyncResult { account: a, listed: listing.clone(), folders, ..Default::default() }).unwrap();
    cmd::account::apply_sync(&mut s, SyncResult { account: a, listed: listing, partial: true, ..Default::default() }).unwrap();
    let tree = tree(&s, a);
    assert!(tree.contains(&want("INBOX/Projects", "INBOX", "Projects")), "{tree:?}");
    // Listed at the top now, but its name is another's there.
    let mut moved = tree.clone();
    let new = vec![
        listed("INBOX", FolderKind::Inbox, "", "INBOX"),
        listed("INBOX/Projects", FolderKind::Custom, "INBOX", "Projects"),
        listed("INBOX/Notes", FolderKind::Custom, "", "Notes"),
        listed("Notes", FolderKind::Custom, "", "Notes"),
    ];
    cmd::account::apply_sync(&mut s, SyncResult { account: a, listed: new, partial: true, ..Default::default() }).unwrap();
    moved.sort();
    assert_eq!(self::tree(&s, a), moved);
}
