// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A bounce's meaning above it (#2715): a Microsoft 365 report of 5.7.708 says what it means and
//! what can be done; another bounce, and ordinary mail that names the code, have no note.
//!
//! The people, hosts and addresses are invented.

use egui_kittest::kittest::Queryable as _;
use mailcraft_engine::Session;
use mailcraft_model::sync::{FolderDelta, SyncResult};
use mailcraft_model::{Address, Body, FolderKind, Message};
use serde_json::json;

use crate::{MailApp, Services};

/// Wednesday 2026-10-14 16:00 UTC.
const NOW: i64 = 1_791_993_600;

type Window = egui_kittest::Harness<'static, MailApp>;

const REFUSED: &str = "Delivery has failed to these recipients or groups:\n\nlin@harborworks.example\n\
Remote server returned '550 5.7.708 Service unavailable. Access denied, traffic not accepted from this IP.'";

fn mail(email: &str, subject: &str, text: &str) -> Message {
    Message {
        from: Address::new("Mail Delivery", email),
        subject: subject.into(),
        message_id: format!("{}@example.org", subject.replace(' ', ".")),
        date: NOW - 3_600,
        body: Body { text: text.into(), html: None },
        ..Default::default()
    }
}

fn window() -> Window {
    let mut s = Session::at(mailcraft_model::Mailbox::with_local_account("", ""), NOW, 0);
    let a = s
        .run("account.add", &json!({"email": "avery@lumen.example", "displayName": "Avery Quinn", "incoming": {"host": "imap.lumen.example"}}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let new = vec![
        mail("postmaster@lumen.example", "Refused", REFUSED),
        mail("postmaster@lumen.example", "Other", "Remote server returned '550 5.1.1 User unknown'"),
        mail("maya@lumen.example", "Talk", REFUSED),
    ];
    let new = new.into_iter().enumerate().map(|(i, m)| Message { uid: i as u32 + 1, ..m }).collect();
    let result = SyncResult {
        account: a,
        folders: vec![FolderDelta {
            id: None,
            remote: "INBOX".into(),
            kind: FolderKind::Inbox,
            uid_validity: 7,
            uid_seen: 50,
            new,
            ..Default::default()
        }],
        ..Default::default()
    };
    s.run("sync.apply", &json!({"result": result})).unwrap();
    let inbox = s.mailbox.folder_of_kind(a, FolderKind::Inbox).unwrap();
    s.run("folder.select", &json!({"id": inbox})).unwrap();
    let mut app = MailApp::new(s, Services::default());
    app.autosave = false;
    app.session.driver.set_auto_sync(false);
    let mut harness =
        egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().with_size(egui::vec2(1400.0, 900.0)).build_ui_state(
            |ui, app: &mut MailApp| {
                let ctx = ui.ctx().clone();
                app.logic(&ctx);
                app.ui(ui);
            },
            app,
        );
    harness.run_steps(3);
    harness
}

fn open(harness: &mut Window, subject: &str) -> u64 {
    let id = harness.state().session.mailbox.messages.values().find(|m| m.subject == subject).map(|m| m.id).unwrap();
    harness.state_mut().execute("mail.select", json!({"id": id})).unwrap();
    harness.run_steps(4);
    id
}

fn says(harness: &Window, text: &str) -> bool {
    harness.query_all_by_label_contains(text).next().is_some()
}

#[test]
fn a_5_7_708_bounce_says_what_it_means_and_what_to_do() {
    let mut harness = window();
    let refused = open(&mut harness, "Refused");
    assert!(harness.state().hit.rect("deliveryReport", refused).is_some());
    assert!(says(&harness, "doesn't trust mail from your organisation yet (5.7.708)"));
    assert!(says(&harness, "Your Microsoft 365 administrator"));

    for subject in ["Other", "Talk"] {
        let id = open(&mut harness, subject);
        assert!(harness.state().hit.rect("deliveryReport", id).is_none(), "{subject}");
        assert!(!says(&harness, "(5.7.708)"), "{subject}");
    }
}
