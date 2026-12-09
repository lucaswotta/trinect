//! Holding a session tab and dragging it: to another place in its bar, to
//! the bar of another window, or out of the bar into a window of its own.
//!
//! Each bar records where the last frame laid it out. Windows know where
//! they are on the screen only on X11 and Windows; on Wayland the
//! compositor keeps that, so a tab reaches another window's bar there by
//! its menu or a double click, and dragging it out still opens a window.

use std::collections::HashMap;

use eframe::egui::{self, Pos2, Rect, Vec2};

use crate::tabs::TabId;

/// How far above or below its bar the pointer may go and still reorder;
/// past it the tab comes out of the bar.
pub const REORDER_REACH: f32 = 32.0;

/// The tab bar of the main window or of a session window, by its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bar {
    Main,
    Window(u64),
}

/// A bar as the last frame laid it out, in the points of its window.
#[derive(Debug, Clone)]
pub struct BarPlace {
    pub rect: Rect,
    /// The top left of the window's inside on the screen, when the
    /// platform tells.
    pub origin: Option<Pos2>,
    /// Each session tab of the bar, in order.
    pub tabs: Vec<(TabId, Rect)>,
    pub viewport: egui::ViewportId,
}

impl BarPlace {
    fn on_screen(&self, rect: Rect) -> Option<Rect> {
        self.origin.map(|origin| rect.translate(origin.to_vec2()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    /// Dropped in a bar: before that tab, or last.
    Bar { bar: Bar, before: Option<TabId> },
    /// Out of every bar: a window of its own, at that point of the screen
    /// when it is known.
    Out(Option<Pos2>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    pub tab: TabId,
    pub from: Bar,
    pub target: Target,
    /// The pointer in the window the drag started in.
    pub pointer: Pos2,
}

/// Where a tab of `from` held at `pointer`, in the points of its window,
/// would land.
pub fn target(tab: TabId, from: Bar, pointer: Pos2, bars: &HashMap<Bar, BarPlace>) -> Target {
    let Some(source) = bars.get(&from) else { return Target::Out(None) };
    let reach = Vec2::new(0.0, REORDER_REACH);
    if source.rect.expand2(reach).contains(pointer) {
        return Target::Bar { bar: from, before: before(tab, &source.tabs, pointer.x) };
    }
    let screen = source.origin.map(|origin| origin + pointer.to_vec2());
    if let Some(screen) = screen {
        for (bar, place) in bars.iter().filter(|(bar, _)| **bar != from) {
            let Some(rect) = place.on_screen(place.rect) else { continue };
            if rect.expand2(reach).contains(screen) {
                let tabs: Vec<(TabId, Rect)> = place
                    .tabs
                    .iter()
                    .filter_map(|(id, rect)| place.on_screen(*rect).map(|rect| (*id, rect)))
                    .collect();
                return Target::Bar { bar: *bar, before: before(tab, &tabs, screen.x) };
            }
        }
    }
    Target::Out(screen)
}

/// The first other tab whose middle is right of `x`.
fn before(tab: TabId, tabs: &[(TabId, Rect)], x: f32) -> Option<TabId> {
    tabs.iter().filter(|(id, _)| *id != tab).find(|(_, rect)| rect.center().x > x).map(|(id, _)| *id)
}

/// Where the insertion line of `before` goes in a bar, in its points.
pub fn marker_x(place: &BarPlace, before: Option<TabId>) -> f32 {
    match before {
        Some(id) => place.tabs.iter().find(|(tab, _)| *tab == id).map(|(_, rect)| rect.left()),
        None => place.tabs.last().map(|(_, rect)| rect.right()),
    }
    .unwrap_or(place.rect.left())
}

/// A drop changes nothing when the tab lands where it already is.
pub fn moves(tab: TabId, from: Bar, target: Target, order: &[TabId]) -> bool {
    match target {
        Target::Bar { bar, before } if bar == from => {
            let Some(at) = order.iter().position(|id| *id == tab) else { return false };
            let next = order.get(at + 1).copied();
            before != next && before != Some(tab)
        }
        _ => true,
    }
}

fn bars_id() -> egui::Id {
    egui::Id::unique("tab-drag-bars")
}

fn drag_id() -> egui::Id {
    egui::Id::unique("tab-drag")
}

pub fn bars(ctx: &egui::Context) -> HashMap<Bar, BarPlace> {
    ctx.data(|data| data.get_temp(bars_id())).unwrap_or_default()
}

pub fn record(ctx: &egui::Context, bar: Bar, place: BarPlace) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<HashMap<Bar, BarPlace>>(bars_id()).insert(bar, place);
    });
}

/// Forgets the bars of windows that closed.
pub fn keep_bars(ctx: &egui::Context, live: impl Fn(Bar) -> bool) {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<HashMap<Bar, BarPlace>>(bars_id()).retain(|bar, _| live(*bar));
    });
}

pub fn current(ctx: &egui::Context) -> Option<Drag> {
    ctx.data(|data| data.get_temp::<Option<Drag>>(drag_id())).flatten()
}

pub fn set(ctx: &egui::Context, drag: Option<Drag>) {
    ctx.data_mut(|data| data.insert_temp(drag_id(), drag));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::Tabs;

    fn ids() -> (TabId, TabId, TabId) {
        let mut tabs = Tabs::default();
        (tabs.open(()), tabs.open(()), tabs.open(()))
    }

    fn rect(left: f32, width: f32) -> Rect {
        Rect::from_min_size(Pos2::new(left, 0.0), Vec2::new(width, 36.0))
    }

    fn place(origin: Option<Pos2>, tabs: Vec<(TabId, Rect)>) -> BarPlace {
        BarPlace { rect: rect(0.0, 800.0), origin, tabs, viewport: egui::ViewportId::ROOT }
    }

    #[test]
    fn inside_the_bar_the_tab_reorders_by_the_middles() {
        let (a, b, c) = ids();
        let tabs = vec![(a, rect(100.0, 100.0)), (b, rect(200.0, 100.0)), (c, rect(300.0, 100.0))];
        let bars = HashMap::from([(Bar::Main, place(None, tabs))]);
        let at = |x, y| target(c, Bar::Main, Pos2::new(x, y), &bars);
        assert_eq!(at(120.0, 18.0), Target::Bar { bar: Bar::Main, before: Some(a) });
        assert_eq!(at(240.0, 18.0), Target::Bar { bar: Bar::Main, before: Some(b) });
        assert_eq!(at(260.0, 18.0), Target::Bar { bar: Bar::Main, before: None });
        assert_eq!(at(700.0, 18.0), Target::Bar { bar: Bar::Main, before: None });
        // A little below the bar still reorders: a shaky hand does not
        // tear the tab out.
        assert_eq!(at(120.0, 36.0 + REORDER_REACH - 1.0), Target::Bar { bar: Bar::Main, before: Some(a) });
        assert_eq!(at(120.0, 36.0 + REORDER_REACH + 1.0), Target::Out(None));
    }

    #[test]
    fn out_of_the_bar_it_lands_on_the_screen_or_in_another_bar() {
        let (a, b, c) = ids();
        let main = place(Some(Pos2::new(0.0, 0.0)), vec![(a, rect(100.0, 100.0)), (b, rect(200.0, 100.0))]);
        let window = place(Some(Pos2::new(1000.0, 500.0)), vec![(c, rect(0.0, 100.0))]);
        let bars = HashMap::from([(Bar::Main, main), (Bar::Window(7), window)]);
        // b over the window's bar, left of c's middle.
        let over = target(b, Bar::Main, Pos2::new(1010.0, 510.0), &bars);
        assert_eq!(over, Target::Bar { bar: Bar::Window(7), before: Some(c) });
        let right = target(b, Bar::Main, Pos2::new(1090.0, 510.0), &bars);
        assert_eq!(right, Target::Bar { bar: Bar::Window(7), before: None });
        let away = target(b, Bar::Main, Pos2::new(500.0, 400.0), &bars);
        assert_eq!(away, Target::Out(Some(Pos2::new(500.0, 400.0))));
        // And back from the window into the main bar, in screen points.
        let back = target(c, Bar::Window(7), Pos2::new(-850.0, -490.0), &bars);
        assert_eq!(back, Target::Bar { bar: Bar::Main, before: Some(b) });
    }

    #[test]
    fn without_window_places_only_the_own_bar_is_known() {
        let (a, b, _) = ids();
        let main = place(None, vec![(a, rect(100.0, 100.0))]);
        let window = place(None, vec![(b, rect(0.0, 100.0))]);
        let bars = HashMap::from([(Bar::Main, main), (Bar::Window(1), window)]);
        assert_eq!(target(a, Bar::Main, Pos2::new(10.0, 300.0), &bars), Target::Out(None));
    }

    #[test]
    fn a_drop_on_its_own_place_moves_nothing() {
        let (a, b, c) = ids();
        let order = [a, b, c];
        let here = |before| Target::Bar { bar: Bar::Main, before };
        assert!(!moves(b, Bar::Main, here(Some(c)), &order));
        assert!(!moves(c, Bar::Main, here(None), &order));
        assert!(moves(c, Bar::Main, here(Some(a)), &order));
        assert!(moves(a, Bar::Main, here(None), &order));
        assert!(moves(a, Bar::Main, Target::Out(None), &order));
    }

    #[test]
    fn the_marker_sits_left_of_the_next_tab_or_after_the_last() {
        let (a, b, _) = ids();
        let bar = place(None, vec![(a, rect(100.0, 100.0)), (b, rect(200.0, 120.0))]);
        assert_eq!(marker_x(&bar, Some(b)), 200.0);
        assert_eq!(marker_x(&bar, None), 320.0);
        assert_eq!(marker_x(&place(None, Vec::new()), None), 0.0);
    }
}
