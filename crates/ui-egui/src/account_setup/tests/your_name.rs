// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! #1628: an account that signs in with a password was added without the owner's name unless
//! they opened the first page's advanced options, so its mail went out from the bare address.
//! The sign-in page asks for it now, and Account Settings shows it first.

use super::*;

/// A mail exchanger that is nobody's this program knows: the servers are guessed, and the
/// account signs in with a password.
const HOSTED_MX: &str = "mx.hosted.example";

/// The sign-in page of a new password account asks for the name, after the password (which
/// keeps the keyboard); the name typed there is the one the account is tried and added with, and
/// what its mail is from. In both themes.
#[test]
fn the_sign_in_page_asks_for_the_name_mail_goes_out_with() {
    for theme in ["light", "dark"] {
        let mut a = app(false);
        a.execute("ui.theme", json!({"value": theme})).unwrap();
        lookups(&mut a, Some(Ok(vec![HOSTED_MX])));
        let tried = checks(&mut a, Some(Ok(())));
        let _synced = syncs(&mut a);
        let mut h = open(a, json!({}));
        connect(&mut h, "noor@lumen.example");
        assert_eq!(page(&h), Some(Page::Password));
        assert!(says(&h, "Your name"), "the sign-in page asks for the name");
        if let Ok(dir) = std::env::var("MAILCRAFT_SHOTS_DIR") {
            h.render().unwrap().save(std::path::Path::new(&dir).join(format!("sign-in-your-name-{theme}.png"))).unwrap();
        }
        // What is typed first goes to the password, as before.
        type_text(&mut h, TYPED);
        assert!(wizard(&h).is_some_and(|w| !w.password.0.is_empty() && w.name.is_empty()));
        wizard_mut(&mut h).name = " Noor Haddad ".into();
        press(&mut h, Key::Enter);
        assert_eq!(page(&h), Some(Page::Done));
        assert_eq!(tried.lock().unwrap()[0].0.display_name, "Noor Haddad");
        let account = h.state().session.mailbox.accounts.iter().find(|a| a.email == "noor@lumen.example").unwrap().clone();
        assert_eq!(account.display_name, "Noor Haddad");
        let from = account.from_address("");
        assert_eq!((from.name.as_str(), from.email.as_str()), ("Noor Haddad", "noor@lumen.example"));
    }
}

/// Account Settings has no second name field on its sign-in: the name is changed where it is,
/// at the top of the page, and goes out as `displayName`, never as the folder pane's name.
#[test]
fn account_settings_change_the_name_mail_goes_out_with() {
    let mut a = app(true);
    let params = json!({"email": "noor@lumen.example", "username": "noor",
        "incoming": {"host": "imap.lumen.example", "port": 993}, "outgoing": {"host": "smtp.lumen.example", "port": 587, "security": "starttls"}});
    let id = a.execute("account.add", params).unwrap()["id"].as_u64().unwrap();
    let mut h = open(a, json!({"id": id}));
    h.run_steps(2);
    assert_eq!(page(&h), Some(Page::Settings));
    assert_eq!(h.query_all_by_label("Your name").count(), 1, "one name field");
    assert!(says(&h, "Account name"));
    wizard_mut(&mut h).name = "Noor Haddad".into();
    assert_eq!(wizard(&h).unwrap().edit_command(), Some(("account.edit", json!({"id": id, "displayName": "Noor Haddad"}))));
    click(&mut h, "Save");
    assert_eq!(page(&h), None);
    let account = h.state().session.mailbox.account(id).unwrap();
    assert_eq!((account.display_name.as_str(), account.name.as_str()), ("Noor Haddad", "noor@lumen.example"));
    assert_eq!(account.address().name, "Noor Haddad");
}
