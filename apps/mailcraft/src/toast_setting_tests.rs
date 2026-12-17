// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What Windows says of MailCraft's toasts, and which of it keeps one back (#2889).

use super::{toast_refused, toast_setting};

#[test]
fn only_a_no_from_the_owner_the_system_or_a_policy_keeps_a_toast_back() {
    // Enabled, then DisabledForApplication, DisabledForUser, DisabledByGroupPolicy.
    assert!(!toast_refused(0));
    assert!(toast_refused(1));
    assert!(toast_refused(2));
    assert!(toast_refused(3));
    // DisabledByManifest is about a packaged app's manifest, which MailCraft has none of: the
    // toast is tried, and the log says what Windows said.
    assert!(!toast_refused(4));
    // A setting a later Windows adds, or a number that makes no sense: tried.
    for unknown in [5, 99, -1, i32::MIN, i32::MAX] {
        assert!(!toast_refused(unknown), "{unknown}");
    }
}

#[test]
fn every_setting_is_said_in_words_for_the_log() {
    let said: Vec<&str> = [0, 1, 2, 3, 4, 5, -1].into_iter().map(toast_setting).collect();
    assert!(said.iter().all(|s| !s.is_empty()));
    // Each of Windows' own is told apart from the others.
    let mut distinct = said[..5].to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 5);
    assert!(toast_setting(4).contains("tried all the same"));
}
