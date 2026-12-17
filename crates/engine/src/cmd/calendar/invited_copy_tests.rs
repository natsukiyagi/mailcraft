// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! #1767: a meeting somebody else organizes that is kept on this computer (an invitation answered
//! here before the account's server had its calendar, or one of the sample's) never goes into a
//! calendar a server keeps. Made there, it would be a new meeting that the owner organizes, and
//! the server would send it to everyone in it as the owner's invitation.

use mailcraft_model::remote::{EventChangeKind, EventsDownload, RemoteEvent};
use mailcraft_model::{Address, Attachment, Attendee, Event, FolderKind, Id, Message};
use mailcraft_time::{Date, DateTime, Timestamp};
use serde_json::{Value, json};

use crate::{CmdError, Session, cmd::remote};

fn clock(day: u8, hour: u8) -> DateTime {
    DateTime::new(Date::new(2026, 10, day).unwrap(), hour, 0, 0).unwrap()
}

fn now() -> Timestamp {
    clock(14, 16).to_timestamp(0)
}

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.run(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn refused(s: &mut Session, id: &str, params: Value) -> String {
    match s.run(id, &params) {
        Err(e @ (CmdError::Failed(_) | CmdError::Said(_))) => e.to_string(),
        other => panic!("{id} {params}: expected a refusal, got {other:?}"),
    }
}

/// An empty mailbox with one account that signs in with Microsoft, `ada@example.org`, whose
/// server hasn't sent its calendar yet.
fn session() -> (Session, Id) {
    let mut s = Session::at(mailcraft_model::Mailbox::default(), now(), 0);
    let added =
        s.run("account.add", &json!({"email": "ada@example.org", "name": "Ada", "incoming": {"host": "outlook.example.org"}, "auth": "oauth2"}));
    let account = added.unwrap()["id"].as_u64().unwrap();
    (s, account)
}

/// Bo's invitation to the meeting `uid` on Thursday the 15th, to Ada and Cy, in Ada's Inbox.
fn invitation(s: &mut Session, account: Id, uid: &str) -> Id {
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nSUMMARY:Design review {uid}\r\n\
         DTSTART:20261015T140000Z\r\nDTEND:20261015T150000Z\r\nORGANIZER;CN=Bo Marsh:mailto:bo@example.org\r\n\
         ATTENDEE;PARTSTAT=NEEDS-ACTION;CN=Ada:mailto:ada@example.org\r\n\
         ATTENDEE;PARTSTAT=ACCEPTED;CN=Cy Tran:mailto:cy@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    let inbox = s.mailbox.folder_of_kind(account, FolderKind::Inbox).unwrap();
    let message = Message {
        folder: inbox,
        message_id: format!("{uid}@example.org"),
        from: Address::new("Bo Marsh", "bo@example.org"),
        to: vec![Address::new("Ada", "ada@example.org")],
        subject: "Design review".into(),
        attachments: vec![Attachment::new("invite.ics", "text/calendar", ics.into_bytes())],
        ..Default::default()
    };
    s.mailbox.add_message(message).unwrap()
}

/// The account's calendar as its server has it now: Bo's meeting `uid`, with Ada invited.
fn serve(s: &mut Session, account: Id, uid: &str) {
    let start = clock(15, 14).to_timestamp(0);
    let meeting = RemoteEvent {
        id: "m-1".into(),
        change_key: "ck-1".into(),
        uid: uid.into(),
        title: format!("Design review {uid}"),
        start,
        end: start + 3_600,
        organizer: Some(Address::new("Bo Marsh", "bo@example.org")),
        attendees: vec![Attendee { address: Address::new("Ada", "ada@example.org"), ..Default::default() }],
        is_organizer: Some(false),
        ..Default::default()
    };
    let download = EventsDownload {
        account,
        email: "ada@example.org".into(),
        from: clock(1, 0).to_timestamp(0),
        to: clock(31, 0).to_timestamp(0),
        complete: true,
        events: vec![meeting],
        ..Default::default()
    };
    remote::apply_events(s, &download).unwrap();
}

/// What the account's server is to be asked to make, and with how many people in each.
fn creates(s: &Session, account: Id) -> Vec<usize> {
    let ops = remote::event_upload(s, account).unwrap().ops;
    ops.iter().filter(|op| op.kind == EventChangeKind::Create).map(|op| op.fields.attendees.as_ref().map_or(0, Vec::len)).collect()
}

fn server_calendar(s: &Session) -> Id {
    remote::server_calendar_id(&s.mailbox).unwrap()
}

/// Accepted before the account's calendar came down, the meeting is a copy on this computer.
fn answered_here(s: &mut Session, account: Id, uid: &str) -> Event {
    let message = invitation(s, account, uid);
    let answered = run(s, "calendar.respond", json!({"message": message, "response": "accept", "send": false}));
    let copy = s.mailbox.event(answered["event"].as_u64().unwrap()).unwrap().clone();
    assert!(copy.origin.is_local() && copy.organizer.as_ref().is_some_and(|who| who.email == "bo@example.org"));
    assert!(copy.attendees.iter().any(|who| who.address.email == "cy@example.org"));
    assert!(remote::organized_elsewhere(&s.mailbox, &copy));
    copy
}

#[test]
fn moving_what_is_on_this_computer_never_makes_somebody_elses_meeting_the_owners() {
    let (mut s, account) = session();
    let copied = answered_here(&mut s, account, "uid-copied");
    let alone = answered_here(&mut s, account, "uid-alone");
    // Then the server's calendar comes, and has the first meeting as Bo's.
    serve(&mut s, account, "uid-copied");
    assert!(remote::only_here(&s.mailbox).iter().any(|(_, n)| *n == 2));

    // With the owner's yes to invitations: still none is made on the server. The copy of what
    // the server has goes; the other stays here, and says why.
    let moved = run(&mut s, "calendar.moveToAccount", json!({"send": true}));
    assert_eq!((moved["moved"].as_u64(), moved["already"].as_u64()), (Some(0), Some(1)), "{moved}");
    let kept = moved["kept"].as_array().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["id"].as_u64(), Some(alone.id));
    assert!(kept[0]["why"].as_str().unwrap().starts_with("Somebody else organizes this meeting."), "{moved}");
    assert!(s.mailbox.event(copied.id).is_none());
    let left = s.mailbox.event(alone.id).unwrap();
    assert!(left.origin.is_local() && left.organizer.as_ref().is_some_and(|who| who.email == "bo@example.org"));
    assert!(creates(&s, account).is_empty() && s.mailbox.event_changes.is_empty());
    // Nothing is asked about invitations, as there are none to send.
    let asked = s.run("calendar.moveToAccount", &json!({}));
    assert!(asked.is_ok(), "{asked:?}");
}

#[test]
fn somebody_elses_meeting_is_not_edited_or_cut_into_a_servers_calendar() {
    let (mut s, account) = session();
    let copy = answered_here(&mut s, account, "uid-alone");
    serve(&mut s, account, "uid-other");
    let server = server_calendar(&s);
    let before = s.mailbox.clone();
    for (command, params) in [
        ("calendar.edit", json!({"id": copy.id, "calendar": server, "send": true})),
        ("calendar.paste", json!({"items": [{"id": copy.id}], "cut": true, "send": true, "start": "2026-10-16T10:00", "calendar": server})),
    ] {
        let why = refused(&mut s, command, params.clone());
        assert!(why.starts_with("Somebody else organizes this meeting."), "{command}: {why}");
        assert!(s.mailbox == before, "{command} {params}");
        assert!(creates(&s, account).is_empty());
    }
    // Neither asks the owner about invitations first.
    for (command, params) in [
        ("calendar.edit", json!({"id": copy.id, "calendar": server})),
        ("calendar.paste", json!({"items": [{"id": copy.id}], "cut": true, "start": "2026-10-16T10:00", "calendar": server})),
    ] {
        assert!(crate::cmd::calendar::mail_of(&s, command, &params).is_none(), "{command}");
    }
    // The owner's own meeting, kept here, still goes with the owner's yes, as before.
    let own = run(
        &mut s,
        "calendar.new",
        json!({"title": "Retro", "start": "2026-10-16T10:00", "attendees": "cy@example.org", "send": false, "calendar": copy.calendar}),
    );
    let own = own["id"].as_u64().unwrap();
    let made = s.mailbox.event(own).unwrap();
    assert!(made.origin.is_local() && made.calendar == copy.calendar, "made here, not on the server");
    assert!(!remote::organized_elsewhere(&s.mailbox, made));
    run(&mut s, "calendar.edit", json!({"id": own, "calendar": server, "send": true}));
    assert_eq!(creates(&s, account), [1]);
}

/// A meeting the owner organized from one of the account's sender addresses (an alias) is the
/// owner's own, not somebody else's: it may still go into the account's calendar.
#[test]
fn a_meeting_organized_from_an_alias_is_the_owners() {
    let mut s = Session::at(mailcraft_model::Mailbox::default(), now(), 0);
    let added = s.run("account.add", &json!({"email": "ada@example.org", "name": "Ada", "incoming": {"host": "imap.example.org"}}));
    let account = added.unwrap()["id"].as_u64().unwrap();
    s.mailbox.account_mut(account).unwrap().sender_addresses =
        vec![mailcraft_model::SenderAddress { email: "team@example.org".into(), ..Default::default() }];
    let meeting = |organizer: &str| Event {
        title: "Retro".into(),
        start: clock(15, 10),
        end: clock(15, 11),
        organizer: Some(Address::new("", organizer)),
        attendees: vec![Attendee { address: Address::new("Cy", "cy@example.org"), ..Default::default() }],
        ..Default::default()
    };
    assert!(!remote::organized_elsewhere(&s.mailbox, &meeting("ada@example.org")));
    assert!(!remote::organized_elsewhere(&s.mailbox, &meeting("Team@Example.org")), "the alias is the owner's");
    assert!(remote::organized_elsewhere(&s.mailbox, &meeting("bo@example.org")));
}
