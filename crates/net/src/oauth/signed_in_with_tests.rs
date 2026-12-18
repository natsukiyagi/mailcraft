// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The address an owner signed in with, beside the one the provider names (#1890): a personal
//! Microsoft account with two aliases names its primary one whichever was typed. Every token and
//! address here is made up.

use super::*;

fn id_token(claims: &str) -> String {
    format!("{}.{}.c2lnbmF0dXJl", URL_SAFE_NO_PAD.encode(r#"{"typ":"JWT","alg":"RS256"}"#), URL_SAFE_NO_PAD.encode(claims))
}

#[test]
fn the_address_signed_in_with_is_kept_when_it_is_another() {
    let noor = identity(&id_token(r#"{"email":"noor@example.org","preferred_username":" noor@outlook.example "}"#));
    assert_eq!((noor.email.as_str(), noor.signed_in_with.as_str()), ("noor@example.org", "noor@outlook.example"));
    assert!(!noor.someone_else("noor@outlook.example", "") && noor.by_another_alias("noor@outlook.example"));
    assert!(noor.someone_else("ada@outlook.example", ""));
    // The same address twice, whatever the case, is one.
    let same = identity(&id_token(r#"{"email":"noor@example.org","preferred_username":"Noor@Example.org"}"#));
    assert_eq!((same.email.as_str(), same.signed_in_with.as_str()), ("noor@example.org", ""));
    // Without `email`, `preferred_username` is the address named, and nothing else.
    let only = identity(&id_token(r#"{"preferred_username":"noor@outlook.example"}"#));
    assert_eq!((only.email.as_str(), only.signed_in_with.as_str()), ("noor@outlook.example", ""));
    // Something that isn't an address is no address signed in with.
    for junk in [r#""+44 20 7946 0000""#, r#""noor""#, r#""a@b@c""#, r#"" ""#, "42", "null"] {
        let tokens = identity(&id_token(&format!(r#"{{"email":"noor@example.org","preferred_username":{junk}}}"#)));
        assert_eq!((tokens.email.as_str(), tokens.signed_in_with.as_str()), ("noor@example.org", ""), "{junk}");
    }
    let long = format!(r#"{{"email":"noor@example.org","preferred_username":"{}@outlook.example"}}"#, "n".repeat(300));
    assert!(identity(&id_token(&long)).signed_in_with.is_empty());
}
