//! The sound keys: which bundled sound each plays and the picture its key wears.

use std::path::Path;

use anyhow::{bail, Context as _, Result};
use resvg::usvg;

const SIZE: u32 = 144;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Clap,
    Boom,
}

impl Sound {
    pub fn parse(name: &str) -> Result<Self> {
        Ok(match name {
            "clap" => Sound::Clap,
            "boom" => Sound::Boom,
            _ => bail!("`{name}` is not a sound this plugin bundles; use `clap` or `boom`"),
        })
    }

    /// The file under the plugin's `sounds` folder.
    #[must_use]
    pub fn file(self) -> &'static str {
        match self {
            Sound::Clap => "Applause.mp3",
            Sound::Boom => "Vine Boom.mp3",
        }
    }

    /// The Soundboard's own press behaviour: applause can be stopped, a boom only starts over.
    #[must_use]
    pub fn action_type(self) -> u32 {
        match self {
            Sound::Clap => 1,
            Sound::Boom => 0,
        }
    }

    #[must_use]
    pub fn image(self) -> String {
        match self {
            Sound::Clap => "Images/sound-clap.png".to_owned(),
            Sound::Boom => "Images/sound-boom.png".to_owned(),
        }
    }

    fn picture(self) -> String {
        match self {
            Sound::Clap => clap(),
            Sound::Boom => boom(),
        }
    }
}

const PANEL: &str = r##"<defs><linearGradient id="g" x1="0" y1="0" x2="0.35" y2="1"><stop offset="0" stop-color="#3b1672"/><stop offset="0.5" stop-color="#1d0a3b"/><stop offset="1" stop-color="#0d0420"/></linearGradient><radialGradient id="b" cx="0.5" cy="0.5" r="0.62"><stop offset="0" stop-color="#a45cff" stop-opacity="0.55"/><stop offset="1" stop-color="#9147ff" stop-opacity="0"/></radialGradient><filter id="blur" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="3.5"/></filter></defs><rect width="144" height="144" fill="#07020f"/><rect x="4" y="4" width="136" height="136" rx="22" fill="url(#g)"/><rect x="4" y="4" width="136" height="136" rx="22" fill="url(#b)"/><rect x="5" y="5" width="134" height="134" rx="21" fill="none" stroke="#9147ff" stroke-width="4" opacity="0.55" filter="url(#blur)"/><rect x="5" y="5" width="134" height="134" rx="21" fill="none" stroke="#9147ff" stroke-width="1.8" opacity="0.85"/>"##;

/// A star of `points` spikes between two radii, centred on the key.
fn burst(points: u8, outer: f32, inner: f32, lean: f32) -> String {
    let steps = u16::from(points) * 2;
    (0..steps)
        .map(|step| {
            let angle = std::f32::consts::TAU * f32::from(step) / f32::from(steps) + lean;
            let reach = match step % 4 {
                0 => outer,
                2 => outer * 0.86,
                _ => inner,
            };
            format!(
                "{}{:.1} {:.1}",
                if step == 0 { "M" } else { "L" },
                72.0 + reach * 1.08 * angle.sin(),
                72.0 - reach * angle.cos()
            )
        })
        .collect::<String>()
        + "Z"
}

fn boom() -> String {
    let outer = burst(11, 62.0, 41.0, 0.12);
    let inner = burst(11, 49.0, 35.0, 0.26);
    // The word is drawn, so the picture needs no font: B, O, O, M in slanted blocks.
    let word = "M0 0H15Q22 0 22 7Q22 11 18 13Q23 15 23 20Q23 28 15 28H0ZM8 6V11H13Q15 11 15 8.500Q15 6 13 6ZM8 17V22H13Q16 22 16 19.500Q16 17 13 17ZM37 -1Q49 -1 49 14Q49 29 37 29Q25 29 25 14Q25 -1 37 -1ZM37 7Q33 7 33 14Q33 21 37 21Q41 21 41 14Q41 7 37 7ZM63 -1Q75 -1 75 14Q75 29 63 29Q51 29 51 14Q51 -1 63 -1ZM63 7Q59 7 59 14Q59 21 63 21Q67 21 67 14Q67 7 63 7ZM78 0H87L92 12L97 0H106V28H98V14L94 23H90L86 14V28H78Z";
    format!(
        r##"<path d="{outer}" fill="#9147ff" opacity="0.8" filter="url(#blur)"/><path d="{outer}" fill="#7a2bff" stroke="#d9b8ff" stroke-width="2.5" stroke-linejoin="round"/><path d="{inner}" fill="#ff5ce1"/><g transform="translate(25 64) rotate(-9) skewX(-8) scale(0.9 1.1)"><path d="{word}" fill="#12041f" stroke="#12041f" stroke-width="8" stroke-linejoin="round" fill-rule="evenodd"/><path d="{word}" fill="#ffffff" fill-rule="evenodd"/></g>"##
    )
}

fn clap() -> String {
    let hand = r##"<path d="M-13 40V8Q-13 2 -8.500 2V-24Q-8.500 -29 -4.500 -29Q-0.500 -29 -0.500 -24V-32Q-0.500 -37 3.500 -37Q7.500 -37 7.500 -32V-27Q7.500 -32 11.500 -32Q15.500 -32 15.500 -27V-18Q15.500 -23 19.500 -23Q23 -23 23 -18V12Q23 26 13 32V40Z" stroke-linejoin="round"/>"##;
    let sparks: String = [
        (-52.0, 30.0),
        (-27.0, 34.0),
        (0.0, 36.0),
        (27.0, 34.0),
        (52.0, 30.0),
    ]
    .iter()
    .map(|(turn, reach): &(f32, f32)| {
        format!(
            r##"<path d="M0 {:.1}V{:.1}" transform="rotate({turn})"/>"##,
            -reach - 12.0,
            -reach - 25.0
        )
    })
    .collect();
    format!(
        r##"<g transform="translate(72 82)" fill="none" stroke="#ff8af0" stroke-width="5" stroke-linecap="round">{sparks}</g><g transform="translate(56 88) rotate(17) scale(1.02)" fill="#6d2bd6" stroke="#d9b8ff" stroke-width="3">{hand}</g><g transform="translate(90 90) scale(-1.02 1.02) rotate(17)" fill="#b98cff" stroke="#f6efff" stroke-width="3">{hand}</g>"##
    )
}

pub fn render(_root: &Path, sound: Sound) -> Result<Vec<u8>> {
    let text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}" viewBox="0 0 {SIZE} {SIZE}">{PANEL}{}</svg>"#,
        sound.picture()
    );
    let tree =
        usvg::Tree::from_str(&text, &usvg::Options::default()).context("drawing a sound key")?;
    let mut tile = tiny_skia::Pixmap::new(SIZE, SIZE).context("allocating a sound key")?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut tile.as_mut());
    tile.encode_png().context("encoding a sound key")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sound_keys_draw_and_differ() {
        let draw = |sound| render(&crate::root(), sound).expect("draws");
        assert_ne!(draw(Sound::Clap), draw(Sound::Boom));
        assert!(Sound::parse("quack").is_err());
    }
}
