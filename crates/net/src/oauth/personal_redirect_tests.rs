// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! #2802: the page a personal Microsoft account (Outlook.com) is sent to, and the address it is
//! told to send the owner back to. Microsoft's account service refuses a `redirect_uri` that its
//! registration doesn't list; what is sent is what Microsoft documents for a desktop program
//! registered with `http://localhost`: that host, the port of the moment, and nothing else (no
//! path, no trailing slash, not `127.0.0.1`), on the directory the settings name (`common` when
//! none, `consumers` when that is what they say), never one of an organisation's. No browser is
//! opened and nothing leaves this machine: the sign-in is called off as soon as the page's
//! address is handed over.

use std::collections::HashMap;
use std::sync::Mutex;

use super::*;

/// The address the page would have been opened at, for an account set up with `tenant`, signing
/// in as `address`.
fn page_for(tenant: &str, address: &str) -> String {
    let oauth = OAuth { provider: OAuthProvider::Microsoft, client_id: "client-1".into(), tenant: tenant.into(), ..Default::default() };
    let opened = Mutex::new(String::new());
    let cancel = AtomicBool::new(false);
    let open = |url: &str| {
        if let Ok(mut page) = opened.lock() {
            *page = url.to_string();
        }
        cancel.store(true, Ordering::Relaxed);
    };
    let ended = sign_in_within(&Endpoints::of(&oauth), &oauth, address, &open, &cancel, Duration::from_secs(10));
    assert_eq!(ended, Err(NetError::SignInCancelled));
    opened.into_inner().unwrap()
}

fn query_of(url: &str) -> HashMap<String, String> {
    http::pairs(url.split_once('?').map_or("", |(_, query)| query)).into_iter().collect()
}

#[test]
fn a_personal_account_is_sent_back_to_localhost_with_its_port_alone() {
    for (tenant, directory) in [("", "common"), ("consumers", "consumers"), ("common", "common")] {
        let url = page_for(tenant, "ada@outlook.example");
        let (address, _) = url.split_once('?').unwrap();
        assert_eq!(address, format!("{MICROSOFT_LOGIN}/{directory}/oauth2/v2.0/authorize"), "{tenant:?}");
        let asked = query_of(&url);
        let redirect = asked.get("redirect_uri").map_or("", String::as_str);
        let port = redirect.strip_prefix("http://localhost:").unwrap_or_else(|| panic!("{redirect}"));
        // The port and nothing after it: a path or a slash the registration doesn't have is refused.
        assert!(!port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()), "{redirect}");
        assert!(port.parse::<u16>().is_ok_and(|port| port > 0), "{redirect}");
        assert!(!redirect.contains("127.0.0.1") && !redirect.ends_with('/'), "{redirect}");
        // The rest a public client's page needs, for Microsoft's account service as for an organisation's.
        let was = |name: &str| asked.get(name).map_or("(missing)", String::as_str);
        assert_eq!((was("client_id"), was("response_type"), was("response_mode")), ("client-1", "code", "query"), "{tenant:?}");
        assert_eq!(was("code_challenge_method"), "S256", "{tenant:?}");
        assert!(!asked.contains_key("client_secret"), "{tenant:?}");
    }
}

#[test]
fn the_address_the_page_is_told_is_the_one_its_code_is_traded_with() {
    // (The trade itself is `tests::signing_in_brings_back_the_tokens`; here the page alone.)
    let url = page_for("consumers", "ada@outlook.example");
    // Written so that the account service reads it as it was meant.
    assert!(url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A"), "{url}");
    assert!(!url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A%2F"), "{url}");
}
