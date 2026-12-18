// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! #1175: a Microsoft account's draft sent here as that draft (`…/messages/{id}/send`) is kept in
//! Sent Items as the message sent. When a whole run reads the server taking it out of Drafts
//! before Sent Items lists it, the removal is the server filing it, not a deletion: the message
//! stays in Sent Items, with what was fetched of it, and the listing that comes later is the same
//! message. One the server never lists (deleted there meanwhile) still goes, a few runs on.

use mailcraft_model::sync::{DraftDone, SendDone, SendOutcome, ServerDraft, ServerMessage};
use mailcraft_model::{AccountKind, Address, FolderKind, Mailbox, ServerFolder};

use super::*;

const MESSAGE_ID: &str = "draft-1@mail.example";

/// A Microsoft account whose Drafts and Sent Items its server knows as `FD` and `FS`.
fn mailbox() -> (Mailbox, Id) {
    let mut mb = Mailbox::with_local_account("avery@mail.example", "Avery");
    let account = mb.accounts[0].id;
    mb.accounts[0].kind = AccountKind::Microsoft;
    for (kind, id) in [(FolderKind::Drafts, "FD"), (FolderKind::Sent, "FS")] {
        let folder = mb.folder_of_kind(account, kind).unwrap();
        mb.folder_mut(folder).unwrap().server = Some(ServerFolder { id: id.into(), ..Default::default() });
    }
    (mb, account)
}

/// A page of folder `folder`'s delta with one message, `isDraft` as the server says it, with the
/// Message-ID `message_id`.
fn page(folder: &str, id: &str, draft: Option<bool>, change_key: &str, message_id: &str) -> MessagePage {
    let server = ServerMessage { id: id.into(), folder: folder.into(), change_key: change_key.into(), read: Some(true), ..Default::default() };
    let message = GraphMessage {
        server,
        subject: "Quarterly figures".into(),
        to: vec![Address::new("Kit", "kit@example.org")],
        draft,
        message_id: format!("<{message_id}>"),
        ..Default::default()
    };
    MessagePage { folder: folder.into(), messages: vec![message], ..Default::default() }
}

fn removed(folder: &str, id: &str) -> MessagePage {
    MessagePage { folder: folder.into(), removed: vec![id.into()], ..Default::default() }
}

/// The draft `AAkD1`, come down from Drafts and fetched whole, sent here as that draft: in Sent
/// Items here, its server still having it in Drafts. Its id here.
fn sent_here(mb: &mut Mailbox, account: Id, index: &mut ServerIndex) -> Id {
    take_page(mb, index, account, &page("FD", "AAkD1", Some(true), "CK1", MESSAGE_ID), &mut Down::default());
    let drafts = mb.folder_of_kind(account, FolderKind::Drafts).unwrap();
    let id = mb.messages_in(drafts).next().unwrap().id;
    let mime = format!(
        "From: avery@mail.example\r\nTo: kit@example.org\r\nMessage-ID: <{MESSAGE_ID}>\r\nSubject: Quarterly figures\r\n\r\nThe figures are in.\r\n"
    );
    assert!(take_fetched(mb, index, account, "AAkD1", mime.as_bytes()));
    let outbox = mb.folder_of_kind(account, FolderKind::Outbox).unwrap();
    {
        // As compose leaves it when the owner sends it.
        let m = mb.message_mut(id).unwrap();
        (m.folder, m.draft) = (outbox, false);
        m.server_draft = Some(ServerDraft { pending: true, marker: "mc-1".into(), ..Default::default() });
    }
    let done = SendDone {
        message: id,
        outcome: SendOutcome::Sent,
        draft: Some(DraftDone { id: "AAkD1".into(), ..Default::default() }),
        draft_left: String::new(),
        blind_sent: Vec::new(),
    };
    super::super::graph_send::send_done(mb, account, &done, mailcraft_i18n::Lang::English, &mut Vec::new());
    let m = mb.message(id).unwrap();
    assert!(m.sent_here && !m.unfetched && m.server.as_ref().is_some_and(|s| s.folder == "FD"));
    id
}

/// What Sent Items holds here: each message's id, whether it is a draft, and whether it is still
/// to be fetched.
fn in_sent(mb: &Mailbox, account: Id) -> Vec<(Id, bool, bool)> {
    let sent = mb.folder_of_kind(account, FolderKind::Sent).unwrap();
    mb.messages_in(sent).map(|m| (m.id, m.draft, m.unfetched)).collect()
}

fn sweep_run(mb: &mut Mailbox, account: Id) -> Down {
    let mut down = Down::default();
    sweep(mb, account, None, &mut down);
    down
}

/// The issue's case: the Drafts removal, then the sweep that ends the run, then the Sent Items
/// listing in the next run. The same local message, whole, in Sent Items throughout.
#[test]
fn a_sent_draft_removed_from_drafts_before_sent_items_lists_it_stays_the_message_sent() {
    let (mut mb, account) = mailbox();
    let mut index = ServerIndex::default();
    let id = sent_here(&mut mb, account, &mut index);
    assert_eq!(in_sent(&mb, account), vec![(id, false, false)]);
    // The Drafts delta says it left; the Sent Items delta has nothing yet. The run ends.
    let mut down = Down::default();
    take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut down);
    assert_eq!(down.gone, 0, "the server filing a sent draft was counted as its deletion");
    let down = sweep_run(&mut mb, account);
    assert_eq!(down.removed, 0, "the sweep took away the message sent");
    assert_eq!(in_sent(&mb, account), vec![(id, false, false)], "the message sent left Sent Items, or lost its body");
    // A listing of it as a draft in Drafts from before the filing is still not followed.
    take_page(&mut mb, &mut index, account, &page("FD", "AAkD1", Some(true), "CK1", MESSAGE_ID), &mut Down::default());
    assert_eq!(in_sent(&mb, account), vec![(id, false, false)]);
    // The next run: Sent Items lists it, under its id.
    let mut down = Down::default();
    take_page(&mut mb, &mut index, account, &page("FS", "AAkD1", Some(false), "CK2", MESSAGE_ID), &mut down);
    assert_eq!(down.new, 0, "the Sent Items listing came down as a new message");
    assert_eq!(in_sent(&mb, account), vec![(id, false, false)], "not the same, whole, message once listed");
    let m = mb.message(id).unwrap();
    assert!(m.server.as_ref().is_some_and(|s| s.id == "AAkD1" && s.folder == "FS" && !s.gone));
    assert!(!m.sent_here && m.filing == 0, "listed, it is a message as any other");
    assert_eq!(sweep_run(&mut mb, account).removed, 0);
    // Deleted there later: it goes here too.
    take_page(&mut mb, &mut index, account, &removed("FS", "AAkD1"), &mut Down::default());
    assert_eq!(sweep_run(&mut mb, account).removed, 1);
    assert!(mb.message(id).is_none());
}

/// The same, the server filing the copy under an id of its own: the listing is the message sent,
/// taken by its Message-ID, never a second one.
#[test]
fn a_sent_copy_listed_under_another_id_is_taken_by_its_message_id() {
    let (mut mb, account) = mailbox();
    let mut index = ServerIndex::default();
    let id = sent_here(&mut mb, account, &mut index);
    take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
    sweep_run(&mut mb, account);
    let mut down = Down::default();
    take_page(&mut mb, &mut index, account, &page("FS", "AAkS9", Some(true), "CK2", MESSAGE_ID), &mut down);
    assert_eq!(down.new, 0, "the copy came down as a second message");
    assert_eq!(in_sent(&mb, account), vec![(id, false, false)]);
    let m = mb.message(id).unwrap();
    assert!(m.server.as_ref().is_some_and(|s| s.id == "AAkS9" && s.folder == "FS" && !s.gone));
    assert!(!m.sent_here && m.filing == 0);
    // Further runs keep it, and its old id names nothing now.
    for _ in 0..FILING_RUNS + 1 {
        assert_eq!(sweep_run(&mut mb, account).removed, 0);
    }
    take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
    assert_eq!(sweep_run(&mut mb, account).removed, 0);
    assert_eq!(in_sent(&mb, account), vec![(id, false, false)]);
    // Before the Drafts removal too: a copy listed under its own id while the server still has the
    // draft in Drafts is the message sent.
    let (mut mb, account) = mailbox();
    let mut index = ServerIndex::default();
    let id = sent_here(&mut mb, account, &mut index);
    let mut down = Down::default();
    take_page(&mut mb, &mut index, account, &page("FS", "AAkS9", Some(true), "CK2", MESSAGE_ID), &mut down);
    assert_eq!((down.new, in_sent(&mb, account)), (0, vec![(id, false, false)]));
    take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
    assert_eq!(sweep_run(&mut mb, account).removed, 0);
    assert_eq!(in_sent(&mb, account), vec![(id, false, false)]);
}

/// Another message in Sent Items with another Message-ID (or none) is never taken for the
/// message sent, whatever its subject and recipients.
#[test]
fn a_listing_with_another_message_id_is_not_the_message_sent() {
    for other in ["someone-else@example.org", ""] {
        let (mut mb, account) = mailbox();
        let mut index = ServerIndex::default();
        let id = sent_here(&mut mb, account, &mut index);
        take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
        let mut listed = page("FS", "AAkS9", Some(false), "CK2", other);
        if other.is_empty() {
            listed.messages[0].message_id.clear();
        }
        let mut down = Down::default();
        take_page(&mut mb, &mut index, account, &listed, &mut down);
        assert_eq!(down.new, 1, "{other:?}");
        let m = mb.message(id).unwrap();
        assert!(m.server.as_ref().is_some_and(|s| s.id == "AAkD1") && m.filing > 0, "{other:?}");
    }
}

/// One the server never lists in Sent Items (deleted there before this mailbox saw it filed) is
/// not kept for ever: it goes once its wait is over, a listing afresh or not.
#[test]
fn a_sent_draft_the_server_never_lists_goes_after_its_wait() {
    for afresh in [false, true] {
        let (mut mb, account) = mailbox();
        let mut index = ServerIndex::default();
        let id = sent_here(&mut mb, account, &mut index);
        take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
        for run in 1..FILING_RUNS {
            if afresh {
                let empty = MessagePage { folder: "FS".into(), afresh: true, caught_up: true, ..Default::default() };
                take_page(&mut mb, &mut index, account, &empty, &mut Down::default());
            }
            assert_eq!(sweep_run(&mut mb, account).removed, 0, "run {run}, afresh {afresh}");
            assert_eq!(in_sent(&mb, account), vec![(id, false, false)]);
        }
        assert_eq!(sweep_run(&mut mb, account).removed, 1, "kept a message the server has deleted (afresh {afresh})");
        assert!(mb.message(id).is_none());
    }
}

/// Deleted from Sent Items there while it waits: the server's word, it goes with that run.
#[test]
fn a_sent_draft_deleted_from_sent_items_while_it_waits_goes() {
    let (mut mb, account) = mailbox();
    let mut index = ServerIndex::default();
    let id = sent_here(&mut mb, account, &mut index);
    take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
    sweep_run(&mut mb, account);
    take_page(&mut mb, &mut index, account, &removed("FS", "AAkD1"), &mut Down::default());
    assert_eq!(sweep_run(&mut mb, account).removed, 1);
    assert!(mb.message(id).is_none());
}

/// The wait is kept when the mailbox is saved and opened again, and a hostile count in a file is
/// held to the wait's length.
#[test]
fn the_wait_for_the_filing_survives_a_reopen_and_is_bounded() {
    let (mut mb, account) = mailbox();
    let mut index = ServerIndex::default();
    let id = sent_here(&mut mb, account, &mut index);
    take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
    let mut mb = crate::io::read_mailbox(&crate::io::write_mailbox(&mb).unwrap()).unwrap();
    let m = mb.message(id).unwrap();
    assert!(m.filing == FILING_RUNS && m.sent_here && m.server.as_ref().is_some_and(|s| s.folder == "FS"));
    let mut index = ServerIndex::default();
    sweep_run(&mut mb, account);
    take_page(&mut mb, &mut index, account, &page("FS", "AAkD1", Some(false), "CK2", MESSAGE_ID), &mut Down::default());
    assert_eq!(in_sent(&mb, account), vec![(id, false, false)]);
    assert_eq!(mb.message(id).unwrap().filing, 0);
    // A file that says it waits for ever waits no longer than any other.
    let (mut mb, account) = mailbox();
    let mut index = ServerIndex::default();
    let id = sent_here(&mut mb, account, &mut index);
    take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
    mb.message_mut(id).unwrap().filing = u8::MAX;
    for _ in 1..FILING_RUNS {
        assert_eq!(sweep_run(&mut mb, account).removed, 0);
    }
    assert_eq!(sweep_run(&mut mb, account).removed, 1);
}

/// Moved by the owner while it waits: the move goes up as any other, and the wait ends.
#[test]
fn a_sent_draft_moved_by_the_owner_while_it_waits_is_moved_as_any_other() {
    let (mut mb, account) = mailbox();
    let mut index = ServerIndex::default();
    let id = sent_here(&mut mb, account, &mut index);
    take_page(&mut mb, &mut index, account, &removed("FD", "AAkD1"), &mut Down::default());
    let inbox = mb.folder_of_kind(account, FolderKind::Inbox).unwrap();
    mb.move_message(id, inbox).unwrap();
    let m = mb.message(id).unwrap();
    assert!(m.filing == 0 && !m.sent_here);
}
