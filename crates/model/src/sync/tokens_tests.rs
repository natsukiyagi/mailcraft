// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! When an access token counts as fresh: the margin before renewing never exceeds half its life,
//! so a provider's short-lived tokens (Keycloak's five minutes) are used, not renewed in a loop.

use super::{FRESH_MARGIN, Tokens};

const NOW: i64 = 1_791_993_600;

fn living(seconds: i64) -> Tokens {
    Tokens { access: "a".into(), expires_at: NOW + seconds, issued_at: NOW, ..Tokens::default() }
}

#[test]
fn a_token_just_handed_out_is_fresh_however_short_it_lives() {
    for life in [60, 300, 600, 900, 3_600] {
        let t = living(life);
        assert!(t.fresh(NOW) && t.fresh_for(NOW, 600), "a token of {life} s just handed out");
    }
}

#[test]
fn a_long_lived_token_keeps_the_whole_margin() {
    // An hour (Microsoft's, Google's): renewed once fewer than the margin and the wish remain.
    let t = living(3_600);
    assert!(t.fresh_for(NOW + 3_600 - FRESH_MARGIN - 600 - 1, 600));
    assert!(!t.fresh_for(NOW + 3_600 - FRESH_MARGIN - 600, 600));
}

#[test]
fn a_short_lived_token_is_renewed_after_half_its_life() {
    let t = living(300);
    assert!(t.fresh_for(NOW + 149, 600));
    assert!(!t.fresh_for(NOW + 150, 600));
    assert!(!t.fresh(NOW + 300));
}

#[test]
fn a_token_whose_start_isnt_known_keeps_the_old_rule() {
    // As every token made before `issued_at` was: the whole margin.
    let t = Tokens { issued_at: 0, ..living(3_600) };
    assert!(t.fresh_for(NOW + 3_600 - FRESH_MARGIN - 600 - 1, 600));
    assert!(!Tokens { issued_at: 0, ..living(300) }.fresh(NOW));
    // Nonsense (it ran out before it began) is no shorter margin either.
    assert!(!Tokens { issued_at: NOW + 10_000, ..living(300) }.fresh(NOW));
    // No access token is never fresh.
    assert!(!Tokens { access: String::new(), ..living(3_600) }.fresh(NOW));
}

/// (#1890) A personal Microsoft account with two aliases names its primary one, but the owner
/// signed in with, and typed, the other: that is the same account, and nobody else is.
#[test]
fn the_address_signed_in_with_is_the_same_accounts() {
    let noor = Tokens { email: "noor@example.org".into(), signed_in_with: " Noor@Outlook.example ".into(), ..Default::default() };
    assert!(!noor.someone_else("noor@outlook.example", ""));
    assert!(!noor.someone_else("noor@example.org", ""));
    assert!(!noor.someone_else("other@example.org", "noor@outlook.example"));
    assert!(noor.someone_else("other@outlook.example", ""));
    assert!(noor.someone_else("", ""));
    assert!(noor.by_another_alias("NOOR@outlook.example"));
    assert!(!noor.by_another_alias("noor@example.org") && !noor.by_another_alias("other@outlook.example") && !noor.by_another_alias(""));
    // Tokens that name nobody are the account's, as they were.
    let nameless = Tokens { signed_in_with: "noor@outlook.example".into(), ..Default::default() };
    assert!(!nameless.someone_else("anyone@example.org", ""));
    assert!(!Tokens { email: "noor@example.org".into(), ..Default::default() }.by_another_alias("noor@outlook.example"));
}
