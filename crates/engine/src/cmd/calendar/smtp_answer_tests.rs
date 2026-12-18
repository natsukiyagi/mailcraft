// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A personal Microsoft account's answer to a meeting goes to the organizer as mail over SMTP
//! (#2603): the server is told the answer without writing to anyone, and an iCalendar `REPLY`
//! waits in the Outbox. A work account's answer is still sent by its server.

use mailcraft_model::remote::{EventChangeKind, EventsDownload, RemoteEvent};
use mailcraft_model::{Address, Attachment, Attendee, Directory, FolderKind, Id, Message, OAuth, OAuthProvider};
use mailcraft_time::{Date, DateTime, Timestamp};
use serde_json::{Value, json};

use super::smtp_answer::organizer_uid;
use crate::{Session, cmd::remote};

fn clock(day: u8, hour: u8) -> DateTime {
    DateTime::new(Date::new(2026, 10, day).unwrap(), hour, 0, 0).unwrap()
}

fn now() -> Timestamp {
    clock(14, 16).to_timestamp(0)
}

fn session(directory: Directory) -> (Session, Id) {
    let mut s = Session::at(mailcraft_model::Mailbox::default(), now(), 0);
    let account = s.run("account.add", &json!({"email": "ada@example.org", "name": "Ada", "kind": "microsoft"})).unwrap()["id"].as_u64().unwrap();
    s.mailbox.account_mut(account).unwrap().oauth = Some(OAuth { provider: OAuthProvider::Microsoft, directory, ..Default::default() });
    (s, account)
}

/// A meeting Bo organizes that Ada is invited to, kept by the account's server, which calls it `uid`.
fn served(s: &mut Session, account: Id, uid: &str) -> Id {
    let start = clock(15, 14).to_timestamp(0);
    let theirs = RemoteEvent {
        id: "g-1".into(),
        change_key: "ck-1".into(),
        uid: uid.into(),
        title: "Design review".into(),
        start,
        end: start + 3_600,
        organizer: Some(Address::new("Bo", "bo@example.net")),
        attendees: vec![Attendee { address: Address::new("Ada", "ada@example.org"), ..Default::default() }],
        is_organizer: Some(false),
        options: mailcraft_model::ResponseOptions { allow_proposals: true, ..Default::default() },
        ..Default::default()
    };
    let download = EventsDownload {
        account,
        email: "ada@example.org".into(),
        from: clock(1, 0).to_timestamp(0),
        to: clock(31, 0).to_timestamp(0),
        complete: true,
        events: vec![theirs],
        ..Default::default()
    };
    remote::apply_events(s, &download).unwrap();
    s.mailbox.events.values().find(|e| e.uid == uid).map(|e| e.id).unwrap()
}

/// The invitation to that meeting in the account's Inbox, with the organizer's own `UID`.
fn invitation(s: &mut Session, account: Id, uid: &str) -> Id {
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nSUMMARY:Design review\r\n\
         DTSTART:20261015T140000Z\r\nDTEND:20261015T150000Z\r\nORGANIZER;CN=Bo:mailto:bo@example.net\r\n\
         ATTENDEE;CN=Ada:mailto:ada@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    let inbox = s.mailbox.folder_of_kind(account, FolderKind::Inbox).unwrap();
    let message = Message {
        folder: inbox,
        message_id: "invite.1@example.net".into(),
        from: Address::new("Bo", "bo@example.net"),
        to: vec![Address::new("Ada", "ada@example.org")],
        subject: "Design review".into(),
        attachments: vec![Attachment::new("invite.ics", "text/calendar", ics.into_bytes())],
        ..Default::default()
    };
    s.mailbox.add_message(message).unwrap()
}

fn outbox(s: &Session, account: Id) -> Vec<Message> {
    let outbox = s.mailbox.folder_of_kind(account, FolderKind::Outbox).unwrap();
    s.mailbox.messages_in(outbox).map(|m| m.as_ref().clone()).collect()
}

/// The calendar part of an answer, unfolded.
fn ics(m: &Message) -> String {
    let part = m.attachments.iter().find(|a| a.mime.starts_with("text/calendar")).unwrap();
    String::from_utf8_lossy(&part.data).replace("\r\n ", "")
}

fn answer_change(s: &Session) -> mailcraft_model::remote::EventChange {
    s.mailbox.event_changes.iter().rev().find(|c| c.kind == EventChangeKind::Respond).cloned().unwrap()
}

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.run(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

#[test]
fn a_personal_accounts_answer_from_the_calendar_is_mailed_and_the_server_writes_to_nobody() {
    let (mut s, a) = session(Directory::Personal);
    let event = served(&mut s, a, "uid-1@example.net");
    let answered = run(&mut s, "calendar.respond", json!({"id": event, "response": "accept", "send": true, "comment": "See you there"}));
    assert_eq!(answered["sent"], true);
    // The server takes the answer, but sends nothing itself.
    let change = answer_change(&s);
    assert!(!change.send && change.comment == "See you there", "{change:?}");
    // The organizer gets a REPLY from the Outbox, which goes over SMTP.
    let mail = outbox(&s, a);
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].to, vec![Address::new("Bo", "bo@example.net")]);
    assert!(mail[0].body.text.contains("See you there"));
    let ics = ics(&mail[0]);
    assert!(ics.contains("METHOD:REPLY") && ics.contains("UID:uid-1@example.net"), "{ics}");
    assert!(ics.contains("PARTSTAT=ACCEPTED") && ics.contains("mailto:ada@example.org"), "{ics}");
    let request = crate::cmd::graph_mail::graph_mail_request(&s, a).unwrap();
    assert!(request.send_by_smtp && request.sends.iter().any(|up| up.message == mail[0].id && up.mime.is_some()));
}

#[test]
fn an_answer_not_to_be_sent_writes_to_nobody() {
    let (mut s, a) = session(Directory::Personal);
    let event = served(&mut s, a, "uid-1@example.net");
    run(&mut s, "calendar.respond", json!({"id": event, "response": "tentative", "send": false}));
    assert!(!answer_change(&s).send);
    assert!(outbox(&s, a).is_empty());
}

#[test]
fn a_work_accounts_answer_is_still_sent_by_its_server() {
    let (mut s, a) = session(Directory::Organisation);
    let event = served(&mut s, a, "uid-1@example.net");
    run(&mut s, "calendar.respond", json!({"id": event, "response": "decline", "send": true}));
    assert!(answer_change(&s).send);
    assert!(outbox(&s, a).is_empty());
}

#[test]
fn a_personal_accounts_answer_from_the_invitation_names_the_invitations_uid_and_replies_to_it() {
    let (mut s, a) = session(Directory::Personal);
    // The server calls the meeting by its own id; the invitation by the organizer's `UID`.
    let organizer = "external-uid-7@example.net";
    let event = served(&mut s, a, &global_id_hex(organizer.as_bytes(), [0; 4]));
    let request = invitation(&mut s, a, organizer);
    let answered = run(&mut s, "calendar.respond", json!({"message": request, "response": "decline", "send": true}));
    assert_eq!(answered["onServer"], true, "{answered}");
    assert_eq!(answered["event"].as_u64(), Some(event));
    assert!(!answer_change(&s).send);
    let mail = outbox(&s, a);
    assert_eq!(mail.len(), 1, "{mail:?}");
    assert_eq!(mail[0].in_reply_to, "invite.1@example.net");
    let ics = ics(&mail[0]);
    assert!(ics.contains(&format!("UID:{organizer}")) && ics.contains("PARTSTAT=DECLINED"), "{ics}");
}

#[test]
fn another_time_proposed_by_a_personal_account_goes_as_a_counter_in_the_mail() {
    let (mut s, a) = session(Directory::Personal);
    let event = served(&mut s, a, "uid-1@example.net");
    let propose = json!({"start": "2026-10-16T10:00", "end": "2026-10-16T11:00"});
    run(&mut s, "calendar.respond", json!({"id": event, "response": "tentative", "send": true, "propose": propose}));
    let change = answer_change(&s);
    assert!(!change.send && change.proposed.is_none(), "{change:?}");
    let mail = outbox(&s, a);
    assert_eq!(mail.len(), 1);
    assert!(ics(&mail[0]).contains("METHOD:COUNTER"), "{}", ics(&mail[0]));
}

#[test]
fn an_answer_to_one_occurrence_names_it() {
    let (mut s, a) = session(Directory::Personal);
    let event = served(&mut s, a, "uid-1@example.net");
    // An occurrence the server shows as an event of its own stands in for its series' day.
    s.mailbox.event_mut(event).unwrap().origin.original = Some(clock(15, 14).to_timestamp(0));
    run(&mut s, "calendar.respond", json!({"id": event, "response": "accept", "send": true}));
    let ics = ics(&outbox(&s, a)[0]);
    assert!(ics.contains("RECURRENCE-ID:20261015T140000Z"), "{ics}");
}

/// A global object id ([MS-OXOCAL] §2.2.1.27) in hex, holding `data` after the `vCal-Uid` mark
/// when it is not empty.
fn global_id_hex(data: &[u8], instance: [u8; 4]) -> String {
    let mut bytes = vec![0x04, 0x00, 0x00, 0x00, 0x82, 0x00, 0xE0, 0x00, 0x74, 0xC5, 0xB7, 0x10, 0x1A, 0x82, 0xE0, 0x08];
    bytes.extend_from_slice(&instance);
    bytes.extend_from_slice(&[0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80]);
    bytes.extend_from_slice(&[0; 8]);
    let inner: Vec<u8> = if data.is_empty() {
        vec![0x10, 0, 0, 0, 0xAB, 0xCD]
    } else {
        let mut v = b"vCal-Uid\x01\x00\x00\x00".to_vec();
        v.extend_from_slice(data);
        v.push(0);
        v
    };
    let size = if data.is_empty() { 16u32 } else { inner.len() as u32 };
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(&inner);
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

#[test]
fn the_organizers_uid_is_read_from_the_servers_global_id() {
    // An outside meeting: the organizer's `UID` is held inside it.
    assert_eq!(organizer_uid(&global_id_hex(b"abc-123@example.net", [0x07, 0xEA, 10, 15])), "abc-123@example.net");
    // One made in Exchange: the id itself, with the occurrence's date left out.
    let own = global_id_hex(b"", [0x07, 0xEA, 10, 15]);
    let series = global_id_hex(b"", [0; 4]);
    assert_eq!(organizer_uid(&own), series);
    assert_eq!(organizer_uid(&own.to_ascii_lowercase()), series);
    // Anything else is the `UID` as it is.
    assert_eq!(organizer_uid(" uid-1@example.net "), "uid-1@example.net");
    assert_eq!(organizer_uid(""), "");
}

#[test]
fn a_strange_global_id_never_panics() {
    let good = global_id_hex(b"x@example.net", [0; 4]);
    for cut in 0..good.len() {
        let _ = organizer_uid(good.get(..cut).unwrap());
    }
    // A size that runs past the end, a `UID` with control characters, bytes that aren't text.
    let mut long = good.clone();
    long.replace_range(72..80, "FFFFFFFF");
    let _ = organizer_uid(&long);
    assert!(!organizer_uid(&global_id_hex(b"a\x07b", [0; 4])).contains('\u{7}'));
    assert!(!organizer_uid(&global_id_hex(&[0xFF, 0xFE], [0; 4])).is_empty());
    let huge = "04".repeat(100_000);
    assert!(organizer_uid(&huge).len() <= mailcraft_model::remote::MAX_KEY);
}
