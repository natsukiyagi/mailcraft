// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A message an IMAP account sends to its own address leaves the Outbox like any other (#1686):
//! it goes once, waits in Sent Items, and the copy that comes back to the Inbox under the same
//! Message-ID is new mail of its own, never taken for the sent copy, nor the sent copy for it,
//! and never makes the message go again. Fake servers and invented mail only.
#![cfg(not(target_arch = "wasm32"))]

#[allow(dead_code)]
#[path = "../../../crates/net/src/fake.rs"]
mod fake;

use fake::{Fake, FakeImap, FakeMailbox, FakeSmtp, ImapWorld, SmtpWorld};
use mailcraft_engine::Session;
use mailcraft_engine::cmd::account::{apply_sync, sync_request};
use mailcraft_model::{FolderKind, Id, Mailbox};
use serde_json::json;

const PASSWORD: &str = "hunter2";

fn mailbox(raw: &str, flags: &str, uid_validity: u32) -> FakeMailbox {
    FakeMailbox { raw: raw.into(), flags: flags.into(), uid_validity, messages: Vec::new(), refuse_open: false, next_uid: 0 }
}

struct Rig {
    imap: FakeImap,
    smtp: FakeSmtp,
    s: Session,
    account: Id,
}

impl Rig {
    /// With a server that says where it put an appended message (UIDPLUS) or not.
    fn new(uidplus: bool) -> Rig {
        let imap = Fake::imap(ImapWorld {
            user: "ada@example.org".into(),
            password: PASSWORD.into(),
            uidplus,
            can_move: true,
            mailboxes: vec![mailbox("INBOX", "\\HasNoChildren", 11), mailbox("Sent", "\\HasNoChildren \\Sent", 21)],
            ..Default::default()
        });
        let smtp = Fake::smtp(SmtpWorld { user: "ada@example.org".into(), password: PASSWORD.into(), auth: true, ..Default::default() });
        let mut s = Session::at(Mailbox::with_local_account("", ""), 1_800_000_000, 0);
        let servers = json!({
            "email": "ada@example.org", "displayName": "Ada",
            "incoming": {"host": "127.0.0.1", "port": imap.port, "security": "none"},
            "outgoing": {"host": "127.0.0.1", "port": smtp.port, "security": "none"},
        });
        let account = s.run("account.add", &servers).unwrap()["id"].as_u64().unwrap();
        let mut rig = Rig { imap, smtp, s, account };
        assert_eq!(rig.sync(), Vec::<String>::new());
        rig
    }

    fn sync(&mut self) -> Vec<String> {
        let mut request = sync_request(&self.s, self.account).unwrap();
        request.password = PASSWORD.into();
        let result = mailcraft_net::sync(&request);
        let taken = apply_sync(&mut self.s, result).unwrap();
        taken["errors"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(str::to_string)).collect()
    }

    fn folder(&self, kind: FolderKind) -> Id {
        self.s.mailbox.folder_of_kind(self.account, kind).unwrap()
    }

    /// How many messages titled `subject` the folder of `kind` has here.
    fn in_folder(&self, kind: FolderKind, subject: &str) -> usize {
        let folder = self.folder(kind);
        self.s.mailbox.messages.values().filter(|m| m.folder == folder && m.subject == subject).count()
    }

    /// The message SMTP was handed reaches the account's own INBOX, as the server delivers it.
    fn delivered_comes_back(&self) {
        let data = self.smtp.world().delivered.last().map(|d| d.data.clone()).unwrap();
        let mut world = self.imap.world();
        let inbox = world.mailbox("INBOX");
        let uid = inbox.messages.iter().map(|m| m.uid).max().unwrap_or(0) + 100;
        inbox.messages.push(fake::FakeMessage {
            uid,
            flags: String::new(),
            internal_date: " 7-Jul-2025 09:00:00 +0000".into(),
            body: data.into_bytes(),
            claimed_size: None,
        });
    }
}

#[test]
fn a_message_to_the_accounts_own_address_leaves_the_outbox_and_comes_back_as_new_mail() {
    for uidplus in [true, false] {
        // (As typed, picked, and pasted with the marks that come along with an address copied
        // from a page or another program.)
        for to in [
            "ada@example.org",
            "Ada <ada@example.org>",
            "ADA@Example.ORG",
            "kit@example.org; ada@example.org",
            "\u{202a}ada@example.org\u{202c}",
            "Ada <\u{2068}ada@example.org\u{2069}>",
            "ada@example.org\u{200b}",
        ] {
            let mut rig = Rig::new(uidplus);
            let made = json!({"account": rig.account, "to": to, "subject": "To myself", "body": "A note."});
            rig.s.run("mail.new", &made).unwrap();
            rig.s.run("compose.send", &json!({})).unwrap();
            assert_eq!(rig.in_folder(FolderKind::Outbox, "To myself"), 1, "{to}: waits in the Outbox");
            let said = rig.sync();
            assert_eq!(said, Vec::<String>::new(), "{to}, uidplus {uidplus}");
            let recipients: Vec<Vec<String>> = rig.smtp.world().delivered.iter().map(|d| d.recipients.clone()).collect();
            assert_eq!(recipients.len(), 1, "{to}: sent once");
            assert!(recipients[0].iter().any(|r| r.eq_ignore_ascii_case("ada@example.org")), "{to}: {recipients:?}");
            assert_eq!(rig.in_folder(FolderKind::Outbox, "To myself"), 0, "{to}: out of the Outbox");
            assert_eq!(rig.in_folder(FolderKind::Sent, "To myself"), 1, "{to}: in Sent Items");

            // The server hands it to the account's own INBOX; the next runs take it in as new mail.
            rig.delivered_comes_back();
            for _ in 0..3 {
                assert_eq!(rig.sync(), Vec::<String>::new(), "{to}, uidplus {uidplus}");
            }
            let at = (
                rig.in_folder(FolderKind::Outbox, "To myself"),
                rig.in_folder(FolderKind::Sent, "To myself"),
                rig.in_folder(FolderKind::Inbox, "To myself"),
                rig.smtp.world().delivered.len(),
            );
            assert_eq!(at, (0, 1, 1, 1), "{to}, uidplus {uidplus}: (Outbox, Sent Items, Inbox, sent)");
        }
    }
}

/// An address the outgoing server can't be given is said at Send, and the message stays open to
/// be put right rather than waiting in the Outbox for ever, told again at every Send/Receive
/// (#1686).
#[test]
fn an_address_the_outgoing_server_cant_be_given_is_said_at_send_and_never_waits_in_the_outbox() {
    for to in ["ada@exämple.org", "Ada <ada@example.org>>", "jürgen@example.org"] {
        let mut rig = Rig::new(true);
        let made = json!({"account": rig.account, "to": to, "subject": "Not sendable", "body": "A note."});
        rig.s.run("mail.new", &made).unwrap();
        // (Sent even past a warning that the address looks like another.)
        let why = rig.s.run("compose.send", &json!({"confirmed": true})).unwrap_err().to_string();
        assert!(why.contains("on the To line isn't an e-mail address"), "{to}: {why}");
        assert_eq!(rig.in_folder(FolderKind::Outbox, "Not sendable"), 0, "{to}");
        assert!(rig.s.compose.is_some(), "{to}: still being written");
        assert_eq!(rig.sync(), Vec::<String>::new(), "{to}");
        assert_eq!(rig.smtp.world().delivered.len(), 0, "{to}");
    }
}
