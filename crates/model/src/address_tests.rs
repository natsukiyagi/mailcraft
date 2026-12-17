// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;

#[test]
fn a_name_ending_in_a_quote_survives_the_round_trip() {
    for name in ["Ada \"Countess\"", "Bob \"Bobby\""] {
        let list = vec![Address::new(name, "ada@example.org")];
        assert_eq!(Address::parse_list(&format_list(&list)), list, "{name}");
    }
}

/// A name written back quoted, with a quote, a backslash, a comma or a semicolon in it, reads back
/// as the same one name (#1262).
#[test]
fn a_name_written_back_quoted_reads_back_the_same() {
    for typed in ["O\"Brien, Pat", "Smith, John", "Doe; Jane", "back\\slash, too", "\"", "plain"] {
        let line = Address::new("", typed).quoted();
        assert_eq!(Address::parse_list(&line), [Address::new("", typed)], "{line}");
        let twice = format!("{line}; {}", Address::new("", typed).quoted());
        assert_eq!(Address::parse_list(&twice).len(), 2, "{twice}");
    }
    assert_eq!(Address::parse("\"O\\\"Brien, Pat\""), Some(Address::new("", "O\"Brien, Pat")));
    assert_eq!(Address::parse("\"a@example.org\""), Some(Address::new("", "a@example.org")));
}

/// An address pasted with the marks and zero-width characters that come along with it from a page
/// or another program is the address alone; and what an outgoing server can be handed is one rule
/// (#1686).
#[test]
fn an_address_pasted_with_what_shows_nothing_is_the_address_alone() {
    for pasted in [
        "ada@example.org",
        " ada@example.org ",
        "\u{202a}ada@example.org\u{202c}",
        "\u{2068}ada@example.org\u{2069}",
        "\u{200e}ada@example.org",
        "ada@example.org\u{200b}",
        "\u{feff}ada@example.org",
        "ada@exa\u{00ad}mple.org",
        "ada\u{2060}@example.org\u{034f}",
    ] {
        let typed = typed_email(pasted);
        assert_eq!(typed, "ada@example.org", "{pasted:?}");
        assert!(is_envelope_address(&typed), "{pasted:?}");
    }
    for refused in [
        "ada@example.org\u{200b}",
        "ada@exämple.org",
        "ada@example.org>",
        "\"ada\"@example.org",
        "a,b@example.org",
        "ada",
        "@example.org",
        "ada@",
        "a@b@c",
    ] {
        assert!(!is_envelope_address(refused), "{refused:?}");
    }
    assert!(!is_envelope_address(&format!("{}@example.org", "a".repeat(MAX_ADDRESS))));
    assert_eq!(typed_email("\u{200b}\u{202c}"), "");
    let line = "Ada <\u{2068}ada@example.org\u{2069}>; \u{202a}kit@example.org\u{202c}";
    assert_eq!(Address::parse_list(line), [Address::new("Ada", "ada@example.org"), Address::new("", "kit@example.org")]);
}
