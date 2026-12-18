// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a **delivery report** (a bounce, RFC 3464) means, when its words alone don't say it to
//! the owner (#2715).
//!
//! A bounce is a message like any other: a mail server writes it after it has taken a message
//! and then couldn't deliver it, so the program that sent the message never hears of it but this
//! way. Some of the reasons in one are known, and what the owner can do about them is said where
//! the report is read. Only the enhanced status code (RFC 3463) is looked for, in a report that
//! is one by its sender or its parts: the report's own words are never shown as ours, and a
//! report anybody could have written only ever gets an explanation of a code, never an action.
//!
//! Bounded: at most [`MAX_READ`] bytes of the text and of each report part, at most
//! [`MAX_PARTS`] parts.

use crate::Message;

/// The most bytes of a report's text, or of one of its parts, that are read.
pub const MAX_READ: usize = 256 * 1024;
/// The most attachments of a report looked at.
pub const MAX_PARTS: usize = 32;

/// A reason for a bounce that is explained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `5.7.708`, "Access denied, traffic not accepted from this IP": Microsoft 365 turned the
    /// message away on its way out of the sender's own organisation, because it doesn't (yet)
    /// trust mail from that organisation. Microsoft decides it for the organisation's whole
    /// Microsoft 365 account (often a new one, or one with a newly added domain): neither the
    /// program that sent the message nor the recipient can change it.
    LowReputation,
}

impl Refusal {
    /// The enhanced status code that names it.
    pub fn code(self) -> &'static str {
        match self {
            Refusal::LowReputation => "5.7.708",
        }
    }
}

/// Every refusal explained, by the code that names it.
const REFUSALS: [Refusal; 1] = [Refusal::LowReputation];

/// The content types of the part of a report that a machine reads (RFC 3464, RFC 6533).
const STATUS_PARTS: [&str; 2] = ["message/delivery-status", "message/global-delivery-status"];

/// Whether `m` is a delivery report: it comes from a mail server's own address (`postmaster`,
/// `mailer-daemon`, or Microsoft Exchange's `MicrosoftExchange…` system mailbox), or has the
/// part a delivery report has.
pub fn is_report(m: &Message) -> bool {
    let local = m.from.email.trim().rsplit_once('@').map_or("", |(local, _)| local).to_ascii_lowercase();
    crate::sender_warnings::BOUNCE_SENDERS.contains(&local.as_str())
        || local.starts_with("microsoftexchange")
        || m.attachments.iter().take(MAX_PARTS).any(|a| STATUS_PARTS.iter().any(|kind| a.mime.trim().eq_ignore_ascii_case(kind)))
}

/// The refusal named in what a server said (`said`), when it is one that is explained: its code
/// stands on its own (`5.7.708`, never `15.7.7080` or `5.7.708.1`).
pub fn refusal_in(said: &str) -> Option<Refusal> {
    let said = cut(said.as_bytes());
    REFUSALS.into_iter().find(|r| names_code(said, r.code().as_bytes()))
}

/// The refusal `m`, a delivery report ([`is_report`]), names, when it is one that is explained.
/// `None` for any other message, whatever it says.
pub fn refusal(m: &Message) -> Option<Refusal> {
    if !is_report(m) {
        return None;
    }
    refusal_in(&m.body.text).or_else(|| {
        m.attachments
            .iter()
            .take(MAX_PARTS)
            .filter(|a| STATUS_PARTS.iter().any(|kind| a.mime.trim().eq_ignore_ascii_case(kind)))
            .find_map(|a| REFUSALS.into_iter().find(|r| names_code(cut(&a.data), r.code().as_bytes())))
    })
}

/// At most [`MAX_READ`] bytes of `bytes`.
fn cut(bytes: &[u8]) -> &[u8] {
    bytes.get(..MAX_READ).unwrap_or(bytes)
}

/// Whether `code` is in `text` with neither a digit nor a `.` and a digit against either end.
fn names_code(text: &[u8], code: &[u8]) -> bool {
    if code.is_empty() || text.len() < code.len() {
        return false;
    }
    let joined = |at: Option<&u8>, past: Option<&u8>| match at {
        Some(b) if b.is_ascii_digit() => true,
        Some(b'.') => past.is_some_and(u8::is_ascii_digit),
        _ => false,
    };
    text.windows(code.len()).enumerate().any(|(at, w)| {
        let end = at.saturating_add(code.len());
        w == code
            && !(at > 0 && joined(text.get(at.wrapping_sub(1)), at.checked_sub(2).and_then(|i| text.get(i))))
            && !joined(text.get(end), text.get(end.saturating_add(1)))
    })
}
