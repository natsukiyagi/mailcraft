// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reply All in a Microsoft account kept in step through Graph (#1856), from end to end against
//! the strict Graph stand-in: mail to the owner and others, with others in Cc, is answered to the
//! sender and every other recipient, less the owner's own address in any letter case. That holds
//! for the message as it was listed (not downloaded yet), once it is downloaded, in the draft the
//! server makes of the answer, and in what is sent. Nothing here leaves this machine; every
//! message and address is invented.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::atomic::AtomicBool;

use mailcraft_engine::Session;
use mailcraft_engine::cmd::graph_mail::{apply_graph_fetch, apply_graph_mail, graph_fetch_request, graph_mail_request};
use mailcraft_model::{Directory, FolderKind, Id, Mailbox};
use mailcraft_net::graph::standin::{StandIn, TOKEN};
use serde_json::{Value, json};

/// Friday 2027-01-15 08:00 UTC.
const NOW: i64 = 1_800_000_000;
/// The stand-in's own owner.
const OWNER: &str = "owner@example.org";

struct Rig {
    server: StandIn,
    s: Session,
    account: Id,
}

impl Rig {
    fn new() -> Rig {
        let server = StandIn::start().unwrap();
        let mut s = Session::at(Mailbox::with_local_account("", ""), NOW, 0);
        let account = s.run("account.add", &json!({"email": OWNER, "kind": "microsoft"})).unwrap()["id"].as_u64().unwrap();
        let mut rig = Rig { server, s, account };
        rig.run();
        rig
    }

    fn run(&mut self) -> Vec<Value> {
        let request = graph_mail_request(&self.s, self.account).unwrap();
        let _routed = self.server.route();
        let cancel = AtomicBool::new(false);
        let s = &mut self.s;
        let mut answers = Vec::new();
        mailcraft_net::graph::sync_mail(TOKEN, &request, &cancel, &mut |piece| answers.push(apply_graph_mail(s, piece).unwrap()));
        answers
    }

    fn fetch(&mut self) -> Value {
        let request = graph_fetch_request(&self.s, self.account, None, 100).unwrap();
        let _routed = self.server.route();
        let result = mailcraft_net::graph::fetch_messages(TOKEN, &request, &AtomicBool::new(false));
        apply_graph_fetch(&mut self.s, result).unwrap()
    }

    /// A message in the server's Inbox from Bo to the owner and Kit, with Lee and the owner (in
    /// other letters) in Cc; listed and, with `mime`, downloaded as that MIME. Its id here.
    fn received(&mut self, subject: &str) -> Id {
        {
            let mut state = self.server.state();
            let inbox = state.well_known("inbox");
            let id = state.mailbox.add(&inbox, subject, NOW - 3_600);
            let m = state.mailbox.messages.get_mut(&id).unwrap();
            m.from = "bo@example.org".into();
            m.to = vec![OWNER.into(), "kit@example.org".into()];
            m.cc = vec!["lee@example.org".into(), "Owner@Example.ORG".into()];
            m.mime = Some(format!(
                "From: Bo <bo@example.org>\r\nTo: Owner <{OWNER}>, Kit <kit@example.org>\r\nCc: Lee <lee@example.org>, \
                 <Owner@Example.ORG>\r\nSubject: {subject}\r\nDate: Fri, 15 Jan 2027 07:00:00 +0000\r\nMessage-ID: \
                 <all-1856@example.org>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nWho comes on Friday?\r\n"
            ));
        }
        self.run();
        self.s.mailbox.messages.values().find(|m| m.account == self.account && m.subject == subject).unwrap().id
    }

    /// The addresses of the message being written: To, and Cc.
    fn written(&self) -> (Vec<String>, Vec<String>) {
        let c = self.s.compose.as_ref().unwrap();
        let emails = |text: &str| mailcraft_model::Address::parse_list(text).into_iter().map(|a| a.email.to_ascii_lowercase()).collect();
        (emails(&c.to), emails(&c.cc))
    }
}

fn want() -> (Vec<String>, Vec<String>) {
    (vec!["bo@example.org".into(), "kit@example.org".into()], vec!["lee@example.org".into()])
}

#[test]
fn reply_all_answers_everyone_but_the_owner_listed_downloaded_and_sent() {
    let mut rig = Rig::new();
    let here = rig.received("Friday");
    // As listed: only its headers and a preview are here.
    assert!(rig.s.mailbox.message(here).unwrap().unfetched, "not downloaded yet");
    rig.s.run("mail.replyAll", &json!({"id": here})).unwrap();
    assert_eq!(rig.written(), want(), "Reply All to mail only listed");
    rig.s.run("compose.discard", &json!({})).unwrap();
    // Downloaded.
    rig.fetch();
    assert!(!rig.s.mailbox.message(here).unwrap().unfetched, "downloaded");
    rig.s.run("mail.replyAll", &json!({"id": here})).unwrap();
    assert_eq!(rig.written(), want(), "Reply All to mail downloaded");
    // Plain Reply still answers the sender alone.
    rig.s.run("compose.discard", &json!({})).unwrap();
    rig.s.run("mail.reply", &json!({"id": here})).unwrap();
    assert_eq!(rig.written(), (vec!["bo@example.org".to_string()], Vec::new()));
    rig.s.run("compose.discard", &json!({})).unwrap();

    // The draft the server makes of the answer has every recipient, and so has what is sent.
    rig.s.run("mail.replyAll", &json!({"id": here})).unwrap();
    rig.s.run("compose.set", &json!({"body": "I do."})).unwrap();
    rig.s.run("compose.saveDraft", &json!({})).unwrap();
    let answers = rig.run();
    let errors: Vec<&Value> = answers.iter().flat_map(|a| a["errors"].as_array().into_iter().flatten()).collect();
    assert!(errors.is_empty(), "{answers:?}");
    {
        let state = rig.server.state();
        assert!(state.requests.iter().any(|r| r.target.ends_with("/createReplyAll")), "made as an answer to all");
        let drafts = state.well_known("drafts");
        let there: Vec<_> = state.mailbox.messages.values().filter(|m| m.folder == drafts).collect();
        assert_eq!(there.len(), 1);
        let lower = |list: &[String]| list.iter().map(|a| a.to_ascii_lowercase()).collect::<Vec<_>>();
        assert_eq!((lower(&there[0].to), lower(&there[0].cc)), want(), "the server's draft");
    }
    let draft = rig.s.mailbox.messages.values().find(|m| m.account == rig.account && m.draft).unwrap().id;
    rig.s.run("mail.editDraft", &json!({"id": draft})).unwrap();
    assert_eq!(rig.written(), want(), "the draft opened again");
    rig.s.run("compose.send", &json!({})).unwrap();
    rig.run();
    let state = rig.server.state();
    assert_eq!(state.sent.len(), 1);
    let mut to: Vec<String> = state.sent[0].to.iter().map(|a| a.to_ascii_lowercase()).collect();
    to.sort();
    assert_eq!(to, ["bo@example.org", "kit@example.org"], "sent to the sender and the other recipient");
    let sent = state.well_known("sentitems");
    let copy = state.mailbox.messages.values().find(|m| m.folder == sent).unwrap();
    assert_eq!(copy.cc.iter().map(|a| a.to_ascii_lowercase()).collect::<Vec<_>>(), ["lee@example.org"], "and Lee in Cc");
}

#[test]
fn reply_all_in_a_personal_account_answers_everyone_but_the_owner() {
    let mut rig = Rig::new();
    if let Some(o) = rig.s.mailbox.accounts.iter_mut().find(|a| a.id == rig.account).and_then(|a| a.oauth.as_mut()) {
        o.directory = Directory::Personal;
    }
    let here = rig.received("Saturday");
    rig.s.run("mail.replyAll", &json!({"id": here})).unwrap();
    assert_eq!(rig.written(), want(), "listed");
    rig.s.run("compose.discard", &json!({})).unwrap();
    rig.fetch();
    rig.s.run("mail.replyAll", &json!({"id": here})).unwrap();
    assert_eq!(rig.written(), want(), "downloaded");
    // Queued to go over SMTP (#2603): the message waiting in the Outbox has them all.
    rig.s.run("compose.send", &json!({})).unwrap();
    let outbox = rig.s.mailbox.folder_of_kind(rig.account, FolderKind::Outbox).unwrap();
    let queued: Vec<_> = rig.s.mailbox.messages_in(outbox).collect();
    assert_eq!(queued.len(), 1);
    let emails = |list: &[mailcraft_model::Address]| list.iter().map(|a| a.email.to_ascii_lowercase()).collect::<Vec<_>>();
    assert_eq!((emails(&queued[0].to), emails(&queued[0].cc)), want());
}
