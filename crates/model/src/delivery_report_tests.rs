// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a delivery report means (#2715).

use crate::delivery_report::{MAX_READ, Refusal, is_report, refusal, refusal_in};
use crate::{Address, Attachment, Body, Message};

/// A Microsoft 365 bounce as it reads: the words of one, invented here, with the code.
const SAID: &str = "Delivery has failed to these recipients or groups:\n\nrecipient@lumen.example\n\
Remote server returned '550 5.7.708 Service unavailable. Access denied, traffic not accepted from this IP.'";

fn report(from: &str, text: &str) -> Message {
    Message {
        from: Address::new("Mail Delivery System", from),
        subject: "Undeliverable: Plans".into(),
        body: Body { text: text.into(), html: None },
        ..Message::default()
    }
}

#[test]
fn a_bounce_that_names_5_7_708_is_explained() {
    for from in ["postmaster@tenant.example", "MAILER-DAEMON@mx.example.org", "MicrosoftExchange329e71ec88ae4615bbc36ab6ce41109e@tenant.example"] {
        let m = report(from, SAID);
        assert!(is_report(&m), "{from}");
        assert_eq!(refusal(&m), Some(Refusal::LowReputation), "{from}");
    }
}

#[test]
fn the_code_in_the_machine_part_alone_is_enough() {
    let mut m = report("someone@relay.example", "Your message couldn't be delivered.");
    m.attachments.push(Attachment::new(
        "",
        "message/delivery-status",
        b"Reporting-MTA: dns; mx.example.org\r\n\r\nFinal-Recipient: rfc822; recipient@lumen.example\r\nAction: failed\r\nStatus: 5.7.708\r\n"
            .to_vec(),
    ));
    assert!(is_report(&m));
    assert_eq!(refusal(&m), Some(Refusal::LowReputation));
}

#[test]
fn ordinary_mail_that_talks_of_it_is_not_a_report() {
    // (Somebody writing about the code is not told what it means as if it were their bounce.)
    let m = report("colleague@lumen.example", SAID);
    assert!(!is_report(&m));
    assert_eq!(refusal(&m), None);
}

#[test]
fn another_code_or_one_that_only_contains_it_is_not_explained() {
    for said in ["550 5.7.1 rejected by policy", "550 15.7.708 x", "550 5.7.7080 x", "550 5.7.708.1 x", "550 25.7.708 x", "", "5.7.70"] {
        assert_eq!(refusal_in(said), None, "{said:?}");
        assert_eq!(refusal(&report("postmaster@tenant.example", said)), None, "{said:?}");
    }
    for said in ["5.7.708", "(5.7.708)", "550 5.7.708.", "Status: 5.7.708\r\n", "#550 5.7.708 Access denied"] {
        assert_eq!(refusal_in(said), Some(Refusal::LowReputation), "{said:?}");
    }
}

#[test]
fn only_so_much_of_a_report_is_read() {
    let mut text = "x".repeat(MAX_READ);
    text.push_str(" 550 5.7.708 ");
    assert_eq!(refusal(&report("postmaster@tenant.example", &text)), None);
    // (And text that isn't ASCII, cut anywhere, is no trouble.)
    let text = "é".repeat(MAX_READ);
    assert_eq!(refusal(&report("postmaster@tenant.example", &text)), None);
}
