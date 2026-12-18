// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A personal Microsoft account's answers to meetings go as mail over SMTP (#2603).
//!
//! Microsoft takes what such an account (Outlook.com, Hotmail, Live) has its server send and then
//! bounces it to outside recipients (`550 5.7.501 … Spam abuse detected from IP range`). That
//! was its mail sent through Graph's `sendMail`, which goes over SMTP since #2708, and it is also
//! the answer the server writes when `/accept`, `/tentativelyAccept` or `/decline` is asked with
//! `sendResponse`. So for such an account the server is told the answer without writing to
//! anyone, and the answer goes to the organizer from the Outbox, as an iCalendar `REPLY` (or
//! `COUNTER`, with another time) over SMTP, the way an IMAP account's does (RFC 5546, RFC 6047).
//!
//! The `UID` a `REPLY` names is the organizer's. Graph's `iCalUId` is Exchange's global object id
//! written in hex ([MS-OXOCAL] §2.2.1.27 `PidLidGlobalObjectId`): for a meeting that came from
//! outside, the organizer's `UID` is held inside it after the `vCal-Uid` mark, and for any other
//! it is that hex with the occurrence's date left out, as [MS-OXCICAL] writes a `UID` from it.
//! [`organizer_uid`] reads it that way.

use mailcraft_model::{Event, Id, Message, Response};
use mailcraft_time::{Date, DateTime};

use super::super::{fail, remote};
use crate::{CmdError, Session};

/// The class id every global object id starts with ([MS-OXOCAL] §2.2.1.27).
const CLASS_ID: [u8; 16] = [0x04, 0x00, 0x00, 0x00, 0x82, 0x00, 0xE0, 0x00, 0x74, 0xC5, 0xB7, 0x10, 0x1A, 0x82, 0xE0, 0x08];
/// What the data of an id made from an outside `UID` begins with: `vCal-Uid` and a version, 1.
const VCAL_UID: &[u8] = b"vCal-Uid\x01\x00\x00\x00";
/// Where the occurrence's date (`YH YL M D`) and the data's size are in a global object id.
const INSTANCE: std::ops::Range<usize> = 16..20;
const SIZE: std::ops::Range<usize> = 36..40;
/// The longest `UID` an answer names: what a server keeps of one.
const MAX_UID: usize = mailcraft_model::remote::MAX_KEY;

/// Whether an answer to the meeting `event` (kept by an account's server) that is to be sent goes
/// as mail over SMTP rather than from the server: its account is a personal Microsoft account
/// that sends its mail that way ([`super::super::graph_send::sends_by_smtp`]).
pub(super) fn answers_by_mail(s: &Session, event: Id) -> bool {
    s.mailbox.event(event).and_then(|event| remote::keeper(&s.mailbox, &event.origin)).is_some_and(super::super::graph_send::sends_by_smtp)
}

/// The account whose server keeps the meeting `event`: the one its answer is mailed from.
pub(super) fn owner(s: &Session, event: Id) -> Result<mailcraft_model::Account, CmdError> {
    s.mailbox.event(event).and_then(|event| remote::keeper(&s.mailbox, &event.origin)).cloned().ok_or_else(|| fail("the account is gone"))
}

/// The answer to the meeting `event` that its account's server keeps, as mail for its organizer
/// in that account's Outbox: the whole of it, or the occurrence of the series' `day`. `proposed`:
/// another time proposed with it.
pub(super) fn answer(
    s: &Session,
    event: &Event,
    day: Option<Date>,
    response: Response,
    note: &str,
    proposed: Option<(DateTime, DateTime)>,
) -> Result<Message, CmdError> {
    let owner = owner(s, event.id)?;
    let uid = organizer_uid(&event.uid);
    if uid.is_empty() {
        return Err(fail("The server didn't say which meeting this is, so the answer can't be mailed to its organizer."));
    }
    // One occurrence: the day of the series asked for, or the one an occurrence the server shows
    // as an event of its own stands in for.
    let instance = match day {
        Some(day) => Some(recurrence_id(event.all_day, day, remote::occurrence_instant(event, day, &remote::offset_of(s)))),
        None => event.origin.original.map(|at| {
            let day = event.origin.occurrence.unwrap_or(event.start.date);
            recurrence_id(event.all_day, day, at)
        }),
    };
    let meeting = Event { uid, ..event.clone() };
    super::invitation::answer_message(s, &meeting, instance.as_deref(), None, &owner, response, note, proposed)
}

/// How a `RECURRENCE-ID` names an occurrence: the day of a whole-day series, else the instant
/// in UTC.
fn recurrence_id(all_day: bool, day: Date, at: i64) -> String {
    let (date, time) = if all_day { (day, None) } else { (DateTime::from_timestamp(at, 0).date, Some(DateTime::from_timestamp(at, 0))) };
    let ymd = format!("{:04}{:02}{:02}", date.year.clamp(0, 9999), date.month, date.day);
    match time {
        Some(t) => format!("{ymd}T{:02}{:02}{:02}Z", t.hour, t.minute, t.second),
        None => ymd,
    }
}

/// The organizer's `UID` of a meeting whose server calls it `uid` (Graph's `iCalUId`): what a
/// global object id in hex holds ([MS-OXOCAL] §2.2.1.27), or `uid` itself when it is not one.
/// An outside `UID` held in it is taken when it is text that can be written; any other id is
/// the hex with the occurrence's date set to nothing, in capitals. Empty when there is nothing.
pub(crate) fn organizer_uid(uid: &str) -> String {
    let uid = uid.trim();
    let Some(bytes) = global_id(uid) else { return uid.chars().take(MAX_UID).collect() };
    if let Some(data) = bytes.get(SIZE).and_then(|size| {
        let size = u32::from_le_bytes([*size.first()?, *size.get(1)?, *size.get(2)?, *size.get(3)?]) as usize;
        bytes.get(SIZE.end..SIZE.end.checked_add(size)?)
    }) && let Some(inner) = data.strip_prefix(VCAL_UID)
    {
        let inner = inner.split(|b| *b == 0).next().unwrap_or_default();
        if let Ok(text) = std::str::from_utf8(inner)
            && !text.trim().is_empty()
            && text.len() <= MAX_UID
            && !text.chars().any(char::is_control)
        {
            return text.trim().to_string();
        }
    }
    let mut clean = bytes;
    for at in INSTANCE {
        if let Some(b) = clean.get_mut(at) {
            *b = 0;
        }
    }
    clean.iter().map(|b| format!("{b:02X}")).collect()
}

/// Whether the meeting a server calls `server_uid` is the one a message calls `uid`: the same
/// `UID`, any case, or a global object id that holds it ([`organizer_uid`]). (Microsoft Graph
/// gives Exchange's id as a meeting's `iCalUId`, which for one from outside holds the
/// organizer's `UID`.)
pub(crate) fn same_meeting(server_uid: &str, uid: &str) -> bool {
    let (server_uid, uid) = (server_uid.trim(), uid.trim());
    server_uid.eq_ignore_ascii_case(uid) || (global_id(server_uid).is_some() && organizer_uid(server_uid).eq_ignore_ascii_case(uid))
}

/// The bytes of a global object id written in hex: one that begins with its class id and is no
/// longer than a `UID` is kept.
fn global_id(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) || hex.len() > MAX_UID || hex.len() < SIZE.end * 2 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Vec<u8> =
        hex.as_bytes().chunks(2).map(|pair| std::str::from_utf8(pair).ok().and_then(|p| u8::from_str_radix(p, 16).ok())).collect::<Option<_>>()?;
    bytes.starts_with(&CLASS_ID).then_some(bytes)
}
