//! Mark Deck on the desktop: live Star Citizen readings and game actions on tiles of any size, in
//! windows of their own, for a second monitor or a touchscreen. Unofficial; see the README.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod install;
mod store;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use engine::Ask;
use serde_json::{json, Value as Json};
use store::Store;
use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::monitor::MonitorHandle;
use tao::platform::windows::IconExtWindows as _;
use tao::window::{Fullscreen, Icon, Window, WindowBuilder, WindowId};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use wry::http::{header, Request, Response};
use wry::{WebContext, WebView, WebViewBuilder};

const HOME: &str = "http://deck.localhost/";
const SAVE_AFTER: Duration = Duration::from_millis(800);
const MAX_SOUND: usize = 12 * 1024 * 1024;

enum Ev {
    /// From the engine, for every window.
    Page(Json),
    /// From one window's page.
    Page1(WindowId, Json),
}

struct Deck {
    // Dropped before the window it lives in.
    view: WebView,
    window: Window,
    /// The key of its entry in the layout's `windows`.
    entry: u64,
    /// Whether the page has loaded and takes messages.
    ready: bool,
}

impl Deck {
    fn send(&self, message: &Json) {
        if self.ready {
            // JSON is JavaScript but for two line separators, which a string may hold.
            let text = message
                .to_string()
                .replace('\u{2028}', "\\u2028")
                .replace('\u{2029}', "\\u2029");
            let _ = self.view.evaluate_script(&format!("deck.on({text})"));
        }
    }
}

struct App {
    store: Arc<Store>,
    layout: Json,
    dirty: Option<Instant>,
    decks: HashMap<WindowId, Deck>,
    web: WebContext,
    proxy: EventLoopProxy<Ev>,
    asks: UnboundedSender<Ask>,
    closing: bool,
}

fn monitors(target: &EventLoopWindowTarget<Ev>) -> Vec<(MonitorHandle, Json)> {
    let primary = target.primary_monitor().and_then(|monitor| monitor.name());
    let mut all: Vec<MonitorHandle> = target.available_monitors().collect();
    all.sort_by_key(|monitor| (monitor.position().x, monitor.position().y));
    all.into_iter()
        .map(|monitor| {
            let (size, at) = (monitor.size(), monitor.position());
            let about = json!({
                "name": monitor.name(),
                "w": size.width, "h": size.height, "x": at.x, "y": at.y,
                "primary": monitor.name() == primary,
            });
            (monitor, about)
        })
        .collect()
}

fn serve(store: &Store, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path();
    let found: Option<(&str, Cow<'static, [u8]>)> = match path {
        "/" => Some(("text/html; charset=utf-8", include_bytes!("../ui/index.html").into())),
        "/app.js" => Some(("text/javascript; charset=utf-8", include_bytes!("../ui/app.js").into())),
        "/tiles.js" => Some(("text/javascript; charset=utf-8", include_bytes!("../ui/tiles.js").into())),
        "/app.css" => Some(("text/css; charset=utf-8", include_bytes!("../ui/app.css").into())),
        "/font.ttf" => Some((
            "font/ttf",
            include_bytes!("../../crates/sc-streamdeck/assets/fonts/SairaCondensed-SemiBold.ttf").into(),
        )),
        "/actions.json" => Some((
            "application/json",
            include_bytes!(concat!(env!("OUT_DIR"), "/actions.json")).into(),
        )),
        "/fields.json" => Some((
            "application/json",
            engine::catalog().to_string().into_bytes().into(),
        )),
        "/sound/boom" => Some((
            "audio/mpeg",
            include_bytes!("../../com.kabutopz.markdeck.sdPlugin/sounds/Vine Boom.mp3").into(),
        )),
        "/sound/clap" => Some((
            "audio/mpeg",
            include_bytes!("../../com.kabutopz.markdeck.sdPlugin/sounds/Applause.mp3").into(),
        )),
        _ => path.strip_prefix("/own/").and_then(|name| {
            let bytes = store.sound(&percent_decoded(name))?;
            Some(("application/octet-stream", bytes.into()))
        }),
    };
    let (status, kind, body) = found.map_or((404, "text/plain", Cow::Borrowed(&b""[..])), |(kind, body)| {
        (200, kind, body)
    });
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "no-store")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:",
        )
        .body(body)
        .unwrap_or_default()
}

fn percent_decoded(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let pair: Vec<u8> = bytes.by_ref().take(2).collect();
        let code = std::str::from_utf8(&pair)
            .ok()
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        out.extend(code);
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[allow(clippy::cast_possible_truncation)] // pixels
fn whole(entry: &Json, key: &str) -> Option<i32> {
    entry[key].as_f64().map(|value| value.round() as i32)
}

impl App {
    fn entries(&mut self) -> &mut Vec<Json> {
        if !self.layout["windows"].is_array() {
            self.layout["windows"] = json!([]);
        }
        self.layout["windows"].as_array_mut().expect("an array")
    }

    fn entry(&mut self, id: u64) -> Option<&mut Json> {
        self.entries().iter_mut().find(|entry| entry["id"] == id)
    }

    fn touch(&mut self) {
        self.dirty.get_or_insert_with(Instant::now);
    }

    fn save(&mut self) {
        self.dirty = None;
        if let Err(error) = self.store.save(&self.layout) {
            self.tell_all(&json!({"toast": format!("Could not save your layout: {error}")}));
        }
    }

    fn tell_all(&self, message: &Json) {
        for deck in self.decks.values() {
            deck.send(message);
        }
    }

    fn open(&mut self, target: &EventLoopWindowTarget<Ev>, entry: &Json) -> Result<(), String> {
        let screens = monitors(target);
        let scale = target.primary_monitor().map_or(1.0, |screen| screen.scale_factor());
        let start = |length: f64| (length * scale).round() as i32;
        let size = PhysicalSize::new(
            whole(entry, "w").unwrap_or_else(|| start(1180.0)).max(240),
            whole(entry, "h").unwrap_or_else(|| start(760.0)).max(160),
        );
        let mut builder = WindowBuilder::new()
            .with_title("Mark Deck")
            .with_background_color((9, 5, 16, 255))
            .with_inner_size(size)
            .with_min_inner_size(PhysicalSize::new(240, 160))
            .with_window_icon(Icon::from_resource(1, None).ok())
            .with_always_on_top(entry["top"] == true);
        // Only where a screen still is: a monitor may have gone since.
        if let (Some(x), Some(y)) = (whole(entry, "x"), whole(entry, "y")) {
            let on_screen = screens.iter().any(|(screen, _)| {
                let (at, area) = (screen.position(), screen.size());
                x + 80 > at.x
                    && x < at.x + area.width as i32 - 80
                    && y > at.y - 20
                    && y < at.y + area.height as i32 - 60
            });
            if on_screen {
                builder = builder.with_position(PhysicalPosition::new(x, y));
            }
        }
        let window = builder.build(target).map_err(|error| error.to_string())?;
        if entry["full"] == true {
            let screen = screens
                .into_iter()
                .find(|(_, about)| about["name"] == entry["monitor"])
                .map(|(screen, _)| screen);
            if screen.is_some() {
                window.set_fullscreen(Some(Fullscreen::Borderless(screen)));
            }
        }
        let id = window.id();
        let (proxy, store) = (self.proxy.clone(), Arc::clone(&self.store));
        let view = WebViewBuilder::new_with_web_context(&mut self.web)
            .with_custom_protocol("deck".into(), move |_, request| serve(&store, &request))
            .with_ipc_handler(move |request: Request<String>| {
                if let Ok(message) = serde_json::from_str(request.body()) {
                    let _ = proxy.send_event(Ev::Page1(id, message));
                }
            })
            // The page is our own and stays so.
            .with_navigation_handler(|url| url.starts_with(HOME))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_background_color((9, 5, 16, 255))
            .with_hotkeys_zoom(false)
            .with_autoplay(true)
            .with_devtools(cfg!(debug_assertions))
            .with_url(HOME)
            .build(&window)
            .map_err(|error| error.to_string())?;
        self.decks.insert(
            id,
            Deck {
                view,
                window,
                entry: entry["id"].as_u64().unwrap_or(0),
                ready: false,
            },
        );
        Ok(())
    }

    fn open_new(&mut self, target: &EventLoopWindowTarget<Ev>, seed: Json) {
        let id = self
            .entries()
            .iter()
            .filter_map(|entry| entry["id"].as_u64())
            .max()
            .unwrap_or(0)
            + 1;
        let mut entry = seed;
        entry["id"] = id.into();
        match self.open(target, &entry) {
            Ok(()) => {
                self.entries().push(entry);
                self.touch();
            }
            Err(error) => {
                if self.decks.is_empty() {
                    install::complain(&format!(
                        "Mark Deck could not open its window.\n\n{error}\n\nIt needs Microsoft Edge WebView2, which Windows 11 includes."
                    ));
                } else {
                    self.tell_all(&json!({"toast": format!("Could not open a window: {error}")}));
                }
            }
        }
    }

    /// Notes where a window is, so it opens there next time.
    fn note_place(&mut self, id: WindowId) {
        let Some(deck) = self.decks.get(&id) else {
            return;
        };
        let window = &deck.window;
        if !deck.ready || window.fullscreen().is_some() || window.is_minimized() || window.is_maximized() {
            return;
        }
        let (Ok(at), size, key) = (window.outer_position(), window.inner_size(), deck.entry) else {
            return;
        };
        if let Some(entry) = self.entry(key) {
            entry["x"] = at.x.into();
            entry["y"] = at.y.into();
            entry["w"] = size.width.into();
            entry["h"] = size.height.into();
            self.touch();
        }
    }

    fn hello(&mut self, target: &EventLoopWindowTarget<Ev>, id: WindowId) {
        let screens: Vec<Json> = monitors(target).into_iter().map(|(_, about)| about).collect();
        let sounds = self.store.sounds();
        let Some(deck) = self.decks.get_mut(&id) else {
            return;
        };
        deck.ready = true;
        let key = deck.entry;
        let me = self.entry(key).cloned().unwrap_or_default();
        let message = json!({
            "hello": {
                "pages": self.layout["pages"],
                "settings": self.layout["settings"],
                "me": me,
                "monitors": screens,
                "sounds": sounds,
                "version": env!("CARGO_PKG_VERSION"),
            }
        });
        if let Some(deck) = self.decks.get(&id) {
            deck.send(&message);
        }
        let _ = self.asks.send(Ask::Everything);
    }

    fn on_page(&mut self, target: &EventLoopWindowTarget<Ev>, id: WindowId, message: Json) {
        let text = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
        match message["do"].as_str().unwrap_or_default() {
            "ready" => self.hello(target, id),
            "save" => {
                for part in ["pages", "settings"] {
                    if !message[part].is_null() {
                        self.layout[part] = message[part].clone();
                    }
                }
                let news = json!({"layout": {
                    "pages": self.layout["pages"], "settings": self.layout["settings"],
                }});
                for (other, deck) in &self.decks {
                    if *other != id {
                        deck.send(&news);
                    }
                }
                self.touch();
            }
            "window" => self.change_window(target, id, &message["set"]),
            "place" => {
                if let Some(deck) = self.decks.get(&id) {
                    if let (Some(x), Some(y)) = (whole(&message, "x"), whole(&message, "y")) {
                        deck.window.set_outer_position(PhysicalPosition::new(x, y));
                    }
                    if let (Some(w), Some(h)) = (whole(&message, "w"), whole(&message, "h")) {
                        deck.window.set_inner_size(PhysicalSize::new(w, h));
                    }
                }
            }
            "focus" => {
                if let Some(deck) = self.decks.get(&id) {
                    let on = message["on"] == true;
                    deck.window.set_focusable(on);
                    if on && message["take"] == true {
                        deck.window.set_focus();
                    }
                }
            }
            "open" => {
                let page = message["page"].clone();
                self.open_new(target, json!({"page": page}));
            }
            "close" => self.close(id),
            "action" => {
                let hold_ms = message["hold"].as_u64().and_then(|ms| u32::try_from(ms).ok());
                let _ = self.asks.send(Ask::Action {
                    name: text("name"),
                    hold_ms,
                    tile: text("tile"),
                });
            }
            "switch" => {
                let _ = self.asks.send(Ask::Switch {
                    field: text("field"),
                    tile: text("tile"),
                });
            }
            "brief" => {
                let _ = self.asks.send(Ask::Brief);
            }
            "voice" => {
                let _ = self.asks.send(Ask::Voice(message["on"] == true));
            }
            "demo" => {
                let _ = self.asks.send(Ask::Demo(message["on"] == true));
            }
            "sound" => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(text("data"))
                    .ok()
                    .filter(|bytes| bytes.len() <= MAX_SOUND);
                let name = bytes.and_then(|bytes| self.store.add_sound(&text("name"), &bytes));
                let news = json!({"sounds": self.store.sounds(), "added": name, "tile": message["tile"]});
                self.tell_all(&news);
            }
            _ => {}
        }
    }

    fn change_window(&mut self, target: &EventLoopWindowTarget<Ev>, id: WindowId, set: &Json) {
        let Some(key) = self.decks.get(&id).map(|deck| deck.entry) else {
            return;
        };
        // A window that never moved has no place on record to come back to yet.
        self.note_place(id);
        let was = self.entry(key).cloned().unwrap_or_default();
        let window = &self.decks[&id].window;
        if let Some(top) = set["top"].as_bool() {
            window.set_always_on_top(top);
        }
        let screen = set["monitor"].as_str().and_then(|name| {
            monitors(target)
                .into_iter()
                .find(|(_, about)| about["name"] == name)
                .map(|(screen, _)| screen)
        });
        match (set["full"].as_bool(), screen) {
            (Some(true), screen) => {
                window.set_fullscreen(None);
                let screen = screen.or_else(|| window.current_monitor());
                window.set_fullscreen(Some(Fullscreen::Borderless(screen)));
            }
            (full, screen) => {
                if (full == Some(false) || screen.is_some()) && window.fullscreen().is_some() {
                    window.set_fullscreen(None);
                    // Back from a screen of another scale, the window is resized once more when
                    // Windows reports the new scale; its old place is set after that.
                    let proxy = self.proxy.clone();
                    let place = json!({"do": "place", "x": was["x"], "y": was["y"], "w": was["w"], "h": was["h"]});
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(250));
                        let _ = proxy.send_event(Ev::Page1(id, place));
                    });
                }
                if let Some(screen) = screen {
                    let (at, area, size) = (screen.position(), screen.size(), window.outer_size());
                    let middle = |start: i32, room: u32, used: u32| {
                        start + (room.saturating_sub(used) / 2) as i32
                    };
                    window.set_outer_position(PhysicalPosition::new(
                        middle(at.x, area.width, size.width),
                        middle(at.y, area.height, size.height),
                    ));
                }
            }
        }
        let monitor = window.current_monitor().and_then(|monitor| monitor.name());
        let full = window.fullscreen().is_some();
        let monitor = set["monitor"].as_str().map(str::to_owned).or(monitor);
        if let Some(entry) = self.entry(key) {
            if let (Some(entry), Some(set)) = (entry.as_object_mut(), set.as_object()) {
                entry.extend(set.clone());
            }
            entry["full"] = full.into();
            entry["monitor"] = monitor.into();
            let me = entry.clone();
            self.touch();
            if let Some(deck) = self.decks.get(&id) {
                deck.send(&json!({"me": me}));
            }
        }
    }

    fn close(&mut self, id: WindowId) {
        self.note_place(id);
        let last = self.decks.len() == 1;
        if let Some(deck) = self.decks.remove(&id) {
            // The last window is the one to open next time; any other was closed for good.
            if !last {
                self.entries().retain(|entry| entry["id"] != deck.entry);
            }
        }
        self.save();
        self.closing = last;
    }
}

fn main() {
    if std::env::args().any(|arg| arg == "--install") {
        install::install();
        return;
    }
    let Some(_only) = install::only_one() else {
        return;
    };
    let store = Arc::new(Store::open());
    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let (asks, asked) = unbounded_channel();
    let (pages, mut paged) = unbounded_channel();
    let proxy = event_loop.create_proxy();
    let engine_proxy = event_loop.create_proxy();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        runtime.block_on(async move {
            let forward = async {
                while let Some(message) = paged.recv().await {
                    if engine_proxy.send_event(Ev::Page(message)).is_err() {
                        break;
                    }
                }
            };
            tokio::join!(engine::run(asked, pages), forward);
        });
    });

    let mut app = App {
        layout: store.load(),
        web: WebContext::new(Some(store.folder().join("webview"))),
        store,
        dirty: None,
        decks: HashMap::new(),
        proxy,
        asks,
        closing: false,
    };
    event_loop.run(move |event, target, flow| {
        match event {
            Event::NewEvents(StartCause::Init) => {
                let entries = app.entries().clone();
                for entry in &entries {
                    if app.open(target, entry).is_err() {
                        let gone = entry["id"].clone();
                        app.entries().retain(|entry| entry["id"] != gone);
                    }
                }
                if app.decks.is_empty() {
                    app.open_new(target, json!({"auto": true}));
                }
                app.closing = app.decks.is_empty();
            }
            Event::UserEvent(Ev::Page(message)) => app.tell_all(&message),
            Event::UserEvent(Ev::Page1(id, message)) => app.on_page(target, id, message),
            Event::WindowEvent {
                event, window_id, ..
            } => match event {
                WindowEvent::CloseRequested => app.close(window_id),
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => app.note_place(window_id),
                _ => {}
            },
            _ => {}
        }
        if app.dirty.is_some_and(|since| since.elapsed() >= SAVE_AFTER) {
            app.save();
        }
        *flow = if app.closing {
            ControlFlow::Exit
        } else {
            app.dirty.map_or(ControlFlow::Wait, |since| {
                ControlFlow::WaitUntil(since + SAVE_AFTER)
            })
        };
    });
}
