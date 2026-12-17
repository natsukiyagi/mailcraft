// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Mail sent from an IMAP account carries the owner's name in its From header, as recipients'
//! inboxes show it (#1628): the name given when the account was added, one set later in Account
//! Settings, one that has to be quoted or encoded, on a reply to mail that named the owner by
//! address alone, and from a sender address without a name of its own. What the fake SMTP server
//! was handed is read back as a recipient's program reads it. Fake servers and invented mail only.
#![cfg(not(target_arch = "wasm32"))]

#[allow(dead_code)]
#[path = "../../../crates/net/src/fake.rs"]
mod fake;

use fake::{Fake, FakeImap, FakeMailbox, FakeMessage, FakeSmtp, ImapWorld, SmtpWorld};
use mailcraft_engine::Session;
use mailcraft_engine::cmd::account::{apply_sync, sync_request};
use mailcraft_model::{Address, Id, Mailbox};
use serde_json::{Value, json};

const PASSWORD: &str = "hunter2";
const OWNER: &str = "noor@example.org";

fn mailbox(raw: &str, flags: &str, uid_validity: u32, messages: Vec<FakeMessage>) -> FakeMailbox {
    FakeMailbox { raw: raw.into(), flags: flags.into(), uid_validity, messages, refuse_open: false, next_uid: 0 }
}

struct Rig {
    _imap: FakeImap,
    smtp: FakeSmtp,
    s: Session,
    account: Id,
}

impl Rig {
    /// An account added with `fields` besides its address and servers; INBOX holds `inbox`.
    fn new(fields: Value, inbox: Vec<FakeMessage>) -> Rig {
        let imap = Fake::imap(ImapWorld {
            user: OWNER.into(),
            password: PASSWORD.into(),
            uidplus: true,
            mailboxes: vec![mailbox("INBOX", "\\HasNoChildren", 11, inbox), mailbox("Sent", "\\HasNoChildren \\Sent", 21, Vec::new())],
            ..Default::default()
        });
        let smtp = Fake::smtp(SmtpWorld { user: OWNER.into(), password: PASSWORD.into(), auth: true, ..Default::default() });
        let mut s = Session::at(Mailbox::with_local_account("", ""), 1_800_000_000, 0);
        let mut servers = json!({
            "email": OWNER,
            "incoming": {"host": "127.0.0.1", "port": imap.port, "security": "none"},
            "outgoing": {"host": "127.0.0.1", "port": smtp.port, "security": "none"},
        });
        if let (Some(m), Some(more)) = (servers.as_object_mut(), fields.as_object()) {
            m.extend(more.clone());
        }
        let account = s.run("account.add", &servers).unwrap()["id"].as_u64().unwrap();
        let mut rig = Rig { _imap: imap, smtp, s, account };
        rig.sync();
        rig
    }

    fn sync(&mut self) {
        let mut request = sync_request(&self.s, self.account).unwrap();
        request.password = PASSWORD.into();
        let taken = apply_sync(&mut self.s, mailcraft_net::sync(&request)).unwrap();
        assert!(taken["errors"].as_array().is_none_or(Vec::is_empty), "{taken}");
    }

    /// Writes a new message with `fields` (account, To, subject and body unless they say),
    /// sends it and runs Send/Receive: the From the server was handed, raw and as read.
    fn send(&mut self, fields: Value) -> (String, Address) {
        let mut made = json!({"account": self.account, "to": "kit@example.org", "subject": "Hello", "body": "Hello."});
        if let (Some(m), Some(more)) = (made.as_object_mut(), fields.as_object()) {
            m.extend(more.clone());
        }
        self.s.run("mail.new", &made).unwrap();
        self.s.run("compose.send", &json!({})).unwrap();
        self.handed()
    }

    /// Runs Send/Receive; the From of the last message the SMTP server was handed.
    fn handed(&mut self) -> (String, Address) {
        let before = self.smtp.world().delivered.len();
        self.sync();
        let world = self.smtp.world();
        assert_eq!(world.delivered.len(), before + 1, "one message handed over");
        let data = world.delivered.last().unwrap().data.clone();
        drop(world);
        from_of(&data)
    }
}

/// The From field of a message as it was handed over (unfolded), and the address a recipient's
/// program reads from it.
fn from_of(data: &str) -> (String, Address) {
    let head = data.split("\r\n\r\n").next().unwrap();
    let unfolded = head.replace("\r\n ", " ").replace("\r\n\t", " ");
    let line = unfolded.split("\r\n").find(|l| l.to_ascii_lowercase().starts_with("from:")).expect("a From field").to_string();
    let parsed = mailcraft_mime_model::parse(data.as_bytes());
    (line, parsed.from)
}

#[test]
fn a_new_message_carries_the_name_the_account_was_added_with() {
    let mut rig = Rig::new(json!({"displayName": "Noor Haddad"}), Vec::new());
    let (line, from) = rig.send(json!({}));
    assert_eq!(line, "From: Noor Haddad <noor@example.org>");
    assert_eq!(from, Address::new("Noor Haddad", OWNER));
}

#[test]
fn a_name_set_later_in_account_settings_is_the_one_sent() {
    // Added without a name: the address alone, as there is nothing else to send.
    let mut rig = Rig::new(json!({}), Vec::new());
    let (line, _) = rig.send(json!({"subject": "Before"}));
    assert_eq!(line, "From: noor@example.org");
    rig.s.run("account.edit", &json!({"id": rig.account, "displayName": "Noor Haddad"})).unwrap();
    let (line, from) = rig.send(json!({"subject": "After"}));
    assert_eq!(line, "From: Noor Haddad <noor@example.org>");
    assert_eq!(from, Address::new("Noor Haddad", OWNER));
    // And a name changed again goes as it now is.
    rig.s.run("account.edit", &json!({"id": rig.account, "displayName": "N. Haddad"})).unwrap();
    let (_, from) = rig.send(json!({"subject": "Changed"}));
    assert_eq!(from.name, "N. Haddad");
}

#[test]
fn a_name_that_must_be_quoted_or_encoded_still_reaches_the_recipient() {
    for name in ["Haddad, Noor", "Noor \"N\" Haddad", "Zoë Ångström", "ヌール・ハッダード", "Noor (home)"] {
        let mut rig = Rig::new(json!({"displayName": name}), Vec::new());
        let (line, from) = rig.send(json!({}));
        assert_eq!(from, Address::new(name, OWNER), "{name}: {line}");
        assert!(line.is_ascii(), "{name}: {line}");
    }
}

#[test]
fn a_name_with_line_breaks_never_breaks_the_header() {
    let mut rig = Rig::new(json!({"displayName": "Noor\r\nBcc: eve@example.org"}), Vec::new());
    let (line, from) = rig.send(json!({}));
    assert_eq!(from.email, OWNER, "{line}");
    let data = rig.smtp.world().delivered.last().unwrap().data.clone();
    let head = data.split("\r\n\r\n").next().unwrap().to_string();
    assert!(!head.lines().any(|l| l.to_ascii_lowercase().starts_with("bcc:")), "{head}");
    assert!(from.name.starts_with("Noor"), "{line}");
}

#[test]
fn a_reply_to_mail_that_named_the_owner_by_address_alone_carries_the_name() {
    let raw = "From: Kit Example <kit@example.org>\r\nTo: noor@example.org\r\nSubject: Lunch?\r\n\
               Date: Tue, 01 Jul 2025 10:00:00 +0000\r\nMessage-ID: <lunch@example.org>\r\n\r\nShall we?\r\n";
    let inbox = vec![FakeMessage {
        uid: 1,
        flags: String::new(),
        internal_date: " 1-Jul-2025 10:00:00 +0000".into(),
        body: raw.as_bytes().to_vec(),
        claimed_size: None,
    }];
    let mut rig = Rig::new(json!({"displayName": "Noor Haddad"}), inbox);
    let original = rig.s.mailbox.messages.values().find(|m| m.subject == "Lunch?").map(|m| m.id).expect("the message came down");
    rig.s.run("mail.reply", &json!({"id": original})).unwrap();
    rig.s.run("compose.send", &json!({})).unwrap();
    let (line, from) = rig.handed();
    assert_eq!(line, "From: Noor Haddad <noor@example.org>");
    assert_eq!(from, Address::new("Noor Haddad", OWNER));
}

#[test]
fn a_sender_address_without_a_name_of_its_own_carries_the_accounts() {
    let mut rig = Rig::new(json!({"displayName": "Noor Haddad"}), Vec::new());
    let set = json!({"id": rig.account, "addresses": [
        {"email": "desk@example.org"},
        {"email": "press@example.org", "displayName": "Press Desk"},
    ]});
    rig.s.run("account.setSenderAddresses", &set).unwrap();
    let (line, from) = rig.send(json!({"from": "desk@example.org", "subject": "From the desk"}));
    assert_eq!(line, "From: Noor Haddad <desk@example.org>");
    assert_eq!(from, Address::new("Noor Haddad", "desk@example.org"));
    let (line, _) = rig.send(json!({"from": "press@example.org", "subject": "From the press desk"}));
    assert_eq!(line, "From: Press Desk <press@example.org>");
}
