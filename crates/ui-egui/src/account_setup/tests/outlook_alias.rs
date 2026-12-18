// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! (#1890) A personal Microsoft account whose primary alias is a custom-domain address, already
//! set up here as an IMAP account of its own, is added under its Outlook.com address. Every
//! sign-in here is made up; no server is reached.

use super::*;

/// The custom-domain alias, set up already as an account of its own at another provider.
const CUSTOM: &str = "noor@example.org";
/// The Outlook.com address typed.
const TYPED: &str = "noor@outlook.com";

/// Add Account for [`TYPED`], Microsoft answering with `signed`; with [`CUSTOM`] set up first
/// when `taken`.
fn setup(signed: SignedIn, taken: bool) -> Harness<'static, MailApp> {
    let mut a = app(false);
    a.services.microsoft_client_id = APP_ID.into();
    if taken {
        a.execute("account.add", json!({"email": CUSTOM, "name": "Noor at the new provider"})).unwrap();
    }
    lookups(&mut a, Some(Ok(vec!["123456789.pamx1.hotmail.com"])));
    sign_ins(&mut a, Some(Ok(signed)));
    syncs(&mut a);
    let mut h = open(a, json!({}));
    connect(&mut h, TYPED);
    h.run_steps(4);
    h
}

fn personal(email: &str, signed_in_with: &str) -> SignedIn {
    SignedIn { tenant: Directory::PERSONAL_TENANT.into(), signed_in_with: signed_in_with.into(), ..signed_in_as(email) }
}

fn usable(h: &Harness<'static, MailApp>, label: &str) -> bool {
    !egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_role_and_label(Role::Button, label)).is_disabled()
}

/// Microsoft names the primary alias and says the address typed was the one signed in with: the
/// same account, added under the address typed with no question, beside the IMAP account.
#[test]
fn signed_in_with_the_address_typed_is_the_account_typed() {
    for taken in [false, true] {
        let mut h = setup(personal(CUSTOM, TYPED), taken);
        assert_eq!(page(&h), Some(Page::Done), "taken: {taken}");
        let account = h.state().session.mailbox.accounts.iter().find(|a| a.email == TYPED).cloned().unwrap();
        assert_eq!((account.username.as_str(), account.kind), (CUSTOM, AccountKind::Microsoft));
        let tokens = h.state().tokens.get(&account.id).cloned().unwrap();
        assert!(!h.state_mut().signed_in_as_other(account.id, &tokens));
        assert_eq!(addresses(&h).iter().filter(|a| a.as_str() == CUSTOM).count(), usize::from(taken));
    }
}

/// Without the address signed in with, the owner is asked, and told before choosing that the
/// address Microsoft named is set up already: "Use …" is off, "Keep …" adds the account typed.
#[test]
fn a_custom_domain_alias_set_up_already_is_said_and_the_outlook_address_can_be_kept() {
    let mut h = setup(personal(CUSTOM, ""), true);
    assert_eq!(page(&h), Some(Page::SomeoneElse));
    assert!(says(&h, "noor@example.org is already set up in MailCraft (\"Noor at the new provider\" in the folder pane)"));
    assert!(!says(&h, "or set up the account you signed in as instead"));
    assert!(!usable(&h, "Use noor@example.org"));
    assert!(says(&h, "Only keep noor@outlook.com if both addresses are aliases of the same Microsoft account."));
    assert!(wizard(&h).unwrap().can_keep_alias() && h.state().tokens.is_empty());
    for theme in ["light", "dark"] {
        h.state_mut().execute("ui.theme", json!({"value": theme})).unwrap();
        h.run_steps(2);
        if let Ok(dir) = std::env::var("MAILCRAFT_SHOTS_DIR") {
            h.render().unwrap().save(std::path::Path::new(&dir).join(format!("outlook-alias-{theme}.png"))).unwrap();
        }
    }
    click(&mut h, "Keep noor@outlook.com");
    assert_eq!(page(&h), Some(Page::Done));
    let kept = h.state().session.mailbox.accounts.iter().find(|a| a.email == TYPED).cloned().unwrap();
    assert_eq!(kept.username, CUSTOM);
    let tokens = h.state().tokens.get(&kept.id).cloned().unwrap();
    assert!(!h.state_mut().signed_in_as_other(kept.id, &tokens));
    // The IMAP account is as it was, with nothing of the sign-in.
    let imap = h.state().session.mailbox.accounts.iter().find(|a| a.email == CUSTOM).cloned().unwrap();
    assert!(imap.oauth.is_none() && !h.state().tokens.contains_key(&imap.id));
}

/// When the address Microsoft named isn't set up, "Use …" stays, and nothing is said about it.
#[test]
fn a_custom_domain_alias_not_set_up_can_still_be_used() {
    let h = setup(personal(CUSTOM, ""), false);
    assert_eq!(page(&h), Some(Page::SomeoneElse));
    assert!(usable(&h, "Use noor@example.org") && !says(&h, "already set up"));
    assert!(wizard(&h).unwrap().can_keep_alias());
}

/// Somebody else's sign-in is never taken for the account typed: another address signed in
/// with, an organisation's account, or another Outlook.com address named.
#[test]
fn another_accounts_sign_in_is_never_the_account_typed() {
    let cases = [
        personal(CUSTOM, "someone@outlook.com"),
        SignedIn { tenant: "organizations".into(), ..signed_in_as(CUSTOM) },
        SignedIn { tenant: String::new(), ..signed_in_as(CUSTOM) },
        personal("someone@outlook.com", ""),
        personal("someone@hotmail.com", "someone.else@outlook.com"),
    ];
    for signed in cases {
        let h = setup(signed.clone(), false);
        assert_eq!(page(&h), Some(Page::SomeoneElse), "{}", signed.email);
        assert_eq!(addresses(&h), [""]);
        assert!(h.state().tokens.is_empty());
        let keep = signed.email == CUSTOM && signed.tenant == Directory::PERSONAL_TENANT;
        assert_eq!(wizard(&h).unwrap().can_keep_alias(), keep, "{}", signed.email);
        assert_eq!(h.query_by_role_and_label(Role::Button, "Keep noor@outlook.com").is_some(), keep);
    }
}
