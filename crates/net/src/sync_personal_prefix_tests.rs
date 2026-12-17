// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A server that keeps every folder of the account under `INBOX.` or `INBOX/` (its personal
//! namespace, RFC 2342: Courier, Cyrus, cPanel, Dovecot so set up) shows them at the top, as other
//! mail programs do, and still knows each by the server's name (#2268). A server whose own
//! folders are at the top keeps a folder its owner put under the Inbox there.

use mailcraft_model::sync::ListedFolder;
use mailcraft_model::{AccountKind, Server};
use mailcraft_proto::imap::{Mailbox, Namespace, Namespaces};

use super::*;
use crate::fake::{Fake, FakeImap, FakeMailbox, ImapWorld};

const PASSWORD: &str = "hunter2";

fn mailbox(raw: &str, flags: &str) -> FakeMailbox {
    FakeMailbox { raw: raw.into(), flags: flags.into(), uid_validity: 7, messages: Vec::new(), refuse_open: false, next_uid: 0 }
}

/// The account's folders under `INBOX` and `d`: Sent by its name, Drafts and Trash by their
/// flags, and the owner's Projects with a folder inside it.
fn under_inbox(d: char, namespace: Option<&str>) -> ImapWorld {
    let mailboxes = vec![
        mailbox("INBOX", "\\HasChildren"),
        mailbox(&format!("INBOX{d}Sent"), "\\HasNoChildren"),
        mailbox(&format!("INBOX{d}Drafts"), "\\HasNoChildren \\Drafts"),
        mailbox(&format!("INBOX{d}Trash"), "\\HasNoChildren \\Trash"),
        mailbox(&format!("INBOX{d}Projects"), "\\HasChildren"),
        mailbox(&format!("INBOX{d}Projects{d}2024"), "\\HasNoChildren"),
    ];
    ImapWorld {
        user: "ada".into(),
        password: PASSWORD.into(),
        mailboxes,
        delimiter: Some(d),
        namespace: namespace.map(|prefix| (prefix.into(), d.to_string())),
        ..Default::default()
    }
}

fn request(imap: &FakeImap) -> SyncRequest {
    let account = Account {
        id: 7,
        email: "ada@example.org".into(),
        kind: AccountKind::Imap,
        incoming: Some(Server { host: "127.0.0.1".into(), port: imap.port, security: Security::None }),
        username: "ada".into(),
        ..Default::default()
    };
    SyncRequest { account, password: PASSWORD.into(), ..Default::default() }
}

/// Each listed folder as (path, parent, name, kind).
fn tree(listed: &[ListedFolder]) -> Vec<(String, String, String, FolderKind)> {
    listed.iter().map(|f| (f.remote.clone(), f.parent.clone(), f.name.clone(), f.kind)).collect()
}

fn listed_by(world: ImapWorld) -> Vec<(String, String, String, FolderKind)> {
    let imap = Fake::imap(world);
    let result = sync(&request(&imap));
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    tree(&result.listed)
}

fn at_top(d: char) -> Vec<(String, String, String, FolderKind)> {
    use FolderKind::*;
    let one = |remote: String, parent: &str, name: &str, kind| (remote, parent.to_string(), name.to_string(), kind);
    vec![
        one("INBOX".into(), "", "INBOX", Inbox),
        one(format!("INBOX{d}Sent"), "", "Sent", Sent),
        one(format!("INBOX{d}Drafts"), "", "Drafts", Drafts),
        one(format!("INBOX{d}Trash"), "", "Trash", Deleted),
        one(format!("INBOX{d}Projects"), "", "Projects", Custom),
        one(format!("INBOX{d}Projects{d}2024"), &format!("INBOX{d}Projects"), "2024", Custom),
    ]
}

/// The owner's report: with a personal namespace of `INBOX.` (or `INBOX/`), every folder was
/// shown under the Inbox with `INBOX` before it. They are at the top now, known by the server's
/// names, the Inbox is still the Inbox, and a folder inside one of them is still inside it.
#[test]
fn folders_under_the_personal_prefix_are_at_the_top() {
    for (d, prefix) in [('.', "INBOX."), ('/', "INBOX/"), ('.', "inbox."), ('.', "INBOX")] {
        assert_eq!(listed_by(under_inbox(d, Some(prefix))), at_top(d), "{prefix}");
    }
}

/// The server's NAMESPACE answer decides: one whose own folders are at the top (`""`) keeps a
/// folder the owner made under the Inbox there, Sent Items and all.
#[test]
fn a_server_with_folders_at_the_top_keeps_those_under_the_inbox_there() {
    use FolderKind::*;
    let tree = listed_by(under_inbox('/', Some("")));
    assert!(tree.contains(&("INBOX/Projects".into(), "INBOX".into(), "Projects".into(), Custom)), "{tree:?}");
    assert!(tree.contains(&("INBOX/Sent".into(), "INBOX".into(), "Sent".into(), Sent)), "{tree:?}");
}

/// Without a NAMESPACE answer, a server whose every mailbox but the Inbox is under it, its Sent,
/// Drafts or Trash among them, is taken for one that keeps the account's folders there.
#[test]
fn without_namespace_everything_under_the_inbox_is_at_the_top() {
    assert_eq!(listed_by(under_inbox('.', None)), at_top('.'));
}

/// Without a NAMESPACE answer, folders under the Inbox stay there when anything else is at the
/// top, or when none of them does a standard job: the owner may have put them there.
#[test]
fn without_namespace_a_folder_the_owner_put_under_the_inbox_stays() {
    use FolderKind::*;
    let mut world = under_inbox('/', None);
    world.mailboxes.push(mailbox("Archive", "\\HasNoChildren"));
    let tree = listed_by(world);
    assert!(tree.contains(&("INBOX/Sent".into(), "INBOX".into(), "Sent".into(), Sent)), "{tree:?}");
    assert!(tree.contains(&("INBOX/Projects".into(), "INBOX".into(), "Projects".into(), Custom)), "{tree:?}");

    let mut world = under_inbox('/', None);
    world.mailboxes.retain(|m| m.raw == "INBOX" || m.raw.starts_with("INBOX/Projects"));
    let tree = listed_by(world);
    assert!(tree.contains(&("INBOX/Projects".into(), "INBOX".into(), "Projects".into(), Custom)), "{tree:?}");
}

/// Hostile namespace answers and names never panic, and nothing but a folder directly under the
/// personal level is moved: not the Inbox, not a deeper folder, not another's, not a name that
/// only begins like it (`INBOXES.x`), not one with another delimiter.
#[test]
fn odd_prefixes_and_names_are_left_alone() {
    let ns = |prefix: &str, delimiter| Namespace { prefix: prefix.into(), delimiter };
    let own = |name: &str, d: Option<char>| Mailbox { name: name.into(), raw: name.into(), delimiter: d, flags: Vec::new() };
    for personal in [ns("", Some('.')), ns(".", Some('.')), ns("INBOX.", None), ns(&"x".repeat(10_000), Some('.')), ns("&AOk-.", Some('.'))] {
        let others = Others::of(&Namespaces { personal: vec![personal.clone()], ..Default::default() });
        assert!(!others.at_own_top("", Some('.')), "{personal:?}");
        assert!(!others.at_own_top("INBOX", Some('.')), "{personal:?}");
    }
    let others =
        Others::of(&Namespaces { personal: vec![ns("INBOX.", Some('.'))], other_users: vec![ns("INBOX.shared.", Some('.'))], ..Default::default() });
    let names = ["INBOX", "INBOX.", "INBOX..", "INBOXES.x", "INBOX.a.b", "INBOX.shared.bob", "INBOX/x", "INBOX.Sent"];
    let mailboxes: Vec<Mailbox> = names.iter().map(|n| own(n, Some('.'))).chain([own("INBOX/x", Some('/')), own("INBOX.y", None)]).collect();
    let plan = planned(&mailboxes, &[], false, &others);
    let listed = listed(&plan, &others, false);
    let parent = |remote: &str| listed.iter().find(|f| f.remote == remote).map(|f| f.parent.as_str());
    assert_eq!(parent("INBOX.Sent"), Some(""));
    assert_eq!(parent("INBOX.a.b"), Some("INBOX.a"));
    assert_eq!(parent("INBOXES.x"), Some("INBOXES"));
    assert_eq!(parent("INBOX.shared.bob"), Some("INBOX.shared"));
    assert_eq!(parent("INBOX.y"), Some(""));
    // A guess never overrules the server's answer, and finds nothing in a list of nothing.
    assert!(!Others::default().guessing_own_level(&[]).at_own_top("INBOX", Some('.')));
    let mixed = [own("INBOX", Some('.')), own("INBOX.Sent", Some('.')), own("INBOX/Trash", Some('/'))];
    assert!(!Others::default().guessing_own_level(&mixed).at_own_top("INBOX", Some('.')));
}
