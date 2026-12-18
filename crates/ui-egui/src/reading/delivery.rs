// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a **delivery report** (a bounce) means, above it where it is read, when its own words
//! don't say it plainly and there is something the owner can do (#2715). Which report names
//! which refusal is the model's ([`mailcraft_model::delivery_report`]): this only says it, in
//! our words. The report's own words are never shown here.

use egui::{Sense, Ui, vec2};
use mailcraft_model::Message;
use mailcraft_model::delivery_report::{Refusal, refusal};

use super::Place;
use super::remote::notice;
use crate::theme::{Tokens, regular, semibold};
use crate::{MailApp, icons};

/// What a refusal is, in a line, and what it means and what can be done about it.
pub(crate) fn said(r: Refusal) -> (&'static str, &'static str) {
    match r {
        Refusal::LowReputation => (
            tl!("Microsoft 365 didn't deliver your message: it doesn't trust mail from your organisation yet (5.7.708)."),
            tl!(
                "This report says Microsoft turned your message away on its way out of your organisation, because of the reputation of the addresses it sends your organisation's mail from. Microsoft decides this for your organisation's whole Microsoft 365 account, often one that is new or has just added its own domain: MailCraft and the recipient can't change it. Your Microsoft 365 administrator can check that no account of the organisation has been sending spam and that its domain's SPF, DKIM and DMARC records are in place, then ask Microsoft support to lift the restriction."
            ),
        ),
    }
}

/// The note above a delivery report that names a refusal explained.
pub(super) fn bar(app: &mut MailApp, ui: &mut Ui, m: &Message, place: Place, t: &Tokens) {
    let Some(r) = refusal(m) else { return };
    let (lead, why) = said(r);
    let shown = notice(t.accent, t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), rect.shrink(1.0), "info", t.accent, t.accent);
            ui.add(egui::Label::new(egui::RichText::new(lead).font(semibold(11.5)).color(t.text)).wrap());
        });
        egui::Frame::NONE.inner_margin(egui::Margin { left: 22, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(why).font(regular(11.5)).color(t.text_dim)).wrap());
        });
    });
    if place == Place::Pane {
        app.hit.add("deliveryReport", m.id, shown.response.rect);
    }
}
