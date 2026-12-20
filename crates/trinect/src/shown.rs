use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui::{self, ViewportId};

/// The pass and window that last drew a view, shared with the task that
/// feeds it: new data repaints only a view someone sees, so tabs in the
/// background and minimized columns cost no repaint. The view catches up
/// from the state the task kept when it is drawn again.
#[derive(Clone, Default)]
pub struct Shown(Arc<Mutex<Option<(ViewportId, u64)>>>);

impl Shown {
    pub fn mark(&self, ctx: &egui::Context) {
        let drawn = (ctx.viewport_id(), ctx.cumulative_pass_nr());
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(drawn);
    }

    /// The window that drew the view in its last finished pass, or in
    /// the one running now.
    pub fn viewport(&self, ctx: &egui::Context) -> Option<ViewportId> {
        let (viewport, pass) = (*self.0.lock().unwrap_or_else(PoisonError::into_inner))?;
        (pass + 1 >= ctx.cumulative_pass_nr_for(viewport)).then_some(viewport)
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::RawInput;

    use super::*;

    #[test]
    fn only_a_screen_drawn_in_the_last_pass_asks_for_repaint() {
        let ctx = egui::Context::default();
        let shown = Shown::default();
        assert_eq!(shown.viewport(&ctx), None, "never drawn");
        ctx.run_ui(RawInput::default(), |ui| shown.mark(ui.ctx())).textures_delta.clear();
        assert_eq!(shown.viewport(&ctx), Some(ViewportId::ROOT));
        // Idle: no pass ran since, the screen is still the one in sight.
        assert_eq!(shown.viewport(&ctx), Some(ViewportId::ROOT));
        // Another tab drawn in its place.
        ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
        assert_eq!(shown.viewport(&ctx), None);
    }
}
