// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Desktop Alerts (R7.1): the system's notifications, for the window's [`AlertHost`]. Our own
//! code over what the program is already built with, one way per system:
//!
//! - **Linux and the BSDs**: the desktop's notification service (`org.freedesktop.Notifications`,
//!   GNOME's, KDE Plasma's, mako, dunst…) over the session's D-Bus, with the same zbus as the
//!   light or dark preference (`desktop_theme`). Alerts go out from a thread of their own, so a
//!   service that is slow to answer never holds the window up; a click is the service's
//!   `ActionInvoked` for the alert's default action, where the service has actions. The body is
//!   escaped where the service reads markup in it, so that what a message says is shown as text
//!   and nothing in it is fetched. No service: Options says so.
//! - **Windows**: toasts (`Windows.UI.Notifications`), for the AppUserModelID `MailCraft.MailCraft`
//!   that the `.msi` gives its Start menu shortcut: Windows shows a program's toasts only when it
//!   knows the program by such a shortcut, so a copy the `.msi` didn't install says so in Options.
//!   The text goes into the toast's XML as text nodes, never as markup. A click while MailCraft
//!   runs comes back through the toast's `Activated`. (The process doesn't declare the id itself:
//!   that call is `unsafe` in the bindings, which this program forbids; started from the shortcut,
//!   it is the shortcut's.)
//! - **macOS**: the UserNotifications framework, only for a copy that runs from the MailCraft app
//!   (outside one, the framework would end the program). Permission is asked for when the first
//!   alert is due, not at start; refused, Options says it is turned off in System Settings. A click
//!   brings MailCraft in front, which the system does by itself; which alert was clicked isn't
//!   known here (that needs a delegate object, which can't be made without `unsafe`).
//!
//! Nothing of what an alert says is logged. No sound of our own: the system's default, which the
//! owner controls in the system's settings (on Linux and the BSDs, the desktop's sound theme's
//! for new mail and for an alarm, named in the alert, since some desktops play none unnamed).

use std::sync::mpsc::{Receiver, Sender};

use mailcraft_ui_egui::alerts::AlertHost;

/// The system's notifications for this window, where it has some. Clicks wake `ctx`.
pub fn host(ctx: egui::Context) -> Option<Box<dyn AlertHost>> {
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
    {
        Some(Box::new(freedesktop::Service::start(ctx)))
    }
    #[cfg(target_os = "windows")]
    {
        Some(Box::new(toasts::Toasts::new(ctx)))
    }
    #[cfg(target_os = "macos")]
    {
        let _ = ctx;
        Some(Box::new(apple::Notifications::new()))
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "windows",
        target_os = "macos"
    )))]
    {
        let _ = ctx;
        None
    }
}

/// Where clicks come back to the window: the alert's key, and the window is woken.
#[derive(Clone)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
struct Clicks {
    tx: Sender<u64>,
    ctx: egui::Context,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl Clicks {
    fn new(ctx: egui::Context) -> (Clicks, Receiver<u64>) {
        let (tx, rx) = std::sync::mpsc::channel();
        (Clicks { tx, ctx }, rx)
    }

    fn clicked(&self, key: u64) {
        let _ = self.tx.send(key);
        self.ctx.request_repaint();
    }
}

/// Clicks waiting for the window, at most a few at a time.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn drain(rx: &Receiver<u64>) -> Vec<u64> {
    rx.try_iter().take(20).collect()
}

/// `text` for a notification service that reads markup in an alert's body: `&`, `<` and `>` as
/// entities, so that it is shown as it is and nothing in it is read as a tag (a picture's tag
/// would have the service fetch it).
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
pub fn escape_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// Whether Windows' setting for a program's toasts (`NotificationSetting`, by its number) keeps
/// MailCraft's back: the owner's no for MailCraft (1), for every program (2), or a policy's (3).
/// Not "not toast capable by its manifest" (4), which is about a packaged app's manifest, which
/// this program has none of: a toast is tried then (#2889). Nor a number Windows may add later.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn toast_refused(setting: i32) -> bool {
    matches!(setting, 1..=3)
}

/// Windows' setting for a program's toasts, in words, for the log.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn toast_setting(setting: i32) -> &'static str {
    match setting {
        0 => "Windows shows MailCraft's notifications",
        1 => "notifications are turned off for MailCraft in Windows' Settings",
        2 => "notifications are turned off for every program in Windows' Settings",
        3 => "notifications are turned off by a policy",
        4 => "Windows says MailCraft isn't toast capable by its manifest (tried all the same)",
        _ => "Windows' setting for MailCraft's notifications is one this version doesn't know (tried all the same)",
    }
}

#[cfg(test)]
#[path = "toast_setting_tests.rs"]
mod toast_setting_tests;

#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
mod freedesktop {
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use mailcraft_ui_egui::alerts::{AlertHost, AlertKind, AlertTrouble, DesktopAlert};
    use zbus::zvariant::Value;

    use super::{Clicks, drain, escape_markup};

    const SERVICE: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";
    /// The desktop entry the service finds the program's name and icon in.
    const DESKTOP_ENTRY: &str = "io.github.billsecond.mailcraft";
    const CALL_TIMEOUT: Duration = Duration::from_secs(3);
    /// How many alerts may wait to go out; more are dropped (a flood is one alert anyway).
    const WAITING: usize = 16;
    /// How many shown alerts are remembered, for their clicks.
    const REMEMBERED: usize = 200;

    /// What is known of the service: not yet, there, or not.
    const UNKNOWN: u8 = 0;
    const THERE: u8 = 1;
    const MISSING: u8 = 2;

    pub struct Service {
        out: SyncSender<DesktopAlert>,
        clicks: Receiver<u64>,
        state: Arc<AtomicU8>,
    }

    /// Which notification (the service's id) was which alert (the window's key).
    type Shown = Arc<Mutex<VecDeque<(u32, u64)>>>;

    impl Service {
        /// Connect on a thread of its own, which then sends what the window asks for; another
        /// listens for clicks.
        pub fn start(ctx: egui::Context) -> Service {
            let (out, alerts) = std::sync::mpsc::sync_channel::<DesktopAlert>(WAITING);
            let (clicks, rx) = Clicks::new(ctx);
            let state = Arc::new(AtomicU8::new(UNKNOWN));
            let thread_state = state.clone();
            let spawned = std::thread::Builder::new().name("desktop alerts".into()).spawn(move || {
                if let Err(e) = run(&alerts, clicks, &thread_state) {
                    thread_state.store(MISSING, Ordering::Relaxed);
                    log::info!("desktop alerts can't be shown: no notification service answered ({e})");
                }
            });
            if let Err(e) = spawned {
                state.store(MISSING, Ordering::Relaxed);
                log::warn!("desktop alerts can't be shown: {e}");
            }
            Service { out, clicks: rx, state }
        }
    }

    impl AlertHost for Service {
        fn show(&self, alert: &DesktopAlert) -> Result<(), String> {
            if self.state.load(Ordering::Relaxed) == MISSING {
                return Err("no notification service".into());
            }
            match self.out.try_send(alert.clone()) {
                Ok(()) => Ok(()),
                Err(TrySendError::Full(_)) => Err("too many alerts waiting".into()),
                Err(TrySendError::Disconnected(_)) => Err("the alerts' thread has ended".into()),
            }
        }
        fn trouble(&self) -> Option<AlertTrouble> {
            (self.state.load(Ordering::Relaxed) == MISSING).then_some(AlertTrouble::NoService)
        }
        fn clicked(&self) -> Vec<u64> {
            drain(&self.clicks)
        }
    }

    /// The sending thread: connect, ask what the service can do, listen for clicks, then send.
    fn run(alerts: &Receiver<DesktopAlert>, clicks: Clicks, state: &AtomicU8) -> zbus::Result<()> {
        let bus = zbus::blocking::connection::Builder::session()?.method_timeout(CALL_TIMEOUT).build()?;
        let proxy = zbus::blocking::proxy::Builder::<zbus::blocking::Proxy<'_>>::new(&bus)
            .destination(SERVICE)?
            .path(PATH)?
            .interface(SERVICE)?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()?;
        // (Also starts a service that is started on demand.)
        let capabilities: Vec<String> = proxy.call("GetCapabilities", &())?;
        state.store(THERE, Ordering::Relaxed);
        let markup = capabilities.iter().any(|c| c == "body-markup");
        let actions = capabilities.iter().any(|c| c == "actions");
        let shown: Shown = Default::default();
        if actions {
            listen(&bus, shown.clone(), clicks);
        }
        for alert in alerts {
            let body = if markup { escape_markup(&alert.body) } else { alert.body.clone() };
            // The default action is a click on the notification itself.
            let offered: Vec<&str> = if actions { vec!["default", "Open"] } else { Vec::new() };
            let hints: HashMap<&str, Value<'_>> = hints(alert.kind).into_iter().map(|(name, value)| (name, Value::from(value))).collect();
            let sent: zbus::Result<u32> = proxy.call("Notify", &("MailCraft", 0u32, "", alert.title.as_str(), body.as_str(), offered, hints, -1i32));
            match sent {
                Ok(id) => {
                    if let Ok(mut shown) = shown.lock() {
                        if shown.len() >= REMEMBERED {
                            shown.pop_front();
                        }
                        shown.push_back((id, alert.key));
                    }
                }
                // (At warn, #2889: a debug line isn't kept in the log a report brings.)
                Err(e) => log::warn!("a desktop alert wasn't shown: the notification service said {e}"),
            }
        }
        Ok(())
    }

    /// What an alert of `kind` asks the service for besides its text (string hints).
    pub(super) fn hints(kind: AlertKind) -> Vec<(&'static str, &'static str)> {
        let mut hints = vec![("desktop-entry", DESKTOP_ENTRY)];
        // A sound from the desktop's theme (the freedesktop Sound Naming Specification); whether
        // and how it plays is the notification service's to decide. GNOME plays none without one,
        // and none when sounds are off for MailCraft or Do Not Disturb is on (#1309).
        match kind {
            AlertKind::Mail => hints.extend([("category", "email.arrived"), ("sound-name", "message-new-email")]),
            AlertKind::Reminder => hints.push(("sound-name", "alarm-clock-elapsed")),
        }
        hints
    }

    /// Listen for clicks on a thread of its own, for as long as the session's bus is there.
    fn listen(bus: &zbus::blocking::Connection, shown: Shown, clicks: Clicks) {
        let bus = bus.clone();
        let spawned = std::thread::Builder::new().name("desktop alert clicks".into()).spawn(move || {
            let listened = || -> zbus::Result<()> {
                let proxy = zbus::blocking::proxy::Builder::<zbus::blocking::Proxy<'_>>::new(&bus)
                    .destination(SERVICE)?
                    .path(PATH)?
                    .interface(SERVICE)?
                    .cache_properties(zbus::proxy::CacheProperties::No)
                    .build()?;
                for signal in proxy.receive_signal("ActionInvoked")? {
                    let Ok((id, action)) = signal.body().deserialize::<(u32, String)>() else { continue };
                    if action != "default" {
                        continue;
                    }
                    let key = shown.lock().ok().and_then(|shown| shown.iter().find(|(shown_id, _)| *shown_id == id).map(|(_, key)| *key));
                    if let Some(key) = key {
                        clicks.clicked(key);
                    }
                }
                Ok(())
            };
            if let Err(e) = listened() {
                log::debug!("clicks on desktop alerts aren't heard: {e}");
            }
        });
        if let Err(e) = spawned {
            log::debug!("clicks on desktop alerts aren't heard: {e}");
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn without_a_service_alerts_say_why() {
            let (out, _alerts) = std::sync::mpsc::sync_channel(1);
            let (_, clicks) = std::sync::mpsc::channel();
            let service = Service { out, clicks, state: Arc::new(AtomicU8::new(MISSING)) };
            assert_eq!(service.trouble(), Some(AlertTrouble::NoService));
            let alert = DesktopAlert {
                key: 1,
                kind: AlertKind::Mail,
                title: "A".into(),
                body: "B".into(),
                opens: mailcraft_ui_egui::alerts::Opens::Reminders,
            };
            assert!(service.show(&alert).is_err());
            // Known to be there: alerts queue, a few at most.
            service.state.store(THERE, Ordering::Relaxed);
            assert!(service.show(&alert).is_ok());
            assert!(service.show(&alert).is_err(), "full");
            assert_eq!(service.trouble(), None);
        }
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly")))]
#[path = "alert_hints_tests.rs"]
mod alert_hints_tests;

#[cfg(target_os = "windows")]
mod toasts {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::mpsc::Receiver;

    use mailcraft_ui_egui::alerts::{AlertHost, AlertTrouble, DesktopAlert};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{
        NotificationSetting, ToastFailedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier, ToastTemplateType,
    };
    use windows::core::{HSTRING, IInspectable};

    use super::{Clicks, drain};

    /// What the `.msi`'s Start menu shortcut tells Windows the program is (its
    /// `System.AppUserModel.ID`, `packaging/windows/mailcraft.wxs`).
    pub const APP_ID: &str = "MailCraft.MailCraft";
    /// How many toasts are kept, so that a click on one is still heard.
    const KEPT: usize = 50;

    pub struct Toasts {
        clicks: Clicks,
        rx: Receiver<u64>,
        installed: bool,
        turned_off: Mutex<bool>,
        /// What the log was last told of Windows' setting for MailCraft's notifications.
        said: Mutex<Option<String>>,
        kept: Mutex<VecDeque<ToastNotification>>,
    }

    impl Toasts {
        pub fn new(ctx: egui::Context) -> Toasts {
            let (clicks, rx) = Clicks::new(ctx);
            let installed = crate::install::this_copy() == crate::install::Install::Msi;
            if !installed {
                // (Said at start, #2889: Options says it too, but a report brings the log.)
                log::info!("desktop alerts can't be shown: this copy isn't the one the .msi installed, so Windows doesn't know it");
            }
            Toasts { clicks, rx, installed, turned_off: Mutex::new(false), said: Mutex::new(None), kept: Mutex::new(VecDeque::new()) }
        }

        /// Tell the log what Windows says of MailCraft's notifications, when that changed.
        fn say_once(&self, what: Option<&str>) {
            let Ok(mut said) = self.said.lock() else { return };
            if said.as_deref() == what {
                return;
            }
            match what {
                Some(what) => log::warn!("desktop alerts: {what}"),
                None => log::info!("desktop alerts: Windows shows MailCraft's notifications"),
            }
            *said = what.map(str::to_owned);
        }

        fn toast(&self, alert: &DesktopAlert) -> Result<(), String> {
            let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID)).map_err(|e| e.to_string())?;
            // What Windows says of MailCraft's notifications. Only the owner's, the system's or a
            // policy's no keeps the toast back; "not toast capable by its manifest" is about a
            // packaged app's manifest, which this program has none of, and is tried all the same
            // (#2889). Said in the log once, until it changes.
            match notifier.Setting() {
                Ok(setting) => {
                    let off = super::toast_refused(setting.0);
                    if let Ok(mut turned_off) = self.turned_off.lock() {
                        *turned_off = off;
                    }
                    self.say_once(if setting == NotificationSetting::Enabled { None } else { Some(super::toast_setting(setting.0)) });
                    if off {
                        return Err(super::toast_setting(setting.0).to_owned());
                    }
                }
                // (Windows doesn't know the AppUserModelID: no Start menu shortcut carries it.)
                Err(e) => self.say_once(Some(&format!("Windows can't say whether it shows them ({e})"))),
            }
            self.show_on(&notifier, alert).map_err(|e| e.to_string())
        }

        /// The toast for `alert`, handed to `notifier`.
        fn show_on(&self, notifier: &ToastNotifier, alert: &DesktopAlert) -> windows::core::Result<()> {
            // A title line and a body line, as text nodes: nothing of the message is read as XML.
            let xml: XmlDocument = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
            let lines = xml.GetElementsByTagName(&HSTRING::from("text"))?;
            for (at, text) in [(0u32, alert.title.as_str()), (1, alert.body.as_str())] {
                let node = xml.CreateTextNode(&HSTRING::from(text))?;
                lines.GetAt(at)?.AppendChild(&node)?;
            }
            let toast = ToastNotification::CreateToastNotification(&xml)?;
            let (clicks, key) = (self.clicks.clone(), alert.key);
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
                clicks.clicked(key);
                Ok(())
            }))?;
            // A toast Windows takes and then doesn't show says so here, not to `Show` (#2889).
            let failed = toast.Failed(&TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(move |_, args| {
                let code = args.as_ref().and_then(|a| a.ErrorCode().ok());
                match code {
                    Some(code) => log::warn!("a desktop alert wasn't shown: Windows said {code} ({})", code.message()),
                    None => log::warn!("a desktop alert wasn't shown: Windows said it failed"),
                }
                Ok(())
            }));
            if let Err(e) = failed {
                log::debug!("desktop alerts: a toast's failure can't be heard ({e})");
            }
            notifier.Show(&toast)?;
            if let Ok(mut kept) = self.kept.lock() {
                if kept.len() >= KEPT {
                    kept.pop_front();
                }
                kept.push_back(toast);
            }
            Ok(())
        }
    }

    impl AlertHost for Toasts {
        fn show(&self, alert: &DesktopAlert) -> Result<(), String> {
            if !self.installed {
                return Err("not installed by the .msi".into());
            }
            self.toast(alert)
        }
        fn trouble(&self) -> Option<AlertTrouble> {
            if !self.installed {
                return Some(AlertTrouble::NotInstalled);
            }
            self.turned_off.lock().ok().filter(|off| **off).map(|_| AlertTrouble::TurnedOff)
        }
        fn clicked(&self) -> Vec<u64> {
            drain(&self.rx)
        }
    }
}

#[cfg(target_os = "macos")]
mod apple {
    use std::sync::{Arc, Mutex};

    use block2::RcBlock;
    use mailcraft_ui_egui::alerts::{AlertHost, AlertTrouble, DesktopAlert};
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNNotificationSound, UNUserNotificationCenter,
    };

    /// How many alerts wait for the owner's answer about permission; more are dropped.
    const WAITING: usize = 20;

    #[derive(Default)]
    enum Permission {
        /// Not asked yet.
        #[default]
        Unknown,
        /// Asked: these wait for the answer.
        Asking(Vec<DesktopAlert>),
        Granted,
        Refused,
    }

    pub struct Notifications {
        in_app: bool,
        permission: Arc<Mutex<Permission>>,
    }

    impl Notifications {
        pub fn new() -> Notifications {
            // Outside an app bundle there is no notification centre for the program, and asking
            // for it ends the program.
            let bundle = NSBundle::mainBundle();
            let in_app = bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app");
            Notifications { in_app, permission: Default::default() }
        }
    }

    /// Hand one alert to the notification centre.
    fn post(alert: &DesktopAlert) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&alert.title));
        content.setBody(&NSString::from_str(&alert.body));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let id = NSString::from_str(&format!("mailcraft-alert-{}", alert.key));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
        UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
    }

    impl AlertHost for Notifications {
        fn show(&self, alert: &DesktopAlert) -> Result<(), String> {
            if !self.in_app {
                return Err("not running from the app".into());
            }
            let Ok(mut permission) = self.permission.lock() else { return Err("the permission's state is lost".into()) };
            match &mut *permission {
                Permission::Granted => {
                    post(alert);
                    Ok(())
                }
                Permission::Refused => Err("turned off in System Settings".into()),
                Permission::Asking(waiting) => {
                    if waiting.len() < WAITING {
                        waiting.push(alert.clone());
                    }
                    Ok(())
                }
                Permission::Unknown => {
                    *permission = Permission::Asking(vec![alert.clone()]);
                    drop(permission);
                    // Asked once; afterwards the system answers at once with what the owner chose.
                    let shared = self.permission.clone();
                    let answered = RcBlock::new(move |granted: Bool, _: *mut NSError| {
                        let Ok(mut permission) = shared.lock() else { return };
                        let waiting = match std::mem::take(&mut *permission) {
                            Permission::Asking(waiting) => waiting,
                            _ => Vec::new(),
                        };
                        *permission = if granted.as_bool() { Permission::Granted } else { Permission::Refused };
                        if granted.as_bool() {
                            waiting.iter().for_each(post);
                        }
                    });
                    let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
                    UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(options, &answered);
                    Ok(())
                }
            }
        }
        fn trouble(&self) -> Option<AlertTrouble> {
            if !self.in_app {
                return Some(AlertTrouble::OutsideApp);
            }
            matches!(self.permission.lock().as_deref(), Ok(Permission::Refused)).then_some(AlertTrouble::TurnedOff)
        }
    }
}

#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
mod tests {
    use super::*;

    #[test]
    fn markup_in_a_body_is_shown_as_text() {
        assert_eq!(
            escape_markup("<img src=\"http://track.example/p.gif\"> & <b>x</b>"),
            "&lt;img src=\"http://track.example/p.gif\"&gt; &amp; &lt;b&gt;x&lt;/b&gt;"
        );
        assert_eq!(escape_markup("plain text, ünïcödé"), "plain text, ünïcödé");
        assert_eq!(escape_markup(""), "");
    }
}
