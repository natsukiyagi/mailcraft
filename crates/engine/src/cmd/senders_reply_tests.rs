// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Whom a reply to mail sent to one of the account's other sender addresses goes to (#2888):
//! the sender, never the owner's own alias, from the alias; and Reply All leaves the alias out.

use mailcraft_model::{FolderKind, Id};
use serde_json::json;

use crate::Session;

const OWN: &str = "user@example.org";
const ALIAS: &str = "alias@example.org";
const SENDER: &str = "sender@external.example";

/// A session with an IMAP account (`OWN`) that also sends from `ALIAS`; its id.
fn session() -> (Session, Id) {
    let mut s = Session::empty();
    let id = s
        .run(
            "account.add",
            &json!({"email": OWN, "displayName": "User", "incoming": {"host": "imap.example.org"}, "outgoing": {"host": "smtp.example.org"}}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    s.run("account.setSenderAddresses", &json!({"id": id, "addresses": [{"email": ALIAS, "displayName": "Alias"}]})).unwrap();
    (s, id)
}

/// A message as the IMAP server hands it over, `head` on top, put in the account's Inbox.
fn arrived(s: &mut Session, account: Id, head: &str) -> Id {
    let raw = format!(
        "{head}Return-Path: <{SENDER}>\r\nDelivered-To: {OWN}\r\nReceived: from mx.example.org by imap.example.org\r\n\
         Subject: Hello\r\nMessage-ID: <2888@external.example>\r\nDate: Mon, 1 Jun 2026 10:00:00 +0000\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n<p>Hello there</p>\r\n"
    );
    let mut m = mailcraft_mime_model::parse_fetched(raw.as_bytes());
    m.folder = s.mailbox.folder_of_kind(account, FolderKind::Inbox).unwrap();
    s.mailbox.add_message(m).unwrap()
}

/// What `command` on `id` opens: its From, To and Cc lines.
fn respond(s: &mut Session, command: &str, id: Id) -> (String, String, String) {
    s.run(command, &json!({"id": id})).unwrap();
    let c = s.compose.take().unwrap();
    (c.from, c.to, c.cc)
}

#[test]
fn a_reply_to_mail_sent_to_an_alias_goes_to_the_sender() {
    let (mut s, id) = session();
    for to in [ALIAS, "Alias <alias@example.org>", "ALIAS@Example.org"] {
        let m = arrived(&mut s, id, &format!("From: Sender <{SENDER}>\r\nTo: {to}\r\n"));
        for command in ["mail.reply", "mail.replyAll"] {
            let (from, to_line, cc) = respond(&mut s, command, m);
            assert_eq!(from, ALIAS, "{command} {to}");
            assert_eq!(to_line, format!("Sender <{SENDER}>"), "{command} {to}");
            assert_eq!(cc, "", "{command} {to}");
        }
    }
}

#[test]
fn reply_all_to_mail_sent_to_an_alias_and_others_leaves_the_owners_addresses_out() {
    let (mut s, id) = session();
    let m = arrived(&mut s, id, &format!("From: {SENDER}\r\nTo: {ALIAS}, colleague@example.net\r\nCc: {OWN}, boss@example.net\r\n"));
    let (from, to, cc) = respond(&mut s, "mail.replyAll", m);
    assert_eq!(from, ALIAS);
    assert_eq!((to.as_str(), cc.as_str()), ("sender@external.example; colleague@example.net", "boss@example.net"));
    let (_, to, cc) = respond(&mut s, "mail.reply", m);
    assert_eq!((to.as_str(), cc.as_str()), (SENDER, ""));
}

#[test]
fn a_reply_to_mail_sent_to_an_alias_in_bcc_goes_to_the_sender() {
    let (mut s, id) = session();
    let m = arrived(&mut s, id, &format!("X-Original-To: {ALIAS}\r\nFrom: {SENDER}\r\nTo: list@example.net\r\n"));
    for command in ["mail.reply", "mail.replyAll"] {
        let (from, to, _) = respond(&mut s, command, m);
        assert_eq!(from, ALIAS, "{command}");
        assert!(to.starts_with(SENDER) && !to.contains(ALIAS), "{command}: {to}");
    }
}
