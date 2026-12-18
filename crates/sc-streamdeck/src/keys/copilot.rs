//! The Co-pilot key: an on-device predictor that watches telemetry trends, says what matters most
//! right now, and can speak it. It only ever reads telemetry; it never sends a game action.

use std::collections::VecDeque;

use sc_telemetry_proto::v1::vehicle_annunciator::AnnunciatorState;
use sc_telemetry_proto::v1::{
    ActorCrewRole, ActorLocomotionState, Gauge, TelemetryStreamResponse,
    VehicleComponentDeploymentState,
};
use serde_json::Value as Json;

use crate::keys::narrator::{self, Narrator};
use crate::keys::quantum_travel::Phase;
use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::fit::{fit, Slot};
use crate::render::svg::{n, Anchor, Svg};
use crate::render::{art, Layer};
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

pub mod keys {
    pub const COLOR: &str = "cp_color";
    pub const CALLOUTS: &str = "cp_callouts";
    /// `voice` makes the key HAL's voice switch.
    pub const SHOW: &str = "cp_show";
}

/// A press held this long turns the page instead of asking for a briefing.
pub const HOLD_MS: u128 = 500;
/// Seconds of history a prediction is fitted to.
const WINDOW: f32 = 4.0;
/// Seconds between two fitted samples.
const SAMPLE_EVERY: f32 = 0.15;
const MIN_SAMPLES: usize = 10;
/// A fit explaining less of the movement than this predicts nothing.
const MIN_FIT: f32 = 0.7;

/// An advice stays up this long unless something more severe replaces it.
const SETTLE: f32 = 1.2;
/// Seconds of heart rate, one sample each, before an unusual one can be told apart.
const HEART_SAMPLES: u32 = 45;

/// A least-squares line through the last few seconds of one reading.
#[derive(Debug, Default)]
pub struct Trend {
    points: VecDeque<(f32, f32)>,
}

impl Trend {
    pub fn push(&mut self, at: f32, value: Option<f32>) {
        let Some(value) = value.filter(|value| value.is_finite()) else {
            self.points.clear();
            return;
        };
        if self
            .points
            .back()
            .is_some_and(|(last, _)| at - last < SAMPLE_EVERY)
        {
            return;
        }
        self.points.push_back((at, value));
        while self
            .points
            .front()
            .is_some_and(|(first, _)| at - first > WINDOW)
        {
            self.points.pop_front();
        }
    }

    /// Change per second, when the line explains the movement well enough.
    #[must_use]
    pub fn slope(&self) -> Option<f32> {
        if self.points.len() < MIN_SAMPLES {
            return None;
        }
        #[allow(clippy::cast_precision_loss)] // a few dozen points
        let count = self.points.len() as f32;
        let mean_t = self.points.iter().map(|(t, _)| t).sum::<f32>() / count;
        let mean_v = self.points.iter().map(|(_, v)| v).sum::<f32>() / count;
        let (mut tt, mut tv, mut vv) = (0.0, 0.0, 0.0);
        for (t, v) in &self.points {
            let (dt, dv) = (t - mean_t, v - mean_v);
            tt += dt * dt;
            tv += dt * dv;
            vv += dv * dv;
        }
        if tt <= f32::EPSILON || vv <= f32::EPSILON {
            return None;
        }
        ((tv * tv) / (tt * vv) >= MIN_FIT).then_some(tv / tt)
    }

    /// Seconds until the reading hits zero at its present rate.
    #[must_use]
    pub fn zero_in(&self) -> Option<f32> {
        let slope = self.slope().filter(|slope| *slope < -0.004)?;
        let (_, value) = self.points.back()?;
        Some((value / -slope).max(0.0))
    }
}

/// A running mean and spread, so "unusual" means unusual for this player in this session.
#[derive(Debug, Default)]
struct Baseline {
    count: u32,
    mean: f32,
    spread: f32,
    last: Option<f32>,
}

impl Baseline {
    /// Learns `value` once a second; returns whether it stands out from what was learnt before.
    fn observe(&mut self, at: f32, value: f32) -> bool {
        #[allow(clippy::cast_precision_loss)] // a session's seconds
        let deviation = (self.spread / self.count.max(1) as f32).sqrt().max(4.0);
        let unusual =
            self.count >= HEART_SAMPLES && value > self.mean + (3.0 * deviation).max(25.0);
        if !unusual && self.last.is_none_or(|last| at - last >= 1.0) {
            self.last = Some(at);
            self.count += 1;
            let delta = value - self.mean;
            #[allow(clippy::cast_precision_loss)] // as above
            let count = self.count as f32;
            self.mean += delta / count;
            self.spread += delta * (value - self.mean);
        }
        unusual
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    #[default]
    Calm,
    Info,
    Caution,
    Critical,
}

/// What an advice is about; the same topic counts as the same warning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Topic {
    #[default]
    Nominal,
    Missile,
    Terrain,
    Hull,
    Shields,
    Fuel,
    Boost,
    Quantum,
    Health,
    Oxygen,
    Air,
    Heart,
    Supplies,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Advice {
    pub topic: Topic,
    pub severity: Severity,
    pub headline: String,
    pub detail: String,
    pub spoken: String,
}

impl Advice {
    fn new(
        topic: Topic,
        severity: Severity,
        headline: &str,
        detail: impl Into<String>,
        spoken: impl Into<String>,
    ) -> Self {
        Self {
            topic,
            severity,
            headline: headline.to_owned(),
            detail: detail.into(),
            spoken: spoken.into(),
        }
    }
}

/// The readings one pass reasons over.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub flying: bool,
    pub on_foot: bool,
    pub shields: Option<f32>,
    /// False while the game itself takes the shields down: in NAV, in a jump, unpowered.
    pub shields_held: bool,
    pub hull: Option<f32>,
    pub fuel: Option<f32>,
    pub boost_critical: bool,
    pub radar: Option<f32>,
    pub vertical: f32,
    pub speed: f32,
    pub gear_down: bool,
    pub landed: bool,
    pub missile: bool,
    pub hit: bool,
    pub health: Option<f32>,
    pub oxygen: Option<f32>,
    pub hunger: Option<f32>,
    pub thirst: Option<f32>,
    pub heart: Option<f32>,
    pub breathable: Option<bool>,
}

fn ratio(gauge: Option<&Gauge>) -> Option<f32> {
    let gauge = gauge?;
    let ratio = if gauge.max > 0.0 {
        gauge.current / gauge.max
    } else {
        return None;
    };
    ratio.is_finite().then_some(ratio.clamp(0.0, 1.0))
}

impl Sample {
    #[must_use]
    pub fn of(frame: &TelemetryStreamResponse) -> Self {
        let mut sample = Sample::default();
        if let Some(actor) = &frame.actor {
            if let Some(state) = &actor.state {
                let seated = state.locomotion == ActorLocomotionState::Seated as i32;
                sample.flying = seated && state.crew_role != ActorCrewRole::Unspecified as i32;
                sample.on_foot = state.locomotion == ActorLocomotionState::OnFoot as i32
                    || state.locomotion == ActorLocomotionState::Eva as i32;
            }
            if let Some(vitals) = &actor.vitals {
                sample.health = ratio(vitals.health.as_ref());
                sample.oxygen = ratio(vitals.oxygen.as_ref());
                sample.hunger = ratio(vitals.hunger.as_ref());
                sample.thirst = ratio(vitals.thirst.as_ref());
                sample.heart = (vitals.heart_rate > 1.0).then_some(vitals.heart_rate);
            }
            sample.breathable = actor
                .environment
                .as_ref()
                .map(|environment| environment.breathable_atmosphere);
        }
        let Some(ship) = frame.vehicle.as_ref().and_then(|v| v.state.as_ref()) else {
            return sample;
        };
        sample.shields = ship.shields.as_ref().map(|shields| shields.level);
        sample.shields_held = narrator::shields_held(frame);
        sample.hull = ship.health;
        if let Some(lamps) = &ship.annunciators {
            let major = |lamp: i32| {
                lamp == AnnunciatorState::MajorFlashing as i32
                    || lamp == AnnunciatorState::MajorOn as i32
            };
            sample.missile = major(lamps.misl);
            sample.hit = major(lamps.hit);
        }
        if let Some(flight) = &ship.flight {
            if let Some(state) = &flight.state {
                sample.landed = state.is_landed;
                sample.gear_down =
                    state.gear == Some(VehicleComponentDeploymentState::Deployed as i32);
            }
            if let Some(panel) = &flight.instruments {
                sample.fuel = Some(panel.hydrogen_fuel);
                sample.speed = panel.speed;
                sample.vertical = panel.vertical_speed_indicator;
                // Only near a planet does the game send an altitude, so only there is terrain real.
                sample.radar = panel
                    .altitude
                    .filter(|altitude| altitude.is_finite() && altitude.abs() < 1_000_000.0)
                    .map(|_| panel.radar_altitude)
                    .filter(|height| height.is_finite() && *height > 0.0);
                sample.boost_critical = panel.boost.as_ref().is_some_and(|boost| boost.critical);
            }
        }
        sample
    }

    /// 0 calm to 100: how much trouble the player is in.
    #[must_use]
    pub fn threat(&self) -> u8 {
        let lost = |ratio: Option<f32>| ratio.map_or(0.0, |ratio| 1.0 - ratio.clamp(0.0, 1.0));
        let score = if self.flying {
            lost(self.shields.filter(|_| self.shields_held)) * 35.0
                + lost(self.hull) * 60.0
                + if self.missile { 45.0 } else { 0.0 }
                + if self.hit { 15.0 } else { 0.0 }
        } else {
            lost(self.health) * 90.0 + lost(self.oxygen) * 60.0
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped
        let score = score.clamp(0.0, 100.0).round() as u8;
        score
    }
}

fn percent(ratio: f32) -> String {
    format!("{:.0}%", ratio.clamp(0.0, 1.0) * 100.0)
}

fn spoken_percent(ratio: f32) -> String {
    format!("{:.0} percent", ratio.clamp(0.0, 1.0) * 100.0)
}

fn clock(seconds: f32) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // bounded by the callers
    let seconds = seconds.max(0.0).ceil() as u32;
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

#[derive(Debug, Default)]
pub struct Copilot {
    shields: Trend,
    hull: Trend,
    fuel: Trend,
    health: Trend,
    oxygen: Trend,
    heart: Baseline,
    advice: Advice,
    since: f32,
    threat: u8,
    narrator: Narrator,
    sample: Sample,
    quantum: Phase,
    flying: bool,
}

impl Copilot {
    /// One pass. `at` is seconds on any steady clock.
    pub fn observe(&mut self, frame: Option<&TelemetryStreamResponse>, travel: &Phase, at: f32) {
        let Some(frame) = frame else {
            let mut narrator = std::mem::take(&mut self.narrator);
            narrator.observe(None, &Sample::default(), None, at);
            *self = Self {
                narrator,
                ..Self::default()
            };
            return;
        };
        let sample = Sample::of(frame);
        if sample.flying != self.flying {
            // A new ship, or none: the old one's trends say nothing about it.
            self.shields = Trend::default();
            self.hull = Trend::default();
            self.fuel = Trend::default();
            self.flying = sample.flying;
            self.since = f32::MIN;
        }
        self.shields
            .push(at, sample.shields.filter(|_| sample.shields_held));
        self.hull.push(at, sample.hull);
        self.fuel.push(at, sample.fuel);
        self.health.push(at, sample.health);
        self.oxygen.push(at, sample.oxygen);
        let racing = sample
            .heart
            .is_some_and(|heart| self.heart.observe(at, heart));

        let next = if sample.flying {
            self.flying_advice(&sample, travel)
        } else {
            self.foot_advice(&sample, racing)
        };
        self.threat = sample.threat();
        self.narrator
            .observe(Some(frame), &sample, self.health.zero_in(), at);
        self.sample = sample;
        if self.quantum != *travel {
            self.quantum = travel.clone(); // clone: kept for the next briefing
        }
        let same = next.topic == self.advice.topic && next.severity == self.advice.severity;
        if same || next.severity > self.advice.severity || at - self.since >= SETTLE {
            if !same {
                self.since = at;
            }
            self.advice = next;
        }
    }

    /// The line to speak, once. See [`narrator`] for what is worth one.
    pub fn take_speech(&mut self) -> Option<String> {
        self.narrator.take()
    }

    #[must_use]
    pub fn advice(&self) -> &Advice {
        &self.advice
    }

    #[must_use]
    pub fn threat(&self) -> u8 {
        self.threat
    }

    fn flying_advice(&self, now: &Sample, travel: &Phase) -> Advice {
        use Severity::{Calm, Caution, Critical, Info};

        if now.missile {
            return Advice::new(
                Topic::Missile,
                Critical,
                "MISSILE",
                "INBOUND",
                "Missile inbound. Countermeasures.",
            );
        }
        if let Some(impact) = impact_in(now).filter(|impact| *impact < 7.0) {
            return Advice::new(
                Topic::Terrain,
                Critical,
                "PULL UP",
                format!("IMPACT {}", clock(impact)),
                "Terrain. Pull up.",
            );
        }
        if let Some(hull) = now.hull {
            if let Some(left) = self.hull.zero_in().filter(|left| *left < 25.0) {
                return Advice::new(
                    Topic::Hull,
                    Critical,
                    "HULL LOSS",
                    format!("IN {}", clock(left)),
                    format!("Hull failing. About {left:.0} seconds left at this rate."),
                );
            }
            if hull < 0.25 {
                return Advice::new(
                    Topic::Hull,
                    Critical,
                    "HULL LOW",
                    percent(hull),
                    format!("Hull critical. {}.", spoken_percent(hull)),
                );
            }
        }
        if let Some(shields) = now.shields.filter(|_| now.shields_held) {
            if shields <= 0.01 && now.hit {
                return Advice::new(
                    Topic::Shields,
                    Critical,
                    "SHIELDS",
                    "DOWN",
                    "Shields are down.",
                );
            }
            if let Some(left) = self
                .shields
                .zero_in()
                .filter(|left| shields > 0.01 && *left < 15.0)
            {
                return Advice::new(
                    Topic::Shields,
                    Critical,
                    "SHIELDS",
                    format!("DOWN IN {}", clock(left)),
                    format!("Shields will drop in {left:.0} seconds."),
                );
            }
            if shields < 0.3 {
                return Advice::new(Topic::Shields, Caution, "SHIELDS", percent(shields), "");
            }
        }
        if let Some(fuel) = now.fuel {
            if let Some(left) = self.fuel.zero_in().filter(|left| *left < 180.0) {
                return Advice::new(
                    Topic::Fuel,
                    Caution,
                    "FUEL",
                    format!("DRY IN {}", clock(left)),
                    "",
                );
            }
            if fuel < 0.12 {
                return Advice::new(Topic::Fuel, Caution, "FUEL LOW", percent(fuel), "");
            }
        }
        if now.boost_critical {
            return Advice::new(Topic::Boost, Caution, "BOOST", "EASE OFF", "");
        }
        match travel {
            Phase::Charged { destination, .. } => Advice::new(
                Topic::Quantum,
                Info,
                "JUMP READY",
                destination.as_deref().unwrap_or("PICK A MARKER"),
                "",
            ),
            Phase::InFlight(flight) => Advice::new(
                Topic::Quantum,
                Info,
                "IN TRANSIT",
                flight.eta.map_or_else(
                    || "QUANTUM".to_owned(),
                    #[allow(clippy::cast_precision_loss)] // seconds of a trip
                    |eta| format!("ETA {}", clock(eta as f32)),
                ),
                "",
            ),
            Phase::Arriving { .. } => Advice::new(Topic::Quantum, Info, "ARRIVING", "STAND BY", ""),
            _ if now.landed => Advice::new(Topic::Nominal, Calm, "LANDED", "ALL GOOD", ""),
            _ => Advice::new(Topic::Nominal, Calm, "ALL GOOD", "SYSTEMS OK", ""),
        }
    }

    fn foot_advice(&self, now: &Sample, racing: bool) -> Advice {
        use Severity::{Calm, Caution, Critical};

        if let Some(health) = now.health {
            if let Some(left) = self.health.zero_in().filter(|left| *left < 45.0) {
                return Advice::new(
                    Topic::Health,
                    Critical,
                    "BLEEDING",
                    format!("{} LEFT", clock(left)),
                    format!("You are losing health. About {left:.0} seconds left."),
                );
            }
            if health < 0.25 {
                return Advice::new(
                    Topic::Health,
                    Critical,
                    "MEDPEN",
                    format!("HP {}", percent(health)),
                    format!("Health at {}. Heal now.", spoken_percent(health)),
                );
            }
        }
        if let Some(oxygen) = now.oxygen {
            if let Some(left) = self.oxygen.zero_in().filter(|left| *left < 45.0) {
                return Advice::new(
                    Topic::Oxygen,
                    Critical,
                    "OXYGEN",
                    format!("{} LEFT", clock(left)),
                    format!("Oxygen running out. About {left:.0} seconds."),
                );
            }
            if oxygen < 0.3 {
                return Advice::new(
                    Topic::Oxygen,
                    Critical,
                    "OXYGEN",
                    percent(oxygen),
                    format!("Oxygen at {}.", spoken_percent(oxygen)),
                );
            }
        }
        if racing {
            return Advice::new(Topic::Heart, Caution, "HEART RATE", "SLOW DOWN", "");
        }
        if let Some((name, level)) = [("THIRSTY", now.thirst), ("HUNGRY", now.hunger)]
            .into_iter()
            .filter_map(|(name, level)| level.map(|level| (name, level)))
            .find(|(_, level)| *level < 0.2)
        {
            return Advice::new(Topic::Supplies, Caution, name, percent(level), "");
        }
        if now.on_foot && now.breathable == Some(false) {
            return Advice::new(Topic::Air, Caution, "NO AIR", "HELMET ON", "");
        }
        Advice::new(Topic::Nominal, Calm, "VITALS OK", "ALL GOOD", "")
    }

    /// What a press says: the state of things in one or two sentences.
    #[must_use]
    pub fn briefing(&self) -> String {
        let now = &self.sample;
        let mut parts: Vec<String> = Vec::new();
        if !self.advice.spoken.is_empty() {
            parts.push(self.advice.spoken.clone()); // clone: the advice stays on the key
        }
        let mut full: Vec<&str> = Vec::new();
        let mut short: Vec<String> = Vec::new();
        let mut reading = |name: &'static str, value: Option<f32>| match value {
            Some(value) if value >= 0.95 => full.push(name),
            Some(value) => short.push(format!("{name} at {}", spoken_percent(value))),
            None => {}
        };
        if now.flying {
            reading("shields", now.shields.filter(|_| now.shields_held));
            reading("hull", now.hull);
            reading("fuel", now.fuel);
        } else {
            reading("health", now.health);
            reading("oxygen", now.oxygen);
        }
        if short.is_empty() && !full.is_empty() && self.advice.severity == Severity::Calm {
            parts.push(format!("You're in good shape. {} full.", listed(&full)));
        } else {
            if !short.is_empty() {
                parts.push(format!("{}.", listed(&short)));
            }
            if !full.is_empty() {
                parts.push(format!("{} full.", listed(&full)));
            }
        }
        if now.flying {
            if now.shields.is_some() && !now.shields_held {
                parts.push("Shields are off right now.".to_owned());
            }
            if let Phase::InFlight(flight) = &self.quantum {
                if let Some(eta) = flight.eta {
                    parts.push(format!("We arrive in {eta} seconds."));
                }
            }
        } else {
            match now.breathable {
                Some(true) => parts.push("The air's breathable.".to_owned()),
                Some(false) => parts.push("The air's not breathable.".to_owned()),
                None => {}
            }
        }
        if parts.is_empty() {
            return "I can't see the game yet.".to_owned();
        }
        parts.join(" ")
    }
}

/// `a, b and c`, with a capital.
fn listed(items: &[impl AsRef<str>]) -> String {
    let mut line = String::new();
    for (k, item) in items.iter().enumerate() {
        if k > 0 {
            line.push_str(if k + 1 == items.len() { " and " } else { ", " });
        }
        line.push_str(item.as_ref());
    }
    narrator::capital(&line)
}

/// Seconds until the ground, when the ship is falling at it and is not simply landing.
pub(crate) fn impact_in(now: &Sample) -> Option<f32> {
    let height = now.radar?;
    if now.landed || now.vertical > -8.0 || (now.gear_down && now.speed < 60.0) {
        return None;
    }
    Some(height / -now.vertical)
}

/// Whether the key is HAL's voice switch rather than HAL.
#[must_use]
pub fn is_voice_switch(settings: &Json) -> bool {
    style::text(settings, keys::SHOW) == Some("voice")
}

#[must_use]
pub fn callouts(settings: &Json) -> bool {
    style::flag(settings, keys::CALLOUTS, true)
}

/// The key's own colour while all is well.
#[must_use]
pub fn colour_of(settings: &Json) -> Rgb {
    style::color(settings, keys::COLOR, Shade::Role(Role::Accent))
}

fn colour(theme: &Theme, severity: Severity, accent: Rgb) -> Rgb {
    match severity {
        Severity::Calm => accent,
        Severity::Info => theme.get(Role::Mode),
        Severity::Caution => theme.get(Role::Caution),
        Severity::Critical => theme.get(Role::Danger),
    }
}

/// What the voice is doing: the switch shows it, and the bars rise with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speaking {
    pub on: bool,
    pub now: bool,
}

/// The voice switch: green while HAL may speak, red while it may not.
fn switch_drawing(on: bool, face: &Face) -> Svg {
    let theme = Theme::current();
    let ink = theme.get(if on { Role::Ready } else { Role::Danger });
    let mut svg = Svg::new();
    svg.face(face, face.color);
    svg.border(5.0, ink, 0.9);
    let text = |svg: &mut Svg, baseline: f32, slot: Slot, color: Rgb, content: &str| {
        let fitted = fit(content, slot);
        svg.text(
            72.0,
            baseline,
            fitted.size,
            color,
            Anchor::Middle,
            &fitted.text,
            None,
        );
    };
    let label = theme.get(Role::Label);
    text(
        &mut svg,
        36.0,
        Slot::new(112.0, 20.0, 11.0),
        label,
        "HAL VOICE",
    );
    svg.raw(&format!(
        r#"<path d="M52 64h10l14-12v44l-14-12h-10z" fill="{ink}"/>"#
    ));
    svg.raw(&if on {
        format!(
            r#"<path d="M83 64q8 10 0 20M91 57q14 17 0 34" fill="none" stroke="{ink}" stroke-width="4" stroke-linecap="round"/>"#
        )
    } else {
        format!(
            r#"<path d="M84 66l15 16M99 66l-15 16" fill="none" stroke="{ink}" stroke-width="4.5" stroke-linecap="round"/>"#
        )
    });
    let word = if on { "ON" } else { "OFF" };
    text(&mut svg, 127.0, Slot::new(112.0, 29.0, 14.0), ink, word);
    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    copilot: &Copilot,
    speaking: Speaking,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let accent = colour_of(&key.settings);
    let switch = is_voice_switch(&key.settings);
    let talking = speaking.now;
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    // The switch is the plugin's own, so it works and reads the same without the game.
    let veil = ctx.veil().filter(|_| !switch);
    let step = if veil.is_some() { 0 } else { ctx.tick / 2 % 24 };
    let advice = copilot.advice();
    let digest = if switch {
        format!("hal-voice{}\u{1f}{}", speaking.on, face.digest())
    } else {
        format!(
            "copilot{advice:?}{}\u{1f}{step}{talking}{accent}\u{1f}{}{}",
            copilot.threat(),
            face.digest(),
            crate::render::stale::Veil::digest(veil)
        )
    };
    if already_showing(&digest) {
        return None;
    }
    let svg = if switch {
        switch_drawing(speaking.on, &face)
    } else {
        drawing(advice, copilot.threat(), accent, &face, step, talking)
    };
    let background = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    let image = svg.finish().png_image_veiled(&layers, veil).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

fn drawing(advice: &Advice, threat: u8, accent: Rgb, face: &Face, step: u64, talking: bool) -> Svg {
    let theme = Theme::current();
    let ink = colour(&theme, advice.severity, accent);
    let mut svg = Svg::new();
    svg.face(face, face.color);
    svg.define(
        r#"<filter id="cp-glow" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="4"/></filter>"#,
    );
    #[allow(clippy::cast_precision_loss)] // below 24
    let phase = step as f32 / 24.0;
    let critical = advice.severity == Severity::Critical;

    // The threat ring: its length is the threat, and a light runs round it.
    let threat = f32::from(threat) / 100.0;
    svg.border(5.0, theme.get(Role::Track), 1.0);
    if threat > 0.02 {
        let danger = theme.get(Role::Danger);
        let ring = accent.mix(danger, (threat * 1.4).min(1.0));
        svg.ring_from_top(5.0, ring, 0.7, 0.0, threat, Some("cp-glow"));
        svg.ring_from_top(5.0, ring, 1.0, 0.0, threat, None);
    }
    let blink = if critical && step % 6 >= 3 { 0.35 } else { 1.0 };
    svg.ring_from_top(5.0, ink, 0.9 * blink, phase, 0.08, None);

    let text = |svg: &mut Svg, baseline: f32, slot: Slot, color: Rgb, content: &str| {
        let fitted = fit(content, slot);
        svg.text(
            72.0,
            baseline,
            fitted.size,
            color,
            Anchor::Middle,
            &fitted.text,
            None,
        );
    };
    text(
        &mut svg,
        36.0,
        Slot::new(100.0, 17.0, 10.0),
        theme.get(Role::Label),
        "HAL",
    );
    svg.raw(&format!(r#"<g opacity="{blink}">"#));
    text(
        &mut svg,
        74.0,
        Slot::new(114.0, 36.0, 14.0),
        ink,
        &advice.headline,
    );
    svg.raw("</g>");
    text(
        &mut svg,
        97.0,
        Slot::new(112.0, 20.0, 11.0),
        theme.get(Role::Value),
        &advice.detail,
    );

    // The voice bars: a slow breath, tall while it speaks.
    let reach = if talking { 11.0 } else { 3.5 };
    for bar in 0..11_u8 {
        let lean = f32::from(bar);
        let wave = ((phase * std::f32::consts::TAU * 2.0 + lean * 1.1).sin()
            * (lean * 0.8 + 0.6).cos())
        .abs();
        let half = 1.5 + reach * wave;
        svg.raw(&format!(
            r#"<rect x="{}" y="{}" width="4" height="{}" rx="2" fill="{ink}" opacity="0.85"/>"#,
            n(39.0 + lean * 6.2),
            n(115.0 - half),
            n(half * 2.0)
        ));
    }
    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        ActorFrame, ActorState, ActorVitals, VehicleAnnunciator, VehicleFlight,
        VehicleFlightInstruments, VehicleFrame, VehicleShields, VehicleState,
    };

    fn ship(shields: f32) -> VehicleState {
        VehicleState {
            shields: Some(VehicleShields {
                level: shields,
                ..VehicleShields::default()
            }),
            health: Some(1.0),
            flight: Some(VehicleFlight {
                instruments: Some(VehicleFlightInstruments {
                    hydrogen_fuel: 0.9,
                    ..VehicleFlightInstruments::default()
                }),
                ..VehicleFlight::default()
            }),
            ..VehicleState::default()
        }
    }

    fn flying(state: VehicleState) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            actor: Some(ActorFrame {
                state: Some(ActorState {
                    locomotion: ActorLocomotionState::Seated as i32,
                    crew_role: ActorCrewRole::Pilot as i32,
                    ..ActorState::default()
                }),
                ..ActorFrame::default()
            }),
            vehicle: Some(VehicleFrame { state: Some(state) }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn walking(health: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            actor: Some(ActorFrame {
                state: Some(ActorState {
                    locomotion: ActorLocomotionState::OnFoot as i32,
                    ..ActorState::default()
                }),
                vitals: Some(ActorVitals {
                    health: Some(Gauge {
                        current: health,
                        max: 100.0,
                    }),
                    heart_rate: 80.0,
                    ..ActorVitals::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    /// Runs `seconds` of frames at the render rate, starting at `from`.
    fn run(
        copilot: &mut Copilot,
        from: f32,
        seconds: f32,
        frame: impl Fn(f32) -> TelemetryStreamResponse,
    ) {
        let mut t = 0.0;
        while t < seconds {
            copilot.observe(Some(&frame(t)), &Phase::Off, from + t);
            t += 0.075;
        }
    }

    #[test]
    fn steady_readings_are_all_good_and_silent() {
        let mut copilot = Copilot::default();
        run(&mut copilot, 0.0, 10.0, |_| flying(ship(1.0)));
        assert_eq!(copilot.advice().topic, Topic::Nominal);
        assert_eq!(copilot.take_speech(), None);
        assert_eq!(copilot.threat(), 0);
    }

    #[test]
    fn falling_shields_show_before_they_are_gone() {
        let mut copilot = Copilot::default();
        // Ten percent a second: after four seconds, six are left.
        run(&mut copilot, 0.0, 4.0, |t| flying(ship(1.0 - 0.1 * t)));
        assert_eq!(copilot.advice().topic, Topic::Shields);
        assert_eq!(copilot.advice().severity, Severity::Critical);
        let left = copilot.shields.zero_in().expect("a prediction");
        assert!((left - 6.0).abs() < 0.5, "{left}");
        assert_eq!(copilot.take_speech(), None, "a drain is not a hit");
    }

    #[test]
    fn shields_the_game_takes_down_are_no_trouble() {
        use sc_telemetry_proto::v1::{VehicleMasterMode, VehicleMasterModeState};
        let mut copilot = Copilot::default();
        run(&mut copilot, 0.0, 6.0, |t| {
            let mut state = ship((1.0 - 0.3 * t).max(0.0));
            state.master_mode = Some(VehicleMasterModeState {
                mode: VehicleMasterMode::Navigation as i32,
                spooled: true,
            });
            flying(state)
        });
        assert_eq!(copilot.advice().topic, Topic::Nominal);
        assert_eq!(copilot.threat(), 0);
        assert!(copilot.briefing().contains("Shields are off right now."));
    }

    #[test]
    fn a_jittering_reading_predicts_nothing() {
        let mut trend = Trend::default();
        for k in 0_u8..40 {
            let t = f32::from(k) * 0.16;
            trend.push(t, Some(if k % 2 == 0 { 0.9 } else { 0.5 }));
        }
        assert_eq!(trend.zero_in(), None);
    }

    #[test]
    fn a_missile_outranks_everything() {
        let mut state = ship(0.0);
        state.health = Some(0.1);
        state.annunciators = Some(VehicleAnnunciator {
            misl: AnnunciatorState::MajorFlashing as i32,
            ..VehicleAnnunciator::default()
        });
        let mut copilot = Copilot::default();
        copilot.observe(Some(&flying(state)), &Phase::Off, 0.0);
        assert_eq!(copilot.advice().topic, Topic::Missile);
        assert_eq!(copilot.threat(), 100);
    }

    #[test]
    fn diving_at_the_ground_warns_but_space_and_landing_do_not() {
        let diving = |altitude: Option<f32>, gear: bool, speed: f32| {
            let mut state = ship(1.0);
            let flight = state.flight.as_mut().expect("a flight");
            flight.state = Some(sc_telemetry_proto::v1::VehicleFlightState {
                gear: gear.then_some(VehicleComponentDeploymentState::Deployed as i32),
                ..Default::default()
            });
            let panel = flight.instruments.as_mut().expect("instruments");
            panel.altitude = altitude;
            panel.radar_altitude = 200.0;
            panel.vertical_speed_indicator = -50.0;
            panel.speed = speed;
            let mut copilot = Copilot::default();
            copilot.observe(Some(&flying(state)), &Phase::Off, 0.0);
            copilot.advice().topic
        };
        assert_eq!(diving(Some(900.0), false, 120.0), Topic::Terrain);
        assert_eq!(diving(None, false, 120.0), Topic::Nominal, "in space");
        assert_eq!(diving(Some(900.0), true, 50.0), Topic::Nominal, "landing");
    }

    #[test]
    fn bleeding_on_foot_gets_a_countdown() {
        let mut copilot = Copilot::default();
        run(&mut copilot, 0.0, 4.0, |t| walking(100.0 - 4.0 * t));
        assert_eq!(copilot.advice().topic, Topic::Health);
        assert!(copilot.advice().detail.ends_with("LEFT"));
    }

    #[test]
    fn a_heart_rate_stands_out_only_against_what_was_learnt() {
        let mut heart = Baseline::default();
        assert!(!heart.observe(0.0, 170.0), "nothing learnt yet");
        let mut heart = Baseline::default();
        for second in 0_u8..60 {
            assert!(!heart.observe(f32::from(second), 80.0 + f32::from(second % 5)));
        }
        assert!(!heart.observe(61.0, 95.0));
        assert!(heart.observe(62.0, 150.0));
    }

    #[test]
    fn a_briefing_reads_the_readings_out() {
        let mut copilot = Copilot::default();
        run(&mut copilot, 0.0, 2.0, |_| flying(ship(1.0)));
        assert_eq!(
            copilot.briefing(),
            "Fuel at 90 percent. Shields and hull full."
        );
        assert_eq!(Copilot::default().briefing(), "I can't see the game yet.");
    }

    #[test]
    fn the_voice_switch_draws_both_ways() {
        for on in [true, false] {
            switch_drawing(on, &Face::plain())
                .finish()
                .rasterise(None)
                .expect("renders");
        }
        assert!(is_voice_switch(&serde_json::json!({"cp_show": "voice"})));
        assert!(!is_voice_switch(&serde_json::json!({})));
    }

    #[test]
    fn every_severity_draws_valid_svg() {
        for severity in [
            Severity::Calm,
            Severity::Info,
            Severity::Caution,
            Severity::Critical,
        ] {
            let advice = Advice::new(Topic::Hull, severity, "A<B", "x & y", "");
            let svg = drawing(&advice, 60, Rgb(0xa4, 0x5c, 0xff), &Face::plain(), 4, true);
            svg.finish().rasterise(None).expect("renders");
        }
    }
}
