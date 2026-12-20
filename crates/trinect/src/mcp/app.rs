//! The window's side of MCP: the channel opened and closed with the
//! preference, the calls run on the open tabs, and the notice that an AI
//! client is connected.

use std::collections::HashMap;
use std::time::Instant;

use eframe::egui;

use super::{channel, tools};
use crate::i18n::t;
use crate::icons::{self, Icon};
use crate::{Trinect, style, tab_state, theme};

impl Trinect {
    /// Opens or closes the channel of `trinect mcp` as the preference says
    /// and answers the calls that came.
    pub(crate) fn mcp_tick(&mut self, ctx: &egui::Context) {
        if !self.prefs.mcp.enabled {
            self.mcp = None;
            self.mcp_failed = false;
            self.mcp_clients.clear();
            return;
        }
        if self.mcp.is_none() && !self.mcp_failed {
            let wake = ctx.clone();
            match channel::listen(self.runtime.handle(), move || wake.request_repaint()) {
                Ok(listener) => self.mcp = Some(listener),
                Err(error) => {
                    log::warn!("mcp.listen: {error}");
                    self.mcp_failed = true;
                    let text = t!("mcp-settings-failed", error = error.to_string());
                    self.notices.error(text, Instant::now());
                }
            }
        }
        let Some(listener) = &self.mcp else { return };
        let events: Vec<_> = std::iter::from_fn(|| listener.try_recv()).collect();
        for event in events {
            match event {
                channel::Event::Hello(client, name) => {
                    log::info!("mcp.client {client}: {name}");
                    self.mcp_clients.insert(client, name);
                }
                channel::Event::Gone(client) => {
                    log::info!("mcp.gone {client}");
                    self.mcp_clients.remove(&client);
                }
                channel::Event::Call(client, call) => self.mcp_call(client, call),
            }
        }
    }

    /// Runs a tool for an AI client; the call is answered here or by the
    /// task it starts. The log gets the tool, never its output.
    fn mcp_call(&mut self, client: channel::ClientId, call: channel::Call) {
        log::info!("mcp.call {client}: {}", call.tool);
        let result = match call.tool.as_str() {
            tools::LIST_CONNECTIONS => {
                let open: HashMap<&str, &'static str> = self
                    .sessions
                    .iter()
                    .filter_map(|(_, tab)| Some((tab.connection.as_deref()?, tab_state(tab))))
                    .collect();
                tools::list_connections(&self.catalog, &self.prefs.mcp, &call.arguments, |id| {
                    open.get(id).copied()
                })
            }
            tool => tools::error(t!("mcp-error-tool", tool = tool)),
        };
        let _ = call.reply.send(result);
    }

    /// "Claude estÃ¡ usando o Trinect" over everything while an AI client is
    /// connected.
    pub(crate) fn mcp_banner(&self, ui: &mut egui::Ui) {
        if self.mcp_clients.is_empty() {
            return;
        }
        let mut names: Vec<&str> =
            self.mcp_clients.values().map(String::as_str).filter(|name| !name.is_empty()).collect();
        names.sort_unstable();
        names.dedup();
        let text = if names.is_empty() {
            t!("mcp-using-unnamed")
        } else {
            t!("mcp-using", client = names.join(", "))
        };
        let theme = theme::current(ui.ctx());
        egui::Panel::top("mcp-banner")
            .exact_size(28.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme.accent_fill.color32())
                    .inner_margin(egui::Margin::symmetric(12, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = style::SPACE_2;
                    let color = theme.on_accent.color32();
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                    icons::paint(ui.painter(), rect, Icon::Activity, color);
                    ui.label(egui::RichText::new(text).font(style::strong(style::TEXT_BODY)).color(color));
                });
            });
    }
}
