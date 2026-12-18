//! What HAL says aloud, and when: only things that just happened to the player, in plain words.
//!
//! Silence is the rule. The game itself announces quantum travel, modes and landing, and it takes the
//! shields down for NAV and for a jump, so a shield reading alone is never news. Shield lines need a
//! hit: a sudden drop on a face, while the ship holds its shields up, with the ship's own HIT lamp lit.

use sc_telemetry_proto::v1::vehicle_annunciator::AnnunciatorState;
use sc_telemetry_proto::v1::{
    ActorLocomotionState, GameState, QuantumTravelState, TelemetryStreamResponse, VehicleMasterMode,
};

use crate::keys::copilot::{impact_in, Sample};

/// Seconds after a ship, a seat, a spawn or a connection changes before anything is news.
const SETTLE: f32 = 4.0;
/// Seconds after a mode change or a jump while the game itself still moves the shields.
const SHIELDS_SETTLE: f32 = 3.0;
/// A drop is measured against this many seconds ago, so a slow drain never adds up to one.
const LOOK_BACK: f32 = 0.5;
/// The HIT lamp counts for this long after it goes out.
const LAMP_HOLD: f32 = 1.0;
/// A fight is over after this long without a hit.
const FIGHT_OVER: f32 = 12.0;
/// The least time between two lines, except for the urgent ones.
const GAP: f32 = 6.0;
/// The same, for a warning. One that comes sooner waits this long at most, then it is old news.
const WARN_GAP: f32 = 3.5;
/// The least time between two lines about the side under fire.
const SIDE_GAP: f32 = 12.0;
const FACE_DROP: f32 = 0.015;
/// Without a HIT lamp to confirm it, a drop has to be plain.
const FACE_DROP_UNCONFIRMED: f32 = 0.05;
const HULL_DROP: f32 = 0.005;
const HEALTH_DROP: f32 = 0.04;
/// Seconds on foot before the air is worth a word, so a seat change inside the ship is not.
const AIR_SETTLE: f32 = 2.0;
/// The same air is not mentioned again within this many seconds.
const AIR_AGAIN: f32 = 240.0;

/// Whether the game is holding the ship's shields up, so that a low level means trouble.
#[must_use]
pub fn shields_held(frame: &TelemetryStreamResponse) -> bool {
    Ship::of(frame).is_some_and(|ship| ship.holding)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Priority {
    Chat,
    Warn,
    Urgent,
}

/// What the game says about the ship's shields besides their level.
#[derive(Clone, Debug, Default, PartialEq)]
struct Ship {
    name: String,
    /// The game is holding the shields up: not in NAV, not jumping, and powered.
    holding: bool,
    faces: Vec<f32>,
    hull: Option<f32>,
    /// `None` when the ship has no warning panel.
    hit: Option<bool>,
    missile: bool,
    travelling: bool,
}

fn lit(lamp: i32) -> bool {
    matches!(
        AnnunciatorState::try_from(lamp),
        Ok(AnnunciatorState::MinorFlashing
            | AnnunciatorState::MinorOn
            | AnnunciatorState::MajorFlashing
            | AnnunciatorState::MajorOn)
    )
}

impl Ship {
    fn of(frame: &TelemetryStreamResponse) -> Option<Self> {
        let state = frame.vehicle.as_ref()?.state.as_ref()?;
        let mode = state.master_mode.as_ref();
        let nav = mode.is_some_and(|mode| mode.mode == VehicleMasterMode::Navigation as i32);
        let spooling = mode.is_some_and(|mode| !mode.spooled);
        let travelling = state.quantum_travel.as_ref().is_some_and(|travel| {
            matches!(
                QuantumTravelState::try_from(travel.state),
                Ok(QuantumTravelState::Aligning | QuantumTravelState::Traveling)
            )
        });
        let powered = state
            .power
            .as_ref()
            .is_none_or(|power| power.shield_generators);
        let faces = state.shields.as_ref().map_or_else(Vec::new, |shields| {
            if shields.faces.is_empty() {
                vec![shields.level]
            } else {
                shields.faces.clone() // clone: kept to compare the next frames with
            }
        });
        Some(Self {
            name: format!("{}{}", state.class_name, state.name),
            holding: !nav && !spooling && !travelling && powered && !faces.is_empty(),
            faces,
            hull: state.health,
            hit: state.annunciators.as_ref().map(|lamps| lit(lamps.hit)),
            missile: state.annunciators.as_ref().is_some_and(|lamps| {
                matches!(
                    AnnunciatorState::try_from(lamps.misl),
                    Ok(AnnunciatorState::MajorFlashing | AnnunciatorState::MajorOn)
                )
            }),
            travelling,
        })
    }
}

/// The side's name; `None` for a bubble, which has none. The order is the proto's.
fn side(faces: usize, index: usize) -> Option<&'static str> {
    match (faces, index) {
        (2 | 4, 0) => Some("front"),
        (2 | 4, 1) => Some("rear"),
        (4, 2) => Some("left"),
        (4, 3) => Some("right"),
        _ => None,
    }
}

/// A level that is announced once as it falls through each mark, and again only after it recovered.
#[derive(Debug)]
struct Marks {
    marks: &'static [f32],
    passed: usize,
}

impl Marks {
    const fn new(marks: &'static [f32]) -> Self {
        Self { marks, passed: 0 }
    }

    fn below(&self, level: f32) -> usize {
        self.marks.iter().filter(|mark| level <= **mark).count()
    }

    /// Takes the level as known, without news.
    fn learn(&mut self, level: f32) {
        self.passed = self.below(level);
    }

    /// Whether `level` has just fallen through a mark.
    fn fell(&mut self, level: f32) -> bool {
        let below = self.below(level);
        let fell = below > self.passed;
        if fell || self.below(level - 0.1) < self.passed {
            self.passed = below;
        }
        fell
    }
}

#[derive(Debug)]
pub struct Narrator {
    line: Option<String>,
    queued: Option<(String, Priority)>,
    held: Option<(String, f32)>,
    said_at: f32,
    /// Picks between wordings, so the same event does not sound like a recording.
    turn: usize,
    /// Nothing is news before this.
    quiet_until: f32,
    live: bool,
    seated: bool,

    ship: String,
    holding_since: Option<f32>,
    trail: Vec<(f32, Vec<f32>, Option<f32>)>,
    lamp_at: f32,
    hit_at: f32,
    side_at: f32,
    side: Option<usize>,
    down: Vec<bool>,
    down_at: f32,
    hull: Marks,
    hull_hurt: bool,
    missile: bool,
    missile_at: f32,
    falling_since: Option<f32>,
    pulled_up_at: f32,
    fuel: Marks,

    feet_since: Option<f32>,
    health_trail: Vec<(f32, f32)>,
    health: Marks,
    hurt_at: f32,
    bleeding_at: f32,
    oxygen: Marks,
    air: Option<(bool, f32)>,
    air_said: Option<(bool, f32)>,
    left_seat: bool,
    thirst: Marks,
    hunger: Marks,
    radiation: bool,
    crime: Option<u32>,
}

const LONG_AGO: f32 = -10_000.0;

impl Default for Narrator {
    fn default() -> Self {
        Self {
            line: None,
            queued: None,
            held: None,
            said_at: LONG_AGO,
            turn: 0,
            quiet_until: 0.0,
            live: false,
            seated: false,
            ship: String::new(),
            holding_since: None,
            trail: Vec::new(),
            lamp_at: LONG_AGO,
            hit_at: LONG_AGO,
            side_at: LONG_AGO,
            side: None,
            down: Vec::new(),
            down_at: LONG_AGO,
            hull: Marks::new(&[0.75, 0.5, 0.25, 0.1]),
            hull_hurt: false,
            missile: false,
            missile_at: LONG_AGO,
            falling_since: None,
            pulled_up_at: LONG_AGO,
            fuel: Marks::new(&[0.1]),
            feet_since: None,
            health_trail: Vec::new(),
            health: Marks::new(&[0.5, 0.25]),
            hurt_at: LONG_AGO,
            bleeding_at: LONG_AGO,
            oxygen: Marks::new(&[0.3, 0.12]),
            air: None,
            air_said: None,
            left_seat: false,
            thirst: Marks::new(&[0.15]),
            hunger: Marks::new(&[0.15]),
            radiation: false,
            crime: None,
        }
    }
}

fn percent(ratio: f32) -> String {
    format!("{:.0} percent", ratio.clamp(0.0, 1.0) * 100.0)
}

impl Narrator {
    /// The line to say now, once.
    pub fn take(&mut self) -> Option<String> {
        self.line.take()
    }

    fn pick(&mut self, wordings: &[&str]) -> String {
        self.turn = self.turn.wrapping_add(1);
        wordings[self.turn % wordings.len()].to_owned()
    }

    fn say(&mut self, line: String, priority: Priority) {
        if self
            .queued
            .as_ref()
            .is_none_or(|(_, queued)| priority as u8 > *queued as u8)
        {
            self.queued = Some((line, priority));
        }
    }

    /// One pass. `at` is seconds on any steady clock; `left` is how long health lasts at its rate.
    pub fn observe(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        sample: &Sample,
        health_left: Option<f32>,
        at: f32,
    ) {
        let playing = frame.filter(|frame| {
            frame.game.as_ref().is_none_or(|game| {
                !game.menu_open && GameState::try_from(game.state) == Ok(GameState::InGame)
            }) && sample.health.is_none_or(|health| health > 0.0)
        });
        let Some(frame) = playing else {
            // Loading, the menu or death: whatever comes after it is a fresh start.
            let (said_at, turn, air_said) = (self.said_at, self.turn, self.air_said);
            *self = Self {
                said_at,
                turn,
                air_said,
                ..Self::default()
            };
            return;
        };
        if !self.live {
            self.live = true;
            self.quiet_until = at + SETTLE;
        }
        let seated = frame
            .actor
            .as_ref()
            .and_then(|actor| actor.state.as_ref())
            .is_some_and(|state| state.locomotion == ActorLocomotionState::Seated as i32);
        if seated != self.seated {
            self.left_seat = self.seated;
            self.seated = seated;
        }

        self.queued = None;
        match Ship::of(frame).filter(|_| sample.flying) {
            Some(ship) => {
                self.aboard(&ship, sample, at);
            }
            None => self.leave_ship(),
        }
        if sample.on_foot {
            self.on_foot(frame, sample, health_left, at);
        } else {
            self.feet_since = None;
            self.air = None;
            self.health_trail.clear();
            if let Some(health) = sample.health {
                self.health.learn(health);
            }
        }
        self.anywhere(frame, sample, at);

        self.settle(at);
    }

    /// Lets the pass's one line out, if it is time for it.
    fn settle(&mut self, at: f32) {
        if at < self.quiet_until {
            self.queued = None;
            self.held = None;
            return;
        }
        let open = at - self.said_at >= WARN_GAP;
        let line = match self.queued.take() {
            Some((line, Priority::Urgent)) => Some(line),
            Some((line, Priority::Warn)) if open => Some(line),
            Some((line, Priority::Warn)) => {
                self.held = Some((line, at));
                None
            }
            Some((line, Priority::Chat)) if at - self.said_at >= GAP => Some(line),
            _ => None,
        };
        let line = line.or_else(|| {
            self.held
                .take_if(|(_, since)| open || at - *since > WARN_GAP)
                .filter(|(_, since)| at - since <= WARN_GAP)
                .map(|(line, _)| line)
        });
        if let Some(line) = line {
            self.held = None;
            self.said_at = at;
            self.line = Some(line);
        }
    }

    fn leave_ship(&mut self) {
        self.ship.clear();
        self.trail.clear();
        self.holding_since = None;
        self.missile = false;
        self.falling_since = None;
        self.hull_hurt = false;
        self.lamp_at = LONG_AGO;
        self.hit_at = LONG_AGO;
    }

    fn aboard(&mut self, ship: &Ship, sample: &Sample, at: f32) {
        if ship.name != self.ship {
            self.leave_ship();
            self.ship.clone_from(&ship.name);
            self.down.clear();
            self.quiet_until = self.quiet_until.max(at + 2.0);
            if let Some(hull) = ship.hull {
                self.hull.learn(hull);
            }
            if let Some(fuel) = sample.fuel {
                self.fuel.learn(fuel);
            }
        }
        self.holding_since = match (ship.holding, self.holding_since) {
            (false, _) => None,
            (true, None) => Some(at),
            (true, since) => since,
        };
        if ship.hit == Some(true) {
            self.lamp_at = at;
        }

        let before = self
            .trail
            .first()
            .map(|(_, faces, hull)| (faces.clone(), *hull)); // clone: the trail moves on below
        self.trail.push((at, ship.faces.clone(), ship.hull)); // clone: kept for later frames
        self.trail.retain(|(then, _, _)| at - then <= LOOK_BACK);

        if let Some((faces, hull)) = before {
            self.shields(ship, &faces, at);
            self.hull(ship, hull, at);
        }

        if ship.missile && !self.missile && at - self.missile_at > 8.0 {
            self.missile_at = at;
            let line = self.pick(&["Missile inbound!", "Missile, missile!", "Missile on us!"]);
            self.say(line, Priority::Urgent);
        }
        self.missile = ship.missile;

        let falling = !ship.travelling && impact_in(sample).is_some_and(|left| left < 5.0);
        let since = self.falling_since.get_or_insert(at);
        if !falling {
            self.falling_since = None;
        } else if at - *since > 0.4 && at - self.pulled_up_at > 10.0 {
            self.pulled_up_at = at;
            self.say("Pull up, pull up!".to_owned(), Priority::Urgent);
        }

        if sample.fuel.is_some_and(|fuel| self.fuel.fell(fuel)) {
            self.say("We're getting low on hydrogen.".to_owned(), Priority::Warn);
        }
        if self.hull_hurt && at - self.hit_at > FIGHT_OVER {
            self.hull_hurt = false;
            if let Some(hull) = ship.hull {
                let line = format!("Looks like we're clear. Hull's at {}.", percent(hull));
                self.say(line, Priority::Chat);
            }
        }
    }

    fn lamp(&self, ship: &Ship, at: f32) -> Option<bool> {
        ship.hit.map(|_| at - self.lamp_at <= LAMP_HOLD)
    }

    fn shields(&mut self, ship: &Ship, before: &[f32], at: f32) {
        let held = self
            .holding_since
            .is_some_and(|since| at - since > SHIELDS_SETTLE);
        if !held || before.len() != ship.faces.len() {
            self.down = ship.faces.iter().map(|face| *face <= 0.01).collect();
            return;
        }
        self.down.resize(ship.faces.len(), false);
        for (down, face) in self.down.iter_mut().zip(&ship.faces) {
            if *face > 0.15 {
                *down = false;
            }
        }
        let needed = match self.lamp(ship, at) {
            Some(true) => FACE_DROP,
            Some(false) => return,
            None => FACE_DROP_UNCONFIRMED,
        };
        let Some((index, _)) = before
            .iter()
            .zip(&ship.faces)
            .map(|(before, now)| before - now)
            .enumerate()
            .filter(|(_, drop)| *drop >= needed)
            .max_by(|a, b| a.1.total_cmp(&b.1))
        else {
            return;
        };
        let fight_is_on = at - self.hit_at < FIGHT_OVER;
        self.hit_at = at;
        let name = side(ship.faces.len(), index);

        if ship.faces[index] <= 0.01 && !self.down[index] && at - self.down_at > 10.0 {
            self.down[index] = true;
            self.down_at = at;
            self.side = Some(index);
            self.side_at = at;
            let all = ship.faces.iter().all(|face| *face <= 0.01);
            if all {
                self.down.fill(true);
            }
            let line = match name.filter(|_| !all) {
                Some(name) => self
                    .pick(&[
                        "We lost the {} shield. Don't let them sit there.",
                        "{} shield's gone. Turn it away from them.",
                    ])
                    .replace("{}", name),
                None => "Shields are down. Get us out of here.".to_owned(),
            };
            self.say(capital(&line), Priority::Warn);
            return;
        }
        let moved = self.side != Some(index);
        if fight_is_on && (!moved || at - self.side_at < SIDE_GAP) {
            return;
        }
        self.side = Some(index);
        self.side_at = at;
        let line = match name {
            Some(name) => self
                .pick(&["{} shield's taking fire.", "We're taking hits on the {}."])
                .replace("{}", name),
            None => self.pick(&["Shields are taking fire.", "We're taking hits."]),
        };
        self.say(capital(&line), Priority::Warn);
    }

    fn hull(&mut self, ship: &Ship, before: Option<f32>, at: f32) {
        let (Some(before), Some(hull)) = (before, ship.hull) else {
            return;
        };
        let drop = before - hull;
        let hit = match self.lamp(ship, at) {
            Some(lamp) => lamp && drop >= HULL_DROP,
            None => drop >= 0.02,
        };
        if !hit {
            if drop < HULL_DROP {
                return;
            }
            // A bump or overheating: real damage, but nobody is shooting.
            if self.hull.fell(hull) {
                let line = format!("Careful, the hull's down to {}.", percent(hull));
                self.say(line, Priority::Warn);
            }
            return;
        }
        self.hit_at = at;
        let first = !self.hull_hurt;
        self.hull_hurt = true;
        let fell = self.hull.fell(hull);
        if fell && hull <= 0.1 {
            let line = format!("Hull's at {}. We need to get out, now.", percent(hull));
            self.say(line, Priority::Urgent);
        } else if fell && hull <= 0.25 {
            let line = format!("Hull's down to {}. We can't take much more.", percent(hull));
            self.say(line, Priority::Warn);
        } else if fell {
            let line = format!("Hull's down to {}.", percent(hull));
            self.say(line, Priority::Warn);
        } else if first {
            let line = self.pick(&["They're hitting the hull.", "We're taking hull damage."]);
            self.say(line, Priority::Warn);
        }
    }

    fn on_foot(
        &mut self,
        frame: &TelemetryStreamResponse,
        sample: &Sample,
        health_left: Option<f32>,
        at: f32,
    ) {
        let since = match self.feet_since {
            Some(since) => since,
            None => {
                self.feet_since = Some(at);
                at
            }
        };
        self.air_outside(frame, sample, since, at);

        if let Some(health) = sample.health {
            let before = self.health_trail.first().map(|(_, health)| *health);
            self.health_trail.push((at, health));
            self.health_trail.retain(|(then, _)| at - then <= LOOK_BACK);
            let fell = self.health.fell(health);
            let hit = before.is_some_and(|before| before - health >= HEALTH_DROP);
            if fell && health <= 0.25 {
                let line = self
                    .pick(&[
                        "You're at {}. Use a medpen.",
                        "Health's at {}. Patch yourself up.",
                    ])
                    .replace("{}", &percent(health));
                self.say(line, Priority::Urgent);
            } else if fell {
                let line = format!("Your health's down to {}.", percent(health));
                self.say(line, Priority::Warn);
            } else if hit && at - self.hurt_at > FIGHT_OVER {
                let line = self.pick(&["You're taking damage.", "You're hit."]);
                self.say(line, Priority::Warn);
            } else if !hit
                && health < 0.9
                && health_left.is_some_and(|left| left < 60.0)
                && at - self.hurt_at > 3.0
                && at - self.bleeding_at > 45.0
            {
                self.bleeding_at = at;
                let line = format!("You're losing health. {} left.", percent(health));
                self.say(line, Priority::Warn);
            }
            if hit {
                self.hurt_at = at;
            }
        }

        let radiation = frame
            .actor
            .as_ref()
            .and_then(|actor| actor.environment.as_ref())
            .map_or(0.0, |environment| environment.ambient_radiation_rate);
        if radiation >= 0.7 && !self.radiation {
            self.radiation = true;
            self.say(
                "Radiation's high here. Don't stay long.".to_owned(),
                Priority::Warn,
            );
        } else if radiation < 0.3 {
            self.radiation = false;
        }
    }

    /// One word about the air: after leaving a seat, and when it changes, such as at an airlock.
    fn air_outside(
        &mut self,
        frame: &TelemetryStreamResponse,
        sample: &Sample,
        since: f32,
        at: f32,
    ) {
        let Some(good) = sample.breathable else {
            return;
        };
        let held = match self.air {
            Some((air, from)) if air == good => from,
            _ => {
                self.air = Some((good, at));
                at
            }
        };
        if at - held < AIR_SETTLE || at - since < AIR_SETTLE || at < self.quiet_until {
            return;
        }
        if at - self.said_at < GAP {
            return; // it waits its turn; the air is still there in a moment
        }
        let Some((said, when)) = self.air_said else {
            // The first look round after a spawn is no news, unless it can kill.
            if good && !self.left_seat {
                self.air_said = Some((good, at - AIR_AGAIN));
                return;
            }
            self.speak_air(frame, sample, good, at);
            return;
        };
        let stale = at - when > AIR_AGAIN;
        if (said != good && at - when > 15.0) || (self.left_seat && stale) {
            self.speak_air(frame, sample, good, at);
        }
        self.left_seat = false;
    }

    fn speak_air(&mut self, frame: &TelemetryStreamResponse, sample: &Sample, good: bool, at: f32) {
        self.air_said = Some((good, at));
        self.left_seat = false;
        let temperature = frame
            .actor
            .as_ref()
            .and_then(|actor| actor.environment.as_ref())
            .map(|environment| environment.external_temperature)
            .filter(|degrees| degrees.is_finite() && (-300.0..1000.0).contains(degrees));
        let mut line = if good {
            self.pick(&["Air's breathable.", "Breathable air here."])
        } else {
            self.pick(&[
                "Air's not breathable. Keep your helmet on.",
                "No breathable air out here. Helmet stays on.",
            ])
        };
        if let Some(oxygen) = sample.oxygen {
            if oxygen >= 0.9 {
                line.push_str(" Oxygen's good.");
            } else {
                line.push_str(&format!(" Oxygen's at {}.", percent(oxygen)));
            }
        }
        match temperature {
            Some(degrees) if degrees <= -50.0 => line.push_str(" And it's freezing."),
            Some(degrees) if degrees >= 60.0 => line.push_str(" And it's burning hot."),
            _ => {}
        }
        self.say(line, Priority::Chat);
    }

    fn anywhere(&mut self, frame: &TelemetryStreamResponse, sample: &Sample, at: f32) {
        if let Some(oxygen) = sample.oxygen {
            if self.oxygen.fell(oxygen) {
                let (line, priority) = if oxygen <= 0.12 {
                    ("You're almost out of air.".to_owned(), Priority::Urgent)
                } else {
                    (
                        format!("Oxygen's getting low. {}.", percent(oxygen)),
                        Priority::Warn,
                    )
                };
                self.say(line, priority);
            }
        }
        let calm = at - self.hit_at > 60.0 && at - self.hurt_at > 60.0;
        if calm && sample.thirst.is_some_and(|level| self.thirst.fell(level)) {
            self.say(
                "You should drink something soon.".to_owned(),
                Priority::Chat,
            );
        }
        if calm && sample.hunger.is_some_and(|level| self.hunger.fell(level)) {
            self.say("You should eat something soon.".to_owned(), Priority::Chat);
        }
        let crime = frame
            .actor
            .as_ref()
            .and_then(|actor| actor.state.as_ref())
            .map(|state| state.crime_stat);
        if let Some(crime) = crime {
            if self.crime.is_some_and(|before| crime > before) {
                let line = format!("You've got a crime stat. Level {crime}.");
                self.say(line, Priority::Warn);
            }
            self.crime = Some(crime);
        }
    }
}

pub(crate) fn capital(line: &str) -> String {
    let mut chars = line.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::copilot::Copilot;
    use crate::keys::quantum_travel::Phase;
    use sc_telemetry_proto::v1::{
        ActorCrewRole, ActorEnvironment, ActorFrame, ActorState, ActorVitals, GameFrame, Gauge,
        VehicleAnnunciator, VehicleFrame, VehicleMasterModeState, VehicleQuantumTravel,
        VehicleShields, VehicleState,
    };

    /// What a test changes about one moment of the game.
    #[derive(Clone)]
    struct Now {
        faces: Vec<f32>,
        hull: f32,
        lamp: AnnunciatorState,
        missile: bool,
        mode: VehicleMasterMode,
        quantum: QuantumTravelState,
        on_foot: bool,
        health: f32,
        breathable: bool,
        temperature: f32,
        menu: bool,
        panel: bool,
    }

    impl Default for Now {
        fn default() -> Self {
            Self {
                faces: vec![1.0; 4],
                hull: 1.0,
                lamp: AnnunciatorState::Nominal,
                missile: false,
                mode: VehicleMasterMode::Scm,
                quantum: QuantumTravelState::Idle,
                on_foot: false,
                health: 100.0,
                breathable: true,
                temperature: 20.0,
                menu: false,
                panel: true,
            }
        }
    }

    fn frame(now: &Now) -> TelemetryStreamResponse {
        let gauge = |current| {
            Some(Gauge {
                current,
                max: 100.0,
            })
        };
        #[allow(clippy::cast_precision_loss)] // at most four
        let level = now.faces.iter().sum::<f32>() / now.faces.len().max(1) as f32;
        let ship = VehicleState {
            name: "Test ship".to_owned(),
            health: Some(now.hull),
            shields: Some(VehicleShields {
                level,
                faces: now.faces.clone(),
            }),
            annunciators: now.panel.then(|| VehicleAnnunciator {
                hit: now.lamp as i32,
                misl: if now.missile {
                    AnnunciatorState::MajorFlashing as i32
                } else {
                    AnnunciatorState::Nominal as i32
                },
                ..VehicleAnnunciator::default()
            }),
            master_mode: Some(VehicleMasterModeState {
                mode: now.mode as i32,
                spooled: true,
            }),
            quantum_travel: Some(VehicleQuantumTravel {
                state: now.quantum as i32,
                ..VehicleQuantumTravel::default()
            }),
            ..VehicleState::default()
        };
        TelemetryStreamResponse {
            game: Some(GameFrame {
                state: GameState::InGame as i32,
                menu_open: now.menu,
                ..GameFrame::default()
            }),
            actor: Some(ActorFrame {
                state: Some(ActorState {
                    locomotion: if now.on_foot {
                        ActorLocomotionState::OnFoot as i32
                    } else {
                        ActorLocomotionState::Seated as i32
                    },
                    crew_role: if now.on_foot {
                        0
                    } else {
                        ActorCrewRole::Pilot as i32
                    },
                    ..ActorState::default()
                }),
                vitals: Some(ActorVitals {
                    health: gauge(now.health),
                    oxygen: gauge(100.0),
                    ..ActorVitals::default()
                }),
                environment: Some(ActorEnvironment {
                    breathable_atmosphere: now.breathable,
                    external_temperature: now.temperature,
                    ..ActorEnvironment::default()
                }),
            }),
            vehicle: (!now.on_foot).then(|| VehicleFrame { state: Some(ship) }),
            ..TelemetryStreamResponse::default()
        }
    }

    /// A session with a clock: everything HAL said, in order.
    #[derive(Default)]
    struct Session {
        hal: Copilot,
        at: f32,
        said: Vec<String>,
    }

    impl Session {
        fn run(&mut self, seconds: f32, now: impl Fn(f32) -> Now) -> &mut Self {
            let began = self.at;
            while self.at - began < seconds {
                let moment = frame(&now(self.at - began));
                self.hal.observe(Some(&moment), &Phase::Off, self.at);
                self.said.extend(self.hal.take_speech());
                self.at += 0.075;
            }
            self
        }

        fn said(&mut self) -> Vec<String> {
            std::mem::take(&mut self.said)
        }
    }

    fn settled() -> Session {
        let mut session = Session::default();
        session.run(20.0, |_| Now::default());
        assert_eq!(
            session.said(),
            Vec::<String>::new(),
            "a calm ship is silent"
        );
        session
    }

    /// Shots that take `step` off `face` every 0.4 s, with the HIT lamp lit.
    fn under_fire(t: f32, face: usize, from: f32, step: f32) -> Now {
        let mut now = Now {
            lamp: AnnunciatorState::MajorFlashing,
            ..Now::default()
        };
        now.faces[face] = (from - step * (t / 0.4).floor()).max(0.0);
        now
    }

    #[test]
    fn a_hit_names_its_side_once() {
        for (face, name) in [(0, "front"), (1, "rear"), (2, "left"), (3, "right")] {
            let mut session = settled();
            session.run(8.0, |t| under_fire(t, face, 1.0, 0.04));
            let said = session.said();
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(said[0].to_lowercase().contains(name), "{said:?}");
        }
    }

    #[test]
    fn a_quantum_jump_is_silent_from_start_to_end() {
        let mut session = settled();
        let nav = |faces: f32, quantum| Now {
            faces: vec![faces; 4],
            mode: VehicleMasterMode::Navigation,
            quantum,
            // Even a lit lamp is no hit while the game holds the shields down.
            lamp: AnnunciatorState::MajorOn,
            ..Now::default()
        };
        session
            .run(3.0, |t| nav((1.0 - t).max(0.0), QuantumTravelState::Idle))
            .run(10.0, |_| nav(0.0, QuantumTravelState::Aligning))
            .run(60.0, |_| nav(0.0, QuantumTravelState::Traveling))
            .run(10.0, |_| nav(0.0, QuantumTravelState::Cooldown))
            .run(20.0, |t| Now {
                faces: vec![(t / 15.0).min(1.0); 4],
                ..Now::default()
            });
        assert_eq!(session.said(), Vec::<String>::new());
    }

    #[test]
    fn shields_that_fall_without_a_hit_are_no_news() {
        let mut session = settled();
        // Switched off, or starved of power: straight to zero, lamp dark.
        session.run(20.0, |_| Now {
            faces: vec![0.0; 4],
            ..Now::default()
        });
        assert_eq!(session.said(), Vec::<String>::new());
    }

    #[test]
    fn losing_a_side_to_fire_is_called_but_a_long_fight_does_not_chatter() {
        let mut session = settled();
        session.run(60.0, |t| under_fire(t, 2, 1.0, 0.1));
        let said = session.said();
        assert!(said
            .iter()
            .any(|line| line.contains("taking") || line.contains("hits")));
        assert!(said
            .iter()
            .any(|line| line.contains("lost") || line.contains("gone")));
        assert!(said.len() <= 2, "{said:?}");
    }

    #[test]
    fn a_bubble_has_no_side() {
        let mut session = Session::default();
        session.run(20.0, |_| Now {
            faces: vec![1.0],
            ..Now::default()
        });
        session.run(3.0, |t| Now {
            faces: vec![1.0 - 0.05 * (t / 0.4).floor()],
            lamp: AnnunciatorState::MinorFlashing,
            ..Now::default()
        });
        let said = session.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(!said[0].contains("front"), "{said:?}");
    }

    #[test]
    fn a_ship_without_a_warning_panel_needs_a_plain_drop() {
        let quiet = |t: f32| Now {
            faces: vec![1.0 - 0.02 * (t / 0.4).floor().min(5.0), 1.0, 1.0, 1.0],
            panel: false,
            ..Now::default()
        };
        let mut session = Session::default();
        session.run(20.0, |_| quiet(0.0)).run(5.0, quiet);
        assert_eq!(session.said(), Vec::<String>::new());
        session.run(2.0, |t| Now {
            faces: vec![if t > 1.0 { 0.6 } else { 0.9 }, 1.0, 1.0, 1.0],
            panel: false,
            ..Now::default()
        });
        assert_eq!(session.said().len(), 1);
    }

    #[test]
    fn hull_damage_is_called_at_its_marks_and_the_all_clear_follows() {
        let mut session = settled();
        let hurt = |hull: f32, lamp| Now {
            faces: vec![0.0; 4],
            hull,
            lamp,
            ..Now::default()
        };
        session
            .run(8.0, |t| {
                hurt(1.0 - 0.02 * (t / 0.4).floor(), AnnunciatorState::MajorOn)
            })
            .run(20.0, |_| hurt(0.62, AnnunciatorState::Nominal));
        let said = session.said();
        assert!(said[0].starts_with("Shields are down"), "{said:?}");
        assert!(
            said.iter().any(|line| line.starts_with("Hull's down to")),
            "{said:?}"
        );
        assert_eq!(
            said.last().map(String::as_str),
            Some("Looks like we're clear. Hull's at 62 percent.")
        );
        assert!(said.len() <= 4, "{said:?}");
    }

    #[test]
    fn a_missile_interrupts_and_is_called_once() {
        let mut session = settled();
        session.run(10.0, |_| Now {
            missile: true,
            ..Now::default()
        });
        assert_eq!(session.said().len(), 1);
    }

    #[test]
    fn leaving_the_ship_reports_the_air_once() {
        let foot = |breathable, temperature| Now {
            on_foot: true,
            breathable,
            temperature,
            ..Now::default()
        };
        let mut session = settled();
        session.run(60.0, |_| foot(false, -120.0));
        let said = session.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("breathable"), "{said:?}");
        assert!(said[0].contains("Oxygen's good") && said[0].contains("freezing"));

        let mut session = settled();
        session.run(60.0, |_| foot(true, 20.0));
        let said = session.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].to_lowercase().contains("breathable"), "{said:?}");
        // Back in the seat and out again right away: nothing new.
        session
            .run(20.0, |_| Now::default())
            .run(30.0, |_| foot(true, 20.0));
        assert_eq!(session.said(), Vec::<String>::new());
        // Out through the airlock: now it is.
        session.run(30.0, |_| foot(false, 20.0));
        assert_eq!(session.said().len(), 1);
    }

    #[test]
    fn walking_about_after_a_spawn_is_silent() {
        let mut session = Session::default();
        session.run(120.0, |_| Now {
            on_foot: true,
            ..Now::default()
        });
        assert_eq!(session.said(), Vec::<String>::new());
    }

    #[test]
    fn being_shot_on_foot_is_called_and_low_health_is_urgent() {
        let mut session = Session::default();
        let foot = |health| Now {
            on_foot: true,
            health,
            ..Now::default()
        };
        session
            .run(20.0, |_| foot(100.0))
            .run(5.0, |_| foot(85.0))
            .run(10.0, |_| foot(20.0));
        let said = session.said();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[1].contains("20 percent"), "{said:?}");
    }

    #[test]
    fn the_menu_and_a_respawn_start_afresh_without_news() {
        let mut session = settled();
        session
            .run(5.0, |_| Now {
                menu: true,
                ..Now::default()
            })
            .run(10.0, |_| Now {
                faces: vec![0.2; 4],
                hull: 0.4,
                ..Now::default()
            });
        assert_eq!(session.said(), Vec::<String>::new());
    }
}
