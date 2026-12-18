//! The purple overlay every key sits on: a soft glass panel with a lit rim, one look per profile.

use std::cell::Cell;
use std::sync::OnceLock;

use serde_json::Value;
use tiny_skia::Pixmap;

use super::svg::Svg;
use super::{draw_over, KEY_SIZE};
use crate::profiles::SD_PROFILE;

/// The profile whose keys wear the head-up look.
pub const HUD_PROFILE: &str = "Skynet";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    /// A plain glass panel.
    #[default]
    Glass,
    /// Corner brackets over a faint hexagon field.
    Hud,
}

thread_local! {
    static CURRENT: Cell<Backdrop> = const { Cell::new(Backdrop::Glass) };
}

impl Backdrop {
    /// The look of the profile a key was placed by.
    #[must_use]
    pub fn of(settings: &Value) -> Self {
        match settings.get(SD_PROFILE).and_then(Value::as_str) {
            Some(HUD_PROFILE) => Backdrop::Hud,
            _ => Backdrop::Glass,
        }
    }

    /// Draws on this thread use this look until the next call.
    pub fn select(self) {
        CURRENT.with(|current| current.set(self));
    }

    #[must_use]
    pub fn current() -> Self {
        CURRENT.with(Cell::get)
    }

    /// Draws both panels now, so the first key does not wait for them.
    pub fn warm() {
        for look in [Backdrop::Glass, Backdrop::Hud] {
            let _ = look.pixmap();
        }
    }

    /// The finished panel, drawn once.
    #[must_use]
    pub fn pixmap(self) -> Option<&'static Pixmap> {
        static GLASS: OnceLock<Option<Pixmap>> = OnceLock::new();
        static HUD: OnceLock<Option<Pixmap>> = OnceLock::new();
        let slot = match self {
            Backdrop::Glass => &GLASS,
            Backdrop::Hud => &HUD,
        };
        slot.get_or_init(|| {
            let mut pixmap = Pixmap::new(KEY_SIZE, KEY_SIZE)?;
            draw_over(&mut pixmap, &self.drawing().finish()).ok()?;
            Some(pixmap)
        })
        .as_ref()
    }

    fn drawing(self) -> Svg {
        let mut svg = Svg::new();
        svg.define(
            r##"<linearGradient id="bd-glass" x1="0" y1="0" x2="0.35" y2="1"><stop offset="0" stop-color="#3b1672"/><stop offset="0.5" stop-color="#1d0a3b"/><stop offset="1" stop-color="#0d0420"/></linearGradient><radialGradient id="bd-bloom" cx="0.5" cy="1.05" r="0.75"><stop offset="0" stop-color="#9147ff" stop-opacity="0.42"/><stop offset="1" stop-color="#9147ff" stop-opacity="0"/></radialGradient><filter id="bd-blur" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="3.5"/></filter>"##,
        );
        svg.raw(
            r##"<rect width="144" height="144" fill="#07020f"/><rect x="4" y="4" width="136" height="136" rx="22" fill="url(#bd-glass)"/><rect x="4" y="4" width="136" height="136" rx="22" fill="url(#bd-bloom)"/>"##,
        );
        match self {
            Backdrop::Glass => svg.raw(
                r##"<rect x="5" y="5" width="134" height="134" rx="21" fill="none" stroke="#9147ff" stroke-width="4" opacity="0.55" filter="url(#bd-blur)"/><rect x="5" y="5" width="134" height="134" rx="21" fill="none" stroke="#9147ff" stroke-width="1.8" opacity="0.85"/>"##,
            ),
            Backdrop::Hud => {
                svg.raw(r##"<g fill="none" stroke="#b98cff" stroke-width="0.9" opacity="0.16">"##);
                svg.raw(&hexagons());
                svg.raw("</g>");
                let corners = "M6 34V22A16 16 0 0 1 22 6H34M110 6H122A16 16 0 0 1 138 22V34M138 110V122A16 16 0 0 1 122 138H110M34 138H22A16 16 0 0 1 6 122V110";
                svg.raw(&format!(
                    r##"<path d="{corners}" fill="none" stroke="#b15cff" stroke-width="7" opacity="0.75" filter="url(#bd-blur)"/><path d="{corners}" fill="none" stroke="#c79bff" stroke-width="3" stroke-linecap="round"/><path d="M44 5H100M44 139H100M5 44V100M139 44V100" stroke="#9147ff" stroke-width="1.2" opacity="0.45"/>"##
                ));
            }
        }
        svg
    }
}

fn hexagons() -> String {
    let mut path = String::from(r#"<path d=""#);
    let (wide, tall) = (12.0_f32, 20.8_f32);
    for column in 0_u8..9 {
        for row in 0_u8..8 {
            let x = f32::from(column) * wide * 1.5;
            let y = f32::from(row) * tall + if column % 2 == 1 { tall / 2.0 } else { 0.0 };
            path.push_str(&format!(
                "M{:.1} {:.1}L{:.1} {:.1}L{:.1} {:.1}L{:.1} {:.1}",
                x - wide / 2.0,
                y - tall / 2.0,
                x + wide / 2.0,
                y - tall / 2.0,
                x + wide,
                y,
                x + wide / 2.0,
                y + tall / 2.0,
            ));
        }
    }
    path.push_str(r#""/>"#);
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_looks_draw_and_differ() {
        let glass = Backdrop::Glass.pixmap().expect("glass draws");
        let hud = Backdrop::Hud.pixmap().expect("hud draws");
        assert_ne!(glass.data(), hud.data());
        assert!(glass.pixels().iter().all(|pixel| pixel.alpha() == 255));
    }

    #[test]
    fn only_skynet_wears_the_head_up_look() {
        let on = |profile: &str| Backdrop::of(&serde_json::json!({ "sd_profile": profile }));
        assert_eq!(on("Skynet"), Backdrop::Hud);
        assert_eq!(on("Mark III"), Backdrop::Glass);
        assert_eq!(Backdrop::of(&Value::Null), Backdrop::Glass);
        assert!(crate::profiles::DECK_PROFILES
            .iter()
            .any(|profile| profile.name == HUD_PROFILE));
    }
}
