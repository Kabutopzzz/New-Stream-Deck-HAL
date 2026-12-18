//! The game side: reads telemetry, turns it into small JSON updates for the pages, and sends the
//! actions the player presses. It never sends one by itself.

use std::sync::Arc;
use std::time::Duration;

use sc_field_catalog::{format, Surface};
use sc_field_catalog::{Access, FieldDef, Kind, Value, FIELDS};
use sc_streamdeck::context::{Change, ContextWatch, Flags, OperatorMode, Regime, Role, Trackers};
use sc_streamdeck::demo::Demo;
use sc_streamdeck::game::GameSupervisor;
use sc_streamdeck::game_install;
use sc_streamdeck::keys::copilot::{Copilot, Severity};
use sc_streamdeck::keys::quantum_travel::{Memory, Phase};
use sc_streamdeck::keys::state_toggle::{self, Press, Swallowed};
use sc_streamdeck::keys::{narrator, trigger};
use sc_streamdeck::life::LifeTracker;
use sc_streamdeck::log::Logger;
use sc_streamdeck::stale::StaleDetector;
use sc_streamdeck::voice::Voice;
use sc_telemetry_client::{ConnectionStatus, TrackedContract};
use sc_telemetry_proto::v1::{TelemetryStreamResponse, TriggerGameActionStatus};
use serde_json::{json, Map, Value as Json};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::time::Instant;

const ADDR: &str = "127.0.0.1:2942";
const TICK: Duration = Duration::from_millis(75);
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// What a page asks of the engine.
#[derive(Debug)]
pub enum Ask {
    /// A page has just opened and needs everything.
    Everything,
    /// The player pressed a tile. `tile` and `window` say where the answer goes.
    Action {
        name: String,
        hold_ms: Option<u32>,
        tile: String,
    },
    /// The player pressed a switch, named by the field it shows.
    Switch { field: String, tile: String },
    Brief,
    Voice(bool),
    Demo(bool),
}

/// Everything static the pages need about the readings.
pub fn catalog() -> Json {
    FIELDS
        .iter()
        .map(|def| {
            let limits = |limits: sc_field_catalog::Limits| {
                json!([limits.warning, limits.danger, limits.critical])
            };
            json!({
                "id": def.id,
                "label": def.label,
                "name": def.long_label.unwrap_or(def.label),
                "unit": def.unit,
                "kind": format!("{:?}", def.kind),
                "switch": def.access != Access::ReadOnly,
                "low": limits(def.low),
                "high": limits(def.high),
            })
        })
        .collect()
}

fn number(def: &FieldDef, value: Value<'_>) -> (Option<f64>, Option<f64>) {
    let scale = |raw: f64| def.transform.map_or(raw, |by| raw * by.multiply);
    let (raw, max) = match value {
        Value::F32(v) => (f64::from(v), None),
        Value::I32(v) => (f64::from(v), None),
        #[allow(clippy::cast_precision_loss)]
        Value::I64(v) => (v as f64, None),
        Value::U32(v) => (f64::from(v), None),
        Value::Gauge { current, max } => (f64::from(current), Some(f64::from(max))),
        _ => return (None, None),
    };
    // An altitude in space and the like: a reading that stands for "none".
    if !raw.is_finite() || def.sentinel.is_some() && raw.abs() >= 1_000_000.0 && def.id.ends_with("alt") {
        return (None, None);
    }
    let max = max.or((def.kind == Kind::Ratio01).then_some(1.0));
    (Some(scale(raw)), max.map(scale))
}

fn reading(def: &FieldDef, frame: &TelemetryStreamResponse) -> Json {
    let Some(value) = def.read(frame) else {
        return Json::Null;
    };
    let (n, max) = number(def, value);
    let mut out = Map::new();
    out.insert("t".into(), format(def, value, Surface::Key).into());
    out.insert("f".into(), format(def, value, Surface::Title).into());
    if let Some(n) = n {
        out.insert("n".into(), ((n * 1000.0).round() / 1000.0).into());
    }
    if let Some(max) = max {
        out.insert("m".into(), max.into());
    }
    match value {
        Value::Bool(on) => {
            out.insert("b".into(), on.into());
        }
        Value::Enum { name, .. } => {
            out.insert("e".into(), name.into());
        }
        Value::Availability { enabled, active } => {
            out.insert("b".into(), (enabled && active).into());
        }
        _ => {}
    }
    if def.access != Access::ReadOnly {
        out.insert(
            "s".into(),
            state_toggle::state(def, Some(frame)).as_str().into(),
        );
    }
    Json::Object(out)
}

fn quantum(phase: &Phase) -> Json {
    let j = |k: &str, word: &str, dest: &Option<String>| json!({"k": k, "word": word, "dest": dest});
    match phase {
        Phase::NoData => Json::Null,
        Phase::NoDrive => json!({"k": "none", "word": "NO DRIVE"}),
        Phase::Off => json!({"k": "off", "word": "DRIVE OFF"}),
        Phase::Standby { destination, mode } => {
            let mut out = j("standby", "STANDBY", destination);
            out["note"] = format!("IN {mode}").into();
            out
        }
        Phase::Spooling {
            destination,
            spool,
            calibration,
        } => {
            let mut out = j("spool", "SPOOLING", destination);
            let pct = if *spool < 100 {
                *spool
            } else {
                out["word"] = "CALIBRATING".into();
                *calibration
            };
            out["pct"] = pct.into();
            out
        }
        Phase::Charged { destination, .. } => j("ready", "JUMP READY", destination),
        Phase::Aligning { destination } => j("align", "ALIGNING", destination),
        Phase::RampUp { destination } => j("flight", "IN TRANSIT", destination),
        Phase::InFlight(flight) => {
            let mut out = j("flight", "IN TRANSIT", &flight.destination);
            out["eta"] = flight.eta.into();
            out["dist"] = flight.distance.as_ref().map(|d| d.text()).into();
            out["pct"] = flight.progress.into();
            out
        }
        Phase::Arriving {
            destination,
            eta,
            approach,
            left,
        } => {
            let mut out = j("flight", approach.word(), destination);
            out["eta"] = (*eta).into();
            out["pct"] = 100_u8.saturating_sub(*left).into();
            out
        }
        Phase::Cooldown { last } => j("cool", "COOLING DOWN", last),
    }
}

fn mission(contract: Option<&TrackedContract>) -> Json {
    let Some(details) = contract.and_then(|contract| contract.details.as_ref()) else {
        return Json::Null;
    };
    json!({
        "title": details.title,
        "goal": details.current_objective.as_ref().map(|goal| goal.text.clone()),
        "done": details.objectives_completed,
        "total": details.objectives_total,
        "ends": details.ends_at_unix_ms,
    })
}

fn place(watch: &ContextWatch) -> Json {
    let context = watch.context();
    let operator = context.seat.and_then(|seat| seat.operator);
    let key = match context.regime {
        Regime::Unknown => "unknown",
        Regime::OnFoot | Regime::Eva => "foot",
        Regime::VehicleAtmo | Regime::VehicleSpace => match (context.seat.map(|s| s.role), operator) {
            (_, Some(OperatorMode::Mining)) => "mining",
            (_, Some(OperatorMode::Salvage)) => "salvage",
            (_, Some(OperatorMode::Scanning)) => "scanning",
            (Some(Role::Gunner), _) => "gunner",
            _ => "ship",
        },
    };
    key.into()
}

/// Every reading and panel, as one flat map the pages keep a copy of.
struct Board {
    sent: Map<String, Json>,
}

impl Board {
    /// What changed against the last update.
    fn changes(&mut self, now: Map<String, Json>) -> Map<String, Json> {
        let changed = now
            .iter()
            .filter(|(key, value)| self.sent.get(*key) != Some(value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        self.sent = now;
        changed
    }
}

struct Engine {
    game: GameSupervisor,
    logger: Arc<Logger>,
    demo: Option<Demo>,
    board: Board,
    copilot: Copilot,
    quantum: Memory,
    places: ContextWatch,
    life: LifeTracker,
    stale: StaleDetector,
    voice: Voice,
    voice_on: bool,
    talking_until: Instant,
    /// Counts the breaks after which a reading is not comparable with the one before.
    session: u64,
    ship: Option<String>,
    was_live: bool,
    was_dead: bool,
    note: &'static str,
    tick: u64,
    began: Instant,
}

impl Engine {
    fn new() -> Self {
        let (out, mut lines) = unbounded_channel();
        // The plugin's log lines go to the Stream Deck app; here nobody reads them.
        tokio::spawn(async move { while lines.recv().await.is_some() {} });
        let now = Instant::now();
        Self {
            game: GameSupervisor::new(ADDR),
            logger: Arc::new(Logger::new(out)),
            demo: None,
            board: Board { sent: Map::new() },
            copilot: Copilot::default(),
            quantum: Memory::default(),
            places: ContextWatch::default(),
            life: LifeTracker::default(),
            stale: StaleDetector::new(),
            voice: Voice::default(),
            voice_on: false,
            talking_until: now,
            session: 0,
            ship: None,
            was_live: false,
            was_dead: false,
            note: "Looking for the game",
            tick: 0,
            began: now,
        }
    }

    fn say(&mut self, line: &str) {
        self.voice.say(line);
        let length = u64::try_from(line.chars().count()).unwrap_or(0);
        self.talking_until = Instant::now() + Duration::from_millis(400 + 65 * length);
    }

    fn status(&self, live: bool) -> Json {
        let (key, text) = if self.demo.is_some() {
            ("demo", "Demo data")
        } else if live {
            if self.stale.is_stale() {
                ("wait", "The game stopped sending")
            } else {
                ("live", "Connected to the game")
            }
        } else {
            match self.game.status() {
                ConnectionStatus::Unauthenticated => ("bad", "The game refused the passphrase"),
                ConnectionStatus::Connecting | ConnectionStatus::Connected => ("wait", "Connecting"),
                _ => ("off", self.note),
            }
        };
        json!({"k": key, "text": text})
    }

    /// One pass; returns what changed.
    fn pass(&mut self) -> Map<String, Json> {
        self.tick += 1;
        let now = Instant::now();
        let connected = self.demo.is_some() || self.game.is_connected();
        let frame = match &self.demo {
            Some(demo) => Some(demo.frame(now)),
            None => self.game.frame_receiver().borrow().clone(),
        }
        .filter(|_| connected);
        let live = frame.is_some();
        let frame = frame.as_ref();

        let _ = if self.demo.is_some() {
            self.stale.reset()
        } else {
            self.stale.observe(frame, now)
        };
        let events = if self.demo.is_some() {
            sc_telemetry_client::LifeEvents::default()
        } else {
            self.game.life()
        };
        let _ = self.life.observe(frame, events, live, now);
        let dead = self.life.is_dead();
        let flags = Flags::of(
            frame,
            Trackers {
                live,
                dead,
                stale: self.stale.is_stale(),
            },
        );
        let _: Change = self.places.observe(frame, flags, now);
        let phase = self.quantum.observe(frame, self.tick);
        self.copilot
            .observe(frame, &phase, (now - self.began).as_secs_f32());

        let ship = frame
            .and_then(|f| f.vehicle.as_ref())
            .and_then(|v| v.state.as_ref())
            .map(|s| format!("{}{}", s.class_name, s.name));
        if ship != self.ship || live != self.was_live || dead != self.was_dead {
            self.session += 1;
            self.ship = ship;
            self.was_live = live;
            self.was_dead = dead;
        }
        if let Some(line) = self.copilot.take_speech() {
            if self.voice_on {
                self.say(&line);
            }
        }

        let mut out = Map::new();
        for def in FIELDS {
            let value = frame.map_or(Json::Null, |frame| reading(def, frame));
            out.insert(def.id.into(), value);
        }
        let advice = self.copilot.advice();
        out.insert(
            "@hal".into(),
            if live {
                json!({
                    "head": advice.headline,
                    "detail": advice.detail,
                    "level": match advice.severity {
                        Severity::Calm => "calm",
                        Severity::Info => "info",
                        Severity::Caution => "warn",
                        Severity::Critical => "bad",
                    },
                    "topic": format!("{:?}", advice.topic),
                    "threat": self.copilot.threat(),
                    "talking": now < self.talking_until && self.voice_on,
                })
            } else {
                Json::Null
            },
        );
        out.insert("@quantum".into(), quantum(&phase));
        let contract = if self.demo.is_some() {
            None
        } else {
            self.game.contract()
        };
        out.insert("@mission".into(), mission(contract.as_ref()));
        out.insert(
            "@faces".into(),
            frame
                .and_then(|f| f.vehicle.as_ref()?.state.as_ref()?.shields.as_ref())
                .map_or(Json::Null, |s| json!(s.faces)),
        );
        out.insert(
            "@held".into(),
            frame.is_some_and(narrator::shields_held).into(),
        );
        out.insert("@place".into(), place(&self.places));
        out.insert("@dead".into(), dead.into());
        out.insert("@session".into(), self.session.into());
        out.insert("@status".into(), self.status(live));
        self.board.changes(out)
    }

    /// Sends one action for a press and reports back to the tile.
    fn act(&self, name: &str, hold_ms: Option<u32>, tile: String, pages: &UnboundedSender<Json>) {
        let answer = |ok: bool, why: &str| json!({"tile": tile, "ok": ok, "why": why});
        if self.demo.is_some() {
            let _ = pages.send(json!({"answer": answer(true, "Demo: nothing was sent")}));
            return;
        }
        if trigger::asset(name).is_none() {
            let _ = pages.send(json!({"answer": answer(false, "Unknown action")}));
            return;
        }
        let Some(link) = self.game.channel() else {
            let _ = pages.send(json!({"answer": answer(false, "Not connected")}));
            return;
        };
        let (name, pages) = (name.to_owned(), pages.clone());
        tokio::spawn(async move {
            let hold_ms = hold_ms.map(|ms| ms.clamp(50, trigger::MAX_HOLD_MS));
            let (ok, why) = match sc_telemetry_client::trigger_game_action(&link, &name, hold_ms).await {
                Ok(TriggerGameActionStatus::Ok) => (true, ""),
                Ok(TriggerGameActionStatus::MapInactive) => (false, "Not available right now"),
                Ok(TriggerGameActionStatus::RateLimited) => (false, "Too fast, try again"),
                Ok(TriggerGameActionStatus::Filtered) => (false, "The game is blocking it"),
                Ok(TriggerGameActionStatus::UnknownAction) => (false, "Not in this game version"),
                Ok(_) => (false, "The game said no"),
                Err(_) => (false, "The game did not accept it"),
            };
            let _ = pages.send(json!({"answer": {"tile": tile, "ok": ok, "why": why}}));
        });
    }

    fn switch(&self, field: &str, tile: String, pages: &UnboundedSender<Json>) {
        let Some(def) = sc_field_catalog::field(field) else {
            return;
        };
        let frame = match &self.demo {
            Some(demo) => Some(demo.frame(Instant::now())),
            None => self.game.frame_receiver().borrow().clone(),
        };
        let state = state_toggle::state(def, frame.as_ref());
        let why = match state_toggle::press(def, state) {
            Press::Fire(action) => return self.act(action, None, tile, pages),
            Press::Swallow(Swallowed::Transient) => "Already moving",
            Press::Swallow(Swallowed::NotToggleable) => "Display only",
            Press::Swallow(_) => "Not available here",
        };
        let _ = pages.send(json!({"answer": {"tile": tile, "ok": false, "why": why}}));
    }

    fn restart(&mut self) {
        self.copilot = Copilot::default();
        self.quantum = Memory::default();
        self.places = ContextWatch::default();
        self.life = LifeTracker::default();
        self.stale = StaleDetector::new();
        self.session += 1;
    }

    fn on_ask(&mut self, ask: Ask, pages: &UnboundedSender<Json>) {
        match ask {
            Ask::Everything => {
                let _ = pages.send(json!({"data": self.board.sent}));
            }
            Ask::Action {
                name,
                hold_ms,
                tile,
            } => self.act(&name, hold_ms, tile, pages),
            Ask::Switch { field, tile } => self.switch(&field, tile, pages),
            Ask::Brief => {
                if self.voice_on {
                    let line = self.copilot.briefing();
                    self.say(&line);
                }
            }
            Ask::Voice(on) => {
                let turned_on = on && !self.voice_on;
                self.voice_on = on;
                if turned_on {
                    self.say("Voice on.");
                } else if !on {
                    self.voice.hush();
                }
            }
            Ask::Demo(on) => {
                if on != self.demo.is_some() {
                    self.demo = on.then(|| Demo::new(Instant::now()));
                    self.restart();
                }
            }
        }
    }

    /// Takes the passphrase from the running game's own profile. It is never shown or logged.
    async fn find_game(&mut self) {
        if self.game.is_connected() {
            return;
        }
        let found = tokio::task::spawn_blocking(|| {
            if game_install::running_exe().is_none() {
                return Err(true);
            }
            game_install::lookup().map_err(|_| false)
        })
        .await;
        match found {
            Ok(Ok(found)) => {
                self.note = "Waiting for the game's telemetry";
                self.game.set_passphrase(Some(found.passphrase), &self.logger);
                self.game.start();
                self.game.reconnect_now();
            }
            Ok(Err(true)) => self.note = "Star Citizen is not running",
            _ => {
                // No passphrase in the game's profile: the service may still take us without one.
                self.note = "Turn on telemetry in the game's options";
                self.game.start();
            }
        }
    }
}

/// Runs until the pages are gone.
pub async fn run(mut asks: UnboundedReceiver<Ask>, pages: UnboundedSender<Json>) {
    let mut engine = Engine::new();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut look = tokio::time::interval(LOOK_AGAIN);
    loop {
        tokio::select! {
            ask = asks.recv() => match ask {
                Some(ask) => engine.on_ask(ask, &pages),
                None => return,
            },
            _ = look.tick() => engine.find_game().await,
            _ = tick.tick() => {
                let changes = engine.pass();
                if !changes.is_empty() && pages.send(json!({"data": changes})).is_err() {
                    return;
                }
            }
        }
    }
}
