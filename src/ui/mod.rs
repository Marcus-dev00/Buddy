//! Lightweight Direct2D UI primitives: `PanelId`, `Action`, `Painter`, `icons`, `TextField`, `ScrollView`.

pub mod icons;
pub mod painter;
pub mod widgets;

pub use painter::{Action, HitRegion, Painter, TextAlign};
pub use widgets::{ScrollView, TextField};

use crate::i18n::Strings;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelId {
    #[default]
    Home,
    Ai,
    Memory,
    Shelf,
    Notifications,
}

impl PanelId {
    pub const ALL: [PanelId; 5] = [
        PanelId::Home,
        PanelId::Ai,
        PanelId::Memory,
        PanelId::Shelf,
        PanelId::Notifications,
    ];

    pub fn label(self, s: &Strings) -> &'static str {
        match self {
            PanelId::Home => s.tab_home,
            PanelId::Ai => s.tab_ai,
            PanelId::Memory => s.tab_memory,
            PanelId::Shelf => s.tab_shelf,
            PanelId::Notifications => s.tab_notifications,
        }
    }
}
