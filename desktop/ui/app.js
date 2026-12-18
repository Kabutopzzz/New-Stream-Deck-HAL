'use strict';
// The page: shows one page of tiles, flashes them when something is lost, and lets the player edit.
// A game action leaves here only from a finger or a mouse on a tile, never because a reading changed.

const $ = (id) => document.getElementById(id);
const tell = (message) => window.ipc?.postMessage(JSON.stringify(message));
const copy = (value) => JSON.parse(JSON.stringify(value));
const fresh = () => Math.random().toString(36).slice(2, 10);

const CONFIRM_MS = 1200;
const FLASH_GAP = 400; // never more than two or three flashes a second
const HIT_WINDOW = 500;

const t = (kind, x, y, w, h, more = {}) => ({ id: fresh(), kind, x, y, w, h, ...more });
const read = (field, x, y, w, h, more) => t('reading', x, y, w, h, { field, ...more });
const act = (action, x, y, w = 1, h = 1, more) => t('button', x, y, w, h, { press: { do: 'action', action }, ...more });
const flip = (field, x, y, w = 1, h = 1) => t('switch', x, y, w, h, { field });
const noise = (sound, x, y) => t('sound', x, y, 1, 1, { press: { do: 'sound', sound } });
const goTo = (page, x, y) => t('page', x, y, 1, 1, { press: { do: 'page', page } });

function starterPages() {
  const work = (id, name, when, tiles) => ({
    id, name, when, cols: 8, rows: 5,
    tiles: [read('hull', 0, 0, 3, 1), read('shields', 3, 0, 3, 1), t('hal', 6, 0, 2, 1), ...tiles, flip('gear', 0, 4), flip('lights', 1, 4), act('v_set_flight_mode', 5, 4), goTo('flight', 6, 4), goTo('foot', 7, 4)],
  });
  return [
    { id: 'flight', name: 'Flight', when: 'ship', cols: 8, rows: 5, tiles: [
      read('hull', 0, 0, 3, 1), read('shields', 3, 0, 3, 1), t('hal', 6, 0, 2, 1),
      t('shields', 0, 1, 2, 2), read('speed', 2, 1, 2, 1, { visual: 'graph' }), read('boost_reserves', 4, 1, 2, 1), t('quantum', 6, 1, 2, 2),
      read('heading', 2, 2, 2, 1), read('alt', 4, 2, 1, 1), read('atmo_density', 5, 2, 1, 1),
      read('health', 0, 3, 3, 1), read('location', 3, 3, 2, 1), t('mission', 5, 3, 3, 1),
      read('master_mode', 0, 4, 1, 1, { press: { do: 'action', action: 'v_master_mode_cycle' } }),
      flip('gear', 1, 4), flip('lights', 2, 4), noise('boom', 3, 4), noise('clap', 4, 4), t('voice', 5, 4, 1, 1), goTo('ship', 6, 4), goTo('foot', 7, 4),
    ] },
    { id: 'ship', name: 'Ship', when: '', cols: 8, rows: 5, tiles: [
      flip('pwr_all', 0, 0, 2, 1), flip('pwr_shields', 2, 0, 2, 1), flip('pwr_engines', 4, 0, 2, 1), flip('pwr_weapons', 6, 0, 2, 1),
      read('h2_fuel', 0, 1, 3, 1), read('qt_fuel', 3, 1, 3, 1), read('g_current', 6, 1, 2, 1, { visual: 'ring' }),
      flip('gear', 0, 2), flip('lights', 1, 2), flip('doors_open', 2, 2), flip('doors_lock', 3, 2), act('v_flightready', 4, 2, 2, 1), act('v_atc_request', 6, 2, 2, 1),
      read('ann_pwr', 0, 3, 1, 1), read('ann_wpn', 1, 3, 1, 1), read('ann_thr', 2, 3, 1, 1), read('ann_shld', 3, 3, 1, 1), read('ann_cool', 4, 3, 1, 1), read('ann_qdrv', 5, 3, 1, 1), read('ann_hit', 6, 3, 1, 1), read('ann_misl', 7, 3, 1, 1),
      flip('vtol', 0, 4), act('v_invoke_ping', 1, 4), act('v_eject', 2, 4), act('v_self_destruct', 3, 4), t('voice', 4, 4, 1, 1), t('hal', 5, 4, 2, 1), goTo('flight', 7, 4),
    ] },
    { id: 'foot', name: 'On foot', when: 'foot', cols: 8, rows: 5, tiles: [
      read('health', 0, 0, 5, 1), t('hal', 5, 0, 3, 1),
      read('heart_rate', 0, 1, 3, 2), read('oxygen', 3, 1, 2, 2, { visual: 'ring' }), read('breathable', 5, 1, 1, 1), read('ext_temp', 6, 1, 1, 1), read('ambient_radiation', 7, 1, 1, 1), read('location', 5, 2, 3, 1),
      read('hunger', 0, 3, 2, 1), read('thirst', 2, 3, 2, 1), read('uec', 4, 3, 2, 1), read('crime_stat', 6, 3, 1, 1), t('voice', 7, 3, 1, 1),
      act('mobiglas', 0, 4), act('v_starmap', 1, 4), act('toggle_flashlight', 2, 4), act('toggleEquipHelmet', 3, 4), noise('boom', 4, 4), noise('clap', 5, 4), act('visor_wipe', 6, 4), goTo('flight', 7, 4),
    ] },
    work('mining', 'Mining', 'mining', [
      t('shields', 0, 1, 2, 2), act('v_toggle_mining_laser_type', 2, 1, 2, 1), act('v_mining_use_consumable1', 4, 1), act('v_mining_use_consumable2', 5, 1), act('v_mining_use_consumable3', 6, 1), act('v_jettison_volatile_cargo', 7, 1),
      read('speed', 2, 2, 3, 1, { visual: 'graph' }), read('radar_alt', 5, 2, 3, 1), t('mission', 0, 3, 4, 1), read('location', 4, 3, 4, 1), act('v_set_mining_mode', 2, 4), act('v_invoke_ping', 3, 4), noise('boom', 4, 4),
    ]),
    work('salvage', 'Salvage', 'salvage', [
      t('shields', 0, 1, 2, 2), act('v_salvage_focus_left', 2, 1), act('v_salvage_focus_all_heads', 3, 1), act('v_salvage_focus_right', 4, 1), act('v_salvage_decrease_beam_spacing', 5, 1), act('v_salvage_increase_beam_spacing', 6, 1), act('v_salvage_toggle_beam_spacing_axis', 7, 1),
      act('v_salvage_focus_fracture', 2, 2, 2, 1), act('v_salvage_focus_disintegrate', 4, 2, 2, 1), act('v_salvage_toggle_gimbal_mode', 6, 2, 2, 1), t('mission', 0, 3, 4, 1), read('location', 4, 3, 4, 1), act('v_set_salvage_mode', 2, 4), act('v_invoke_ping', 3, 4), noise('boom', 4, 4),
    ]),
    work('scanning', 'Scanning', 'scanning', [
      t('shields', 0, 1, 2, 2), act('v_invoke_ping', 2, 1, 2, 2), act('v_scanning_trigger_scan', 4, 1, 2, 2), read('heading', 6, 1, 2, 1), read('speed', 6, 2, 2, 1, { visual: 'graph' }),
      t('mission', 0, 3, 4, 1), read('location', 4, 3, 4, 1), act('v_set_scan_mode', 2, 4), t('voice', 3, 4, 1, 1), noise('boom', 4, 4),
    ]),
  ];
}

const state = {
  pages: [], settings: {}, me: {}, monitors: [], sounds: [], data: {}, page: null,
  editing: false, sel: null, drawer: null, undo: [], redo: [], views: new Map(), place: null,
};

const deck = window.deck = {
  fields: {}, actions: {},
  effects: () => state.settings.effects || 'full',
  voiceOn: () => state.settings.voice === true,
  pageName: (id) => state.pages.find((page) => page.id === id)?.name,
  on(message) {
    if (message.hello) hello(message.hello);
    if (message.data) onData(message.data);
    if (message.layout) onLayout(message.layout);
    if (message.me) { state.me = message.me; drawBar(); if (!$('menu').hidden) screenMenu(); }
    if (message.answer) onAnswer(message.answer);
    if (message.toast) toast(message.toast);
    if (message.sounds) onSounds(message);
  },
};

const page = () => state.pages.find((one) => one.id === state.page) || state.pages[0];
const tileOf = (id) => page()?.tiles.find((tile) => tile.id === id);

/* ---- Starting, saving ---------------------------------------------------------------------- */

async function start() {
  const [fields, actions] = await Promise.all(['/fields.json', '/actions.json'].map((url) => fetch(url).then((answer) => answer.json())));
  for (const field of fields) deck.fields[field.id] = field;
  for (const action of actions) deck.actions[action.name] = action;
  tell({ do: 'ready' });
}

function hello(news) {
  Object.assign(state, { me: news.me || {}, monitors: news.monitors, sounds: news.sounds, settings: news.settings || {} });
  if (Array.isArray(news.pages) && news.pages.length) state.pages = news.pages;
  else { state.pages = starterPages(); save(); }
  state.page = state.pages.some((one) => one.id === state.me.page) ? state.me.page : state.pages[0].id;
  if (state.settings.voice) tell({ do: 'voice', on: true });
  if (state.settings.demo) tell({ do: 'demo', on: true });
  focusRule();
  drawBar();
  draw();
}

let saving = 0;
function save() {
  clearTimeout(saving);
  saving = setTimeout(() => tell({ do: 'save', pages: state.pages, settings: state.settings }), 250);
}

function onLayout(news) {
  if (Array.isArray(news.pages)) state.pages = news.pages;
  state.settings = news.settings || {};
  if (!page()) return;
  if (!state.pages.some((one) => one.id === state.page)) state.page = state.pages[0].id;
  drawBar();
  draw();
  panel();
}

/** Remembers the page as it is, so the change about to happen can be undone. */
function remember() {
  state.undo.push(JSON.stringify(state.pages));
  if (state.undo.length > 60) state.undo.shift();
  state.redo.length = 0;
}
function travel(from, to) {
  if (!from.length) return;
  to.push(JSON.stringify(state.pages));
  state.pages = JSON.parse(from.pop());
  if (!state.pages.some((one) => one.id === state.page)) state.page = state.pages[0].id;
  state.sel = null;
  changed();
}
function changed() { save(); drawBar(); draw(); panel(); }

/** While playing, a touch must not take the keyboard from the game; while editing, typing needs it. */
function focusRule(take = false) {
  const typing = state.editing || !$('menu').hidden;
  tell({ do: 'focus', on: typing || state.settings.focus === true, take });
}

/* ---- The bar ------------------------------------------------------------------------------- */

function drawBar() {
  document.body.classList.toggle('full', state.me.full === true);
  document.body.classList.toggle('editing', state.editing);
  document.body.classList.toggle('side', state.editing);
  document.body.classList.toggle('calm', deck.effects() === 'calm');
  document.body.classList.toggle('still', deck.effects() === 'off');
  $('b-edit').textContent = state.editing ? 'Done' : 'Edit';
  $('b-edit').classList.toggle('on', state.editing);
  $('tabs').replaceChildren(...state.pages.map((one) => {
    const tab = document.createElement('button');
    tab.type = 'button';
    tab.textContent = one.name;
    tab.classList.toggle('on', one.id === page().id);
    tab.onclick = () => show(one.id);
    return tab;
  }));
  const status = state.data['@status'];
  $('status').className = status?.k || '';
  $('status').lastElementChild.textContent = status?.text || '';
  $('status').title = status?.text || '';
}

function show(id) {
  if (!state.pages.some((one) => one.id === id)) return;
  state.page = id;
  state.sel = null;
  state.me.page = id;
  tell({ do: 'window', set: { page: id } });
  drawBar();
  draw();
  panel();
}

function toast(text) {
  $('toast').textContent = text;
  $('toast').hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { $('toast').hidden = true; }, 3500);
}

/* ---- Drawing ------------------------------------------------------------------------------- */

function place(el, box, one = page()) {
  el.style.left = `${(box.x / one.cols) * 100}%`;
  el.style.top = `${(box.y / one.rows) * 100}%`;
  el.style.width = `${(box.w / one.cols) * 100}%`;
  el.style.height = `${(box.h / one.rows) * 100}%`;
}

/** What a press on the tile does. */
function pressOf(tile) {
  const fixed = { switch: { do: 'switch' }, hal: { do: 'brief' }, voice: { do: 'voice' } }[tile.kind];
  const press = tile.press?.do && tile.press.do !== 'none' ? tile.press : fixed;
  return press || null;
}

function draw() {
  const one = page(), grid = $('grid');
  grid.style.setProperty('--cols', one.cols);
  grid.style.setProperty('--rows', one.rows);
  state.views.clear();
  grid.replaceChildren();
  for (const tile of one.tiles) {
    const el = document.createElement('div');
    el.className = `tile k-${tile.kind}`;
    el.dataset.id = tile.id;
    if (tile.color) el.style.setProperty('--accent', tile.color);
    if (pressOf(tile)) {
      el.classList.add('press');
      el.setAttribute('role', 'button');
    }
    el.classList.toggle('sel', tile.id === state.sel);
    el.innerHTML = '<div class="face"></div><div class="grip e"></div><div class="grip s"></div><div class="grip se"></div>';
    place(el, tile, one);
    grid.append(el);
    const view = (KINDS[tile.kind] || KINDS.reading)(tile, el, deck);
    Object.assign(view, { tile, el, mark: null, flashed: 0 });
    view.update(state.data);
    state.views.set(tile.id, view);
  }
  if (!one.tiles.length) {
    grid.insertAdjacentHTML('beforeend', '<div id="empty">This page is empty.<br>Press Edit, then Add a tile.</div>');
  }
}

let resized = 0;
addEventListener('resize', () => { clearTimeout(resized); resized = setTimeout(draw, 120); });

function frames(time) {
  for (const view of state.views.values()) view.frame?.(time);
  requestAnimationFrame(frames);
}
requestAnimationFrame(frames);

/* ---- Readings, hits ------------------------------------------------------------------------ */

const vitals = { health: null, hull: null };

function onData(news) {
  const before = state.data['@session'];
  Object.assign(state.data, news);
  const data = state.data;
  if (data['@session'] !== before) {
    // Another ship, a respawn or a new connection: nothing is comparable with what was.
    for (const view of state.views.values()) view.mark = null;
    vitals.health = vitals.hull = null;
  }
  if (news['@status']) drawBar();
  for (const view of state.views.values()) {
    view.update(data);
    watch(view, data);
  }
  watchAll(data);
  if ('@place' in news) follow(data['@place']);
}

/** The loss since `mark`, once it is worth showing. A slow drain never adds up to a hit. */
function lost(mark, n, full) {
  const now = performance.now();
  if (n == null) return { mark: null };
  if (!mark || n > mark.n || now - mark.at > HIT_WINDOW) return { mark: { n, at: now }, gain: mark && n - mark.n >= full * 0.04 };
  if (mark.n - n >= full * 0.01) return { mark: { n, at: now }, loss: mark.n - n };
  return { mark };
}

function watch(view, data) {
  const { tile } = view;
  if (tile.kind !== 'reading' || !tile.field) return;
  const style = tile.drop || (VITAL.has(tile.field) ? 'shake' : 'none');
  if (style === 'none') return;
  if (isShield(tile.field) && !data['@held']) { view.mark = null; return; }
  const now = data[tile.field];
  const full = tile.max ?? now?.m ?? RANGES[tile.field]?.[1] ?? 100;
  const { mark, loss, gain } = lost(view.mark, now?.n, full);
  view.mark = mark;
  if (loss) hurt(view, loss, style);
  else if (gain && VITAL.has(tile.field) && deck.effects() === 'full') {
    view.el.querySelector('.face').animate([{ boxShadow: 'inset 0 0 70px #3ddc6bcc' }, { boxShadow: 'inset 0 0 0 #3ddc6b00' }], 600);
  }
}

/** Flashes a tile red, shakes it and lets the number lost float off. */
function hurt(view, loss, style) {
  const effects = deck.effects(), time = performance.now();
  if (effects === 'off' || time - view.flashed < FLASH_GAP) return;
  view.flashed = time;
  const face = view.el.querySelector('.face');
  face.animate([{ backgroundColor: '#ff2444', boxShadow: 'inset 0 0 90px #ff2444', borderColor: '#fff' }, { boxShadow: 'inset 0 0 0 #ff244400' }], { duration: effects === 'calm' ? 700 : 420, easing: 'ease-out' });
  if (effects !== 'full' || style !== 'shake') return;
  view.el.animate([0, -7, 6, -4, 3, 0].map((x) => ({ transform: `translateX(${x}px)` })), 300);
  const pop = document.createElement('div');
  pop.className = 'pop';
  pop.textContent = `-${Math.max(1, Math.round(loss))}`;
  view.el.append(pop);
  pop.animate([{ transform: 'translateY(0) scale(1.3)', opacity: 1 }, { transform: 'translateY(-130%)', opacity: 0 }], { duration: 1000, easing: 'ease-out' }).onfinish = () => pop.remove();
}

/** The edges of the whole window: red on a hit to you or the hull, pulsing while it is critical. */
function watchAll(data) {
  let worst = 0, alert = false;
  const aboard = data['@place'] !== 'foot';
  for (const id of ['health', 'hull']) {
    const { mark, loss } = lost(vitals[id], data[id]?.n, 100);
    vitals[id] = mark;
    if (loss) worst = Math.max(worst, loss);
    if (data[id]?.n != null && data[id].n <= 20 && (id === 'health' || aboard)) alert = true;
  }
  const live = ['live', 'demo'].includes(data['@status']?.k);
  document.body.classList.toggle('alert', alert && live && !data['@dead'] && deck.effects() !== 'off');
  document.body.classList.toggle('dead', data['@dead'] === true);
  if (worst && deck.effects() === 'full' && performance.now() - (watchAll.at || 0) > FLASH_GAP) {
    watchAll.at = performance.now();
    $('veil').animate([{ opacity: Math.min(1, 0.45 + worst / 30) }, { opacity: 0 }], { duration: 550, easing: 'ease-out' });
  }
  const missile = data['@hal']?.topic === 'Missile';
  $('banner').hidden = !missile || deck.effects() === 'off';
  if (missile) $('banner').textContent = 'MISSILE INBOUND';
}

/** Turns to the page made for where the player now is. */
function follow(where) {
  if (where === state.place) return;
  const known = state.place;
  state.place = where;
  if (state.editing || state.me.auto === false || where === 'unknown') return;
  const ship = ['gunner', 'mining', 'salvage', 'scanning'].includes(where);
  const next = state.pages.find((one) => one.when === where) || (ship && state.pages.find((one) => one.when === 'ship'));
  if (next && next.id !== state.page && (known !== null || state.me.auto)) show(next.id);
}

/* ---- Pressing ------------------------------------------------------------------------------ */

const audio = new Map();
function play(name, volume = 1) {
  if (!name) return;
  const url = name.startsWith('own:') ? `/own/${encodeURIComponent(name.slice(4))}` : `/sound/${name}`;
  let player = audio.get(name);
  if (!player) audio.set(name, player = new Audio(url));
  player.volume = clamp(volume, 0, 1);
  player.currentTime = 0;
  player.play().catch(() => toast('That sound could not be played.'));
}

function fire(tile) {
  const press = pressOf(tile);
  if (!press) return;
  switch (press.do) {
    case 'action':
      if (press.action) tell({ do: 'action', name: press.action, hold: press.hold || null, tile: tile.id });
      break;
    case 'switch': tell({ do: 'switch', field: tile.field, tile: tile.id }); break;
    case 'page': show(press.page); break;
    case 'sound': play(press.sound, tile.volume); break;
    case 'brief':
      if (deck.voiceOn()) tell({ do: 'brief' });
      else toast("HAL's voice is off. Turn it on in Settings or with a HAL voice tile.");
      break;
    case 'voice': setVoice(!deck.voiceOn()); break;
  }
}

function onAnswer({ tile, ok, why }) {
  const view = state.views.get(tile);
  if (!view) return;
  const color = ok ? '#3ddc6b' : '#ff3350';
  view.el.querySelector('.face').animate([{ borderColor: color, boxShadow: `inset 0 0 50px ${color}` }, {}], 500);
  if (!why) return;
  view.el.querySelector('.why')?.remove();
  const note = document.createElement('div');
  note.className = 'why';
  note.textContent = why;
  view.el.querySelector('.face').append(note);
  setTimeout(() => note.remove(), 2200);
}

function setVoice(on) {
  state.settings.voice = on;
  tell({ do: 'voice', on });
  save();
  for (const view of state.views.values()) view.update(state.data);
}

let touch = null;
$('stage').addEventListener('pointerdown', (event) => {
  if (!event.isTrusted || event.button !== 0 || touch) return;
  closeMenu();
  const el = event.target.closest('.tile');
  if (state.editing) { grab(event, el); return; }
  const tile = el && tileOf(el.dataset.id);
  touch = { id: event.pointerId, x: event.clientX, y: event.clientY, el, tile };
  $('stage').setPointerCapture(event.pointerId);
  const press = tile && pressOf(tile);
  if (!press) return;
  el.classList.add('down');
  const risky = press.do === 'action' && deck.actions[press.action]?.confirm;
  if (tile.confirm ?? risky) {
    const bar = document.createElement('div');
    bar.className = 'hold';
    el.querySelector('.face').append(bar);
    bar.animate([{ transform: 'scaleX(0)' }, { transform: 'scaleX(1)' }], CONFIRM_MS);
    touch.bar = bar;
    touch.timer = setTimeout(() => { const held = tile; letGo(); fire(held); }, CONFIRM_MS);
  }
});
function letGo() {
  if (!touch) return;
  clearTimeout(touch.timer);
  touch.bar?.remove();
  touch.el?.classList.remove('down');
  touch = null;
}
$('stage').addEventListener('pointerup', (event) => {
  if (!touch || touch.id !== event.pointerId || state.editing) return;
  const { x, y, tile, bar } = touch;
  const dx = event.clientX - x, dy = event.clientY - y;
  letGo();
  if (Math.abs(dx) > 90 && Math.abs(dx) > 2 * Math.abs(dy)) {
    const at = state.pages.indexOf(page());
    show(state.pages[(at + (dx < 0 ? 1 : -1) + state.pages.length) % state.pages.length].id);
    return;
  }
  if (Math.hypot(dx, dy) > 24 || !tile) return;
  if (bar) toast('Hold it down to confirm.');
  else fire(tile);
});
$('stage').addEventListener('pointercancel', letGo);
addEventListener('contextmenu', (event) => event.preventDefault());

/* ---- Editing: moving and stretching -------------------------------------------------------- */

const overlaps = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
const inside = (box, one) => box.x >= 0 && box.y >= 0 && box.x + box.w <= one.cols && box.y + box.h <= one.rows;
const blockers = (box, one, except) => one.tiles.filter((tile) => !except.includes(tile.id) && overlaps(box, tile));

function freeSpot(one, w, h) {
  for (let y = 0; y + h <= one.rows; y++) {
    for (let x = 0; x + w <= one.cols; x++) if (!blockers({ x, y, w, h }, one, []).length) return { x, y };
  }
  return null;
}

function grab(event, el) {
  if (!el) { select(null); return; }
  const tile = tileOf(el.dataset.id), one = page(), grip = event.target.closest('.grip');
  if (tile.id !== state.sel) select(tile.id);
  const view = state.views.get(tile.id).el;
  const cell = { w: $('grid').clientWidth / one.cols, h: $('grid').clientHeight / one.rows };
  const from = { x: tile.x, y: tile.y, w: tile.w, h: tile.h };
  let to = from, ok = true, swap = null;
  const move = (now) => {
    const dx = Math.round((now.clientX - event.clientX) / cell.w), dy = Math.round((now.clientY - event.clientY) / cell.h);
    if (grip) {
      const wide = !grip.classList.contains('s'), tall = !grip.classList.contains('e');
      const next = { ...from, w: clamp(from.w + (wide ? dx : 0), 1, one.cols - from.x), h: clamp(from.h + (tall ? dy : 0), 1, one.rows - from.y) };
      // It stretches as far as its neighbours let it.
      if (!blockers(next, one, [tile.id]).length) to = next;
      else if (!blockers({ ...next, h: to.h }, one, [tile.id]).length) to = { ...next, h: to.h };
      else if (!blockers({ ...next, w: to.w }, one, [tile.id]).length) to = { ...next, w: to.w };
    } else {
      to = { ...from, x: clamp(from.x + dx, 0, one.cols - from.w), y: clamp(from.y + dy, 0, one.rows - from.h) };
      const hit = blockers(to, one, [tile.id]);
      swap = hit.length === 1 && hit[0].w === from.w && hit[0].h === from.h ? hit[0] : null;
      if (swap) to = { ...to, x: swap.x, y: swap.y };
      ok = !hit.length || !!swap;
    }
    view.classList.add('moving');
    view.classList.toggle('nogo', !ok);
    place(view, to, one);
  };
  const done = (end) => {
    removeEventListener('pointermove', move);
    removeEventListener('pointerup', done);
    removeEventListener('pointercancel', done);
    view.classList.remove('moving', 'nogo');
    if (end.type === 'pointercancel' || !ok || JSON.stringify(to) === JSON.stringify(from)) {
      place(view, from, one);
      if (!ok) toast('There is no room there. Move the other tile first.');
      return;
    }
    remember();
    if (swap) Object.assign(swap, { x: from.x, y: from.y });
    Object.assign(tile, to);
    changed();
  };
  addEventListener('pointermove', move);
  addEventListener('pointerup', done);
  addEventListener('pointercancel', done);
}

function select(id) {
  state.sel = id;
  state.drawer = null;
  for (const view of state.views.values()) view.el.classList.toggle('sel', view.tile.id === id);
  panel();
}

function edit(on) {
  state.editing = on;
  state.sel = null;
  state.drawer = null;
  closeMenu();
  focusRule(on);
  drawBar();
  draw();
  panel();
}

/* ---- Editing: the side panel --------------------------------------------------------------- */

const KIND_NAMES = {
  reading: 'A reading (health, speed…)', switch: 'A switch (gear, lights…)', button: 'A game button', sound: 'A sound',
  shields: 'Shield map', quantum: 'Quantum drive', hal: 'HAL', voice: 'HAL voice on/off', mission: 'Mission', page: 'Go to a page',
};
const WHEN = { '': 'Never by itself', ship: 'I am flying', foot: 'I am on foot', gunner: 'I am in a turret', mining: 'I am mining', salvage: 'I am salvaging', scanning: 'I am scanning' };
const options = (pairs, value) => pairs.map(([key, name]) => `<option value="${esc(key)}"${String(key) === String(value ?? '') ? ' selected' : ''}>${esc(name)}</option>`).join('');
const groups = (map, value) => Object.entries(map).map(([name, pairs]) => `<optgroup label="${esc(name)}">${options(pairs, value)}</optgroup>`).join('');

function fieldGroup(field) {
  const id = field.id;
  if (id.startsWith('ann_')) return 'Warning lights';
  if (/^(health|oxygen|hunger|thirst|body_temp|heart_rate|intoxication|gravity|pressure|ext_temp|ambient|breathable)/.test(id)) return 'You';
  if (/^(uec|crime|player|location|jurisdiction|armistice|locomotion|crew|seat|operator)/.test(id)) return 'Place and status';
  if (/^(shield|hull|pwr_|veh_|doors|lights|light_amp|turret)/.test(id)) return 'Ship';
  if (id.startsWith('wpn_')) return 'Weapons';
  if (id.startsWith('ff_')) return 'Force feedback';
  if (/^(fps|frame|main_ms|render|gpu|vram|ping|packet|server)/.test(id)) return 'Game performance';
  return 'Flight';
}
function grouped(list, groupOf, pair) {
  const out = {};
  for (const item of list) (out[groupOf(item)] ??= []).push(pair(item));
  return out;
}
const fieldChoices = (only) => grouped(Object.values(deck.fields).filter(only), fieldGroup, (field) => [field.id, field.name]);
const actionName = (action) => `${action.label}  (${action.name.replace(/^v_/, '').replaceAll('_', ' ')})`;
const actionChoices = () => grouped(Object.values(deck.actions), (action) => action.category || 'Other', (action) => [action.name, actionName(action)]);
const soundChoices = () => [['boom', 'Boom'], ['clap', 'Clap'], ...state.sounds.map((name) => [`own:${name}`, name])];

function panel() {
  const box = $('panel');
  box.hidden = !state.editing;
  if (!state.editing) return;
  const at = box.scrollTop;
  if (state.drawer === 'add') addPanel(box);
  else if (tileOf(state.sel)) tilePanel(box, tileOf(state.sel));
  else pagePanel(box);
  box.scrollTop = at;
}

/** Wires a control to a change that can be undone. */
function bind(box, selector, apply, event = 'change') {
  const el = box.querySelector(selector);
  if (el) el.addEventListener(event, () => { remember(); apply(el.type === 'checkbox' ? el.checked : el.value); changed(); });
}
const click = (box, selector, run) => box.querySelector(selector)?.addEventListener('click', run);
const asNumber = (text) => (text.trim() === '' || !Number.isFinite(Number(text)) ? null : Number(text));

function tilePanel(box, tile) {
  const field = deck.fields[tile.field], press = tile.press || {}, one = page();
  const numeric = tile.kind === 'reading' && field && !['Enum', 'Bool'].includes(field.kind);
  const own = ['button', 'sound', 'page'].includes(tile.kind), fixed = ['switch', 'voice'].includes(tile.kind);
  const does = own ? { button: 'action', sound: 'sound', page: 'page' }[tile.kind] : press.do || 'none';
  const limit = (list, k) => (list?.[k] ?? '');
  const low = tile.low || field?.low || [], high = tile.high || field?.high || [];
  const action = deck.actions[press.action];
  box.innerHTML = `<h2>This tile</h2>
    <label>What it is<select id="p-kind">${options(Object.entries(KIND_NAMES), tile.kind)}</select></label>
    ${tile.kind === 'reading' ? `<label>Shows<select id="p-field"><option value="">Pick one…</option>${groups(fieldChoices(() => true), tile.field)}</select></label>` : ''}
    ${tile.kind === 'switch' ? `<label>Switches<select id="p-field"><option value="">Pick one…</option>${groups(fieldChoices((one) => one.switch), tile.field)}</select></label>` : ''}
    <label>Name on the tile<input id="p-label" maxlength="40" value="${esc(tile.label || '')}" placeholder="Automatic"></label>
    <div class="row"><label>Wide<input id="p-w" type="number" min="1" max="${one.cols}" value="${tile.w}"></label><label>Tall<input id="p-h" type="number" min="1" max="${one.rows}" value="${tile.h}"></label></div>
    ${numeric ? `<label>Look<select id="p-visual">${options([['auto', 'Automatic'], ['bar', 'Long bar'], ['fill', 'Fills up'], ['ring', 'Ring'], ['graph', 'Line over time'], ['pulse', 'Heartbeat'], ['compass', 'Compass'], ['number', 'Just the number']], tile.visual || 'auto')}</select></label>` : ''}
    <label>Colour<br><input id="p-color" type="color" value="${esc(tile.color || '#a45cff')}"><button id="p-uncolor" type="button">Purple again</button></label>
    ${numeric ? `<h3>Warnings</h3>
      <div class="row"><label>Amber at or below<input id="p-low0" value="${limit(low, 0)}" inputmode="decimal"></label><label>Red at or below<input id="p-low1" value="${limit(low, 1)}" inputmode="decimal"></label></div>
      <div class="row"><label>Amber at or above<input id="p-high0" value="${limit(high, 0)}" inputmode="decimal"></label><label>Red at or above<input id="p-high1" value="${limit(high, 1)}" inputmode="decimal"></label></div>
      <label>When it drops<select id="p-drop">${options([['shake', 'Flash red and shake'], ['flash', 'Flash red'], ['none', 'Nothing']], tile.drop || (VITAL.has(tile.field) ? 'shake' : 'none'))}</select></label>
      <button id="p-test" type="button">Try the hit effect</button>` : ''}
    ${fixed ? '' : `<h3>When I click it</h3>
      ${own ? '' : `<label>It does<select id="p-do">${options([['none', tile.kind === 'hal' ? 'HAL tells me how I am doing' : 'Nothing'], ['action', 'A game action'], ['page', 'Opens a page'], ['sound', 'Plays a sound'], ...(tile.kind === 'hal' ? [] : [['brief', 'HAL tells me how I am doing']])], does)}</select></label>`}
      ${does === 'action' ? `<label>Action<select id="p-action"><option value="">Pick one…</option>${groups(actionChoices(), press.action)}</select></label>
        <label class="check"><input id="p-confirm" type="checkbox"${tile.confirm ?? action?.confirm ? ' checked' : ''}>Hold down to confirm</label>
        ${action?.holdable ? `<label>Keep the key held for (milliseconds)<input id="p-hold" inputmode="numeric" value="${press.hold || ''}" placeholder="Just a tap"></label>` : ''}` : ''}
      ${does === 'page' ? `<label>Page<select id="p-page"><option value="">Pick one…</option>${options(state.pages.map((one) => [one.id, one.name]), press.page)}</select></label>` : ''}
      ${does === 'sound' ? `<label>Sound<select id="p-sound"><option value="">Pick one…</option>${options(soundChoices(), press.sound)}</select></label>
        <label>Or add your own<input id="p-file" type="file" accept=".mp3,.wav,.ogg,.m4a,.flac"></label>
        <label>Volume<input id="p-volume" type="range" min="0" max="1" step="0.05" value="${tile.volume ?? 1}"></label>
        <button id="p-play" type="button">Play it</button>` : ''}`}
    <h3></h3><div class="row"><button id="p-copy" type="button">Copy</button><button id="p-delete" type="button" class="danger">Remove</button></div>
    <p><button id="p-back" type="button">Back to the page</button></p>`;
  const setPress = (change) => { tile.press = { ...tile.press, do: does, ...change }; };
  bind(box, '#p-kind', (kind) => {
    tile.kind = kind;
    const start = { button: { do: 'action' }, sound: { do: 'sound', sound: 'boom' }, page: { do: 'page' } }[kind];
    if (start || fixed || own) tile.press = start;
    if (kind === 'switch' && !deck.fields[tile.field]?.switch) tile.field = 'lights';
    if (kind === 'reading' && !tile.field) tile.field = 'health';
    if (!tile.press) delete tile.press;
  });
  bind(box, '#p-field', (id) => { tile.field = id; for (const key of ['low', 'high', 'drop', 'visual']) delete tile[key]; });
  bind(box, '#p-label', (text) => { if (text.trim()) tile.label = text.trim(); else delete tile.label; });
  const size = (key) => (value) => {
    const next = { ...tile, [key]: clamp(Math.round(Number(value) || 1), 1, key === 'w' ? one.cols : one.rows) };
    if (!inside(next, one) || blockers(next, one, [tile.id]).length) toast('There is no room for that size here.');
    else tile[key] = next[key];
  };
  bind(box, '#p-w', size('w'));
  bind(box, '#p-h', size('h'));
  bind(box, '#p-visual', (value) => { tile.visual = value; });
  bind(box, '#p-color', (value) => { tile.color = value; });
  bind(box, '#p-uncolor', () => { delete tile.color; }, 'click');
  for (const [side, from] of [['low', low], ['high', high]]) {
    for (const k of [0, 1]) bind(box, `#p-${side}${k}`, (text) => { const list = [from[0] ?? null, from[1] ?? null, from[2] ?? null]; list[k] = asNumber(text); tile[side] = list; });
  }
  bind(box, '#p-drop', (value) => { tile.drop = value; });
  click(box, '#p-test', () => {
    const view = state.views.get(tile.id);
    view.flashed = 0;
    if (deck.effects() === 'off') toast('Effects are off in Settings.');
    hurt(view, 12, tile.drop || 'shake');
  });
  bind(box, '#p-do', (value) => { tile.press = { do: value }; });
  bind(box, '#p-action', (name) => { setPress({ action: name, hold: undefined }); delete tile.confirm; });
  bind(box, '#p-confirm', (on) => { tile.confirm = on; });
  bind(box, '#p-hold', (text) => { const ms = asNumber(text); setPress({ hold: ms ? clamp(Math.round(ms), 50, 5000) : undefined }); });
  bind(box, '#p-page', (id) => setPress({ page: id }));
  bind(box, '#p-sound', (name) => setPress({ sound: name }));
  bind(box, '#p-volume', (value) => { tile.volume = Number(value); });
  click(box, '#p-play', () => play(tile.press?.sound, tile.volume));
  box.querySelector('#p-file')?.addEventListener('change', (event) => addSound(event.target.files[0], tile.id));
  click(box, '#p-copy', () => {
    const spot = freeSpot(one, tile.w, tile.h);
    if (!spot) { toast('There is no free space this size on the page.'); return; }
    remember();
    const twin = { ...copy(tile), id: fresh(), ...spot };
    one.tiles.push(twin);
    state.sel = twin.id;
    changed();
  });
  click(box, '#p-delete', removeSelected);
  click(box, '#p-back', () => select(null));
}

function removeSelected() {
  if (!tileOf(state.sel)) return;
  remember();
  page().tiles = page().tiles.filter((tile) => tile.id !== state.sel);
  state.sel = null;
  changed();
}

function addSound(file, tile) {
  if (!file) return;
  if (file.size > 12 * 1024 * 1024) { toast('That file is too big. Keep it under 12 MB.'); return; }
  const reader = new FileReader();
  reader.onload = () => tell({ do: 'sound', name: file.name, data: String(reader.result).split(',')[1] || '', tile });
  reader.readAsDataURL(file);
}
function onSounds(news) {
  state.sounds = news.sounds;
  const tile = tileOf(news.tile);
  if (state.editing && tile) {
    if (!news.added) { toast('That sound could not be added.'); return; }
    remember();
    audio.delete(`own:${news.added}`);
    tile.press = { do: 'sound', sound: `own:${news.added}` };
    changed();
  }
}

function pagePanel(box) {
  const one = page(), at = state.pages.indexOf(one);
  box.innerHTML = `<h2>This page</h2>
    <p>Drag a tile to move it. Pull its edge or corner to stretch it. Click one to change it.</p>
    <p><button id="g-add" type="button" class="on">Add a tile</button></p>
    <div class="row"><button id="g-undo" type="button"${state.undo.length ? '' : ' disabled'}>Undo</button><button id="g-redo" type="button"${state.redo.length ? '' : ' disabled'}>Redo</button></div>
    <label>Name<input id="g-name" maxlength="30" value="${esc(one.name)}"></label>
    <div class="row"><label>Blocks across<input id="g-cols" type="number" min="1" max="24" value="${one.cols}"></label><label>Blocks down<input id="g-rows" type="number" min="1" max="16" value="${one.rows}"></label></div>
    <label>Opens by itself when<select id="g-when">${options(Object.entries(WHEN), one.when || '')}</select></label>
    <h3>All pages</h3>
    <div class="row"><button id="g-left" type="button"${at ? '' : ' disabled'}>Move left</button><button id="g-right" type="button"${at < state.pages.length - 1 ? '' : ' disabled'}>Move right</button></div>
    <p><button id="g-new" type="button">New page</button> <button id="g-copy" type="button">Copy page</button></p>
    <p><button id="g-delete" type="button" class="danger"${state.pages.length > 1 ? '' : ' disabled'}>Delete page</button> <button id="g-reset" type="button">Starter pages</button></p>`;
  click(box, '#g-add', () => { state.drawer = 'add'; panel(); });
  click(box, '#g-undo', () => travel(state.undo, state.redo));
  click(box, '#g-redo', () => travel(state.redo, state.undo));
  bind(box, '#g-name', (text) => { one.name = text.trim() || one.name; });
  const grid = (key, most) => (value) => {
    const size = clamp(Math.round(Number(value) || 1), 1, most);
    const used = Math.max(1, ...one.tiles.map((tile) => (key === 'cols' ? tile.x + tile.w : tile.y + tile.h)));
    if (size < used) toast('Tiles are in the way. Move or shrink them first.');
    one[key] = Math.max(size, used);
  };
  bind(box, '#g-cols', grid('cols', 24));
  bind(box, '#g-rows', grid('rows', 16));
  bind(box, '#g-when', (value) => { for (const other of state.pages) if (value && other.when === value) other.when = ''; one.when = value; });
  const shift = (by) => () => { remember(); state.pages.splice(at, 1); state.pages.splice(at + by, 0, one); changed(); };
  click(box, '#g-left', shift(-1));
  click(box, '#g-right', shift(1));
  const add = (made) => { remember(); state.pages.splice(at + 1, 0, made); save(); show(made.id); };
  click(box, '#g-new', () => add({ id: fresh(), name: 'New page', when: '', cols: one.cols, rows: one.rows, tiles: [] }));
  click(box, '#g-copy', () => add({ ...copy(one), id: fresh(), when: '', name: `${one.name} 2`, tiles: one.tiles.map((tile) => ({ ...copy(tile), id: fresh() })) }));
  click(box, '#g-delete', () => {
    remember();
    state.pages.splice(at, 1);
    save();
    show(state.pages[Math.max(0, at - 1)].id);
    toast('Page deleted. Undo brings it back.');
  });
  click(box, '#g-reset', () => {
    remember();
    const starters = starterPages();
    // The player's own pages stay, after the starters.
    const ids = new Set(starters.map((starter) => starter.id));
    for (const other of state.pages) if (!ids.has(other.id) && other.when) other.when = '';
    state.pages = [...starters, ...state.pages.filter((other) => !ids.has(other.id))];
    save();
    show(state.pages[0].id);
    toast('Starter pages are back. Undo brings your version back.');
  });
}

function addPanel(box) {
  const items = [
    ['Special', ['shields', 'quantum', 'hal', 'voice', 'mission', 'sound', 'page'].map((kind) => ({ name: KIND_NAMES[kind], make: { kind, w: ['shields', 'quantum', 'hal', 'mission'].includes(kind) ? 2 : 1, h: ['shields', 'quantum'].includes(kind) ? 2 : 1, press: { sound: { do: 'sound', sound: 'boom' }, page: { do: 'page', page: state.pages[0].id } }[kind] } }))],
    ...Object.entries(fieldChoices((field) => field.switch)).map(([name, list]) => [`Switches: ${name}`, list.map(([field, label]) => ({ name: label, make: { kind: 'switch', field, w: 1, h: 1 } }))]),
    ...Object.entries(fieldChoices(() => true)).map(([name, list]) => [`Readings: ${name}`, list.map(([field, label]) => ({ name: label, make: { kind: 'reading', field, w: ['health', 'hull', 'shields'].includes(field) ? 3 : 1, h: 1 } }))]),
    ...Object.entries(actionChoices()).map(([name, list]) => [`Game buttons: ${name}`, list.map(([action, label]) => ({ name: label, make: { kind: 'button', w: 1, h: 1, press: { do: 'action', action } } }))]),
  ];
  box.innerHTML = '<h2>Add a tile</h2><input id="a-find" placeholder="Search: shields, landing, emote…" aria-label="Search"><p><button id="a-back" type="button">Back</button></p><div class="list"></div>';
  const list = box.querySelector('.list');
  const fill = (text) => {
    const words = text.toLowerCase().split(/\s+/).filter(Boolean);
    list.replaceChildren();
    for (const [group, entries] of items) {
      const found = entries.filter((entry) => words.every((word) => `${group} ${entry.name}`.toLowerCase().includes(word)));
      if (!found.length) continue;
      const head = document.createElement('h3');
      head.textContent = group;
      list.append(head, ...found.map((entry) => {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = entry.name;
        button.onclick = () => addTile(entry.make);
        return button;
      }));
    }
    if (!list.children.length) list.innerHTML = '<p>Nothing matches. Try one word.</p>';
  };
  fill('');
  box.querySelector('#a-find').oninput = (event) => fill(event.target.value);
  click(box, '#a-back', () => { state.drawer = null; panel(); });
}

function addTile(make) {
  const one = page();
  remember();
  let { w, h } = make, spot = freeSpot(one, w, h);
  while (!spot && (w > 1 || h > 1)) { if (w >= h) w--; else h--; spot = freeSpot(one, w, h); }
  if (!spot) {
    // A full page grows a row rather than refusing.
    if (one.rows >= 16) { state.undo.pop(); toast('This page is full.'); return; }
    one.rows++;
    ({ w, h } = { w: Math.min(make.w, one.cols), h: 1 });
    spot = freeSpot(one, w, h);
    toast('The page was full, so it got another row.');
  }
  const tile = { ...copy(make), id: fresh(), ...spot, w, h };
  if (!tile.press) delete tile.press;
  one.tiles.push(tile);
  state.sel = tile.id;
  state.drawer = null;
  changed();
}

/* ---- Menus --------------------------------------------------------------------------------- */

function menu(which, entries) {
  const box = $('menu');
  box.hidden = false;
  box.dataset.for = which;
  box.replaceChildren(...entries.map((entry) => {
    if (typeof entry === 'string') { const head = document.createElement('h3'); head.textContent = entry; return head; }
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = entry.name;
    const note = document.createElement('i');
    note.textContent = entry.on === undefined ? entry.note || '' : entry.on ? 'On' : 'Off';
    if (entry.on !== undefined) button.className = entry.on ? 'yes' : 'no';
    button.append(note);
    button.onclick = entry.run;
    return button;
  }));
}
function closeMenu() {
  if ($('menu').hidden) return;
  $('menu').hidden = true;
  focusRule();
}
function toggleMenu(which, open) {
  if (!$('menu').hidden && $('menu').dataset.for === which) { closeMenu(); return; }
  open();
}
const setWindow = (set) => { Object.assign(state.me, set); tell({ do: 'window', set }); };

function screenMenu() {
  const { me } = state;
  menu('screen', [
    'Fill a screen',
    ...state.monitors.map((screen, k) => ({
      name: `Screen ${k + 1}${screen.primary ? ' (main)' : ''}`,
      note: me.full && me.monitor === screen.name ? 'Filling it' : `${screen.w} × ${screen.h}`,
      run: () => { closeMenu(); setWindow({ full: true, monitor: screen.name }); },
    })),
    { name: 'Back to a window', note: me.full ? '' : 'Now', run: () => { closeMenu(); setWindow({ full: false }); } },
    'This window',
    { name: 'Keep on top', on: me.top === true, run: () => { setWindow({ top: !me.top }); } },
    { name: 'Change pages by itself', on: me.auto !== false, run: () => { setWindow({ auto: me.auto === false }); state.place = null; follow(state.data['@place'] || 'unknown'); screenMenu(); } },
    'More screens',
    { name: 'Open another window', run: () => { closeMenu(); tell({ do: 'open', page: page().id }); } },
    { name: 'Close this window', run: () => tell({ do: 'close' }) },
  ]);
}

function settingsMenu() {
  const { settings } = state;
  const set = (change) => { Object.assign(settings, change); save(); drawBar(); draw(); settingsMenu(); };
  const effects = deck.effects();
  menu('settings', [
    'Damage effects',
    { name: 'Full: flash, shake, red edges', note: effects === 'full' ? 'Chosen' : '', run: () => set({ effects: 'full' }) },
    { name: 'Calm: soft flash only', note: effects === 'calm' ? 'Chosen' : '', run: () => set({ effects: 'calm' }) },
    { name: 'Off', note: effects === 'off' ? 'Chosen' : '', run: () => set({ effects: 'off' }) },
    'HAL',
    { name: "HAL's voice in this program", on: deck.voiceOn(), run: () => { setVoice(!deck.voiceOn()); settingsMenu(); } },
    'Touching and clicking',
    { name: 'Leave the game in focus', on: settings.focus !== true, run: () => { set({ focus: settings.focus !== true }); focusRule(); } },
    'Trying it out',
    { name: 'Demo data', on: settings.demo === true, run: () => { const on = settings.demo !== true; set({ demo: on }); tell({ do: 'demo', on }); } },
  ]);
}

$('b-edit').onclick = () => edit(!state.editing);
$('b-window').onclick = () => toggleMenu('screen', () => { screenMenu(); focusRule(); });
$('b-settings').onclick = () => toggleMenu('settings', () => { settingsMenu(); focusRule(); });
$('peek').onclick = () => document.body.classList.toggle('bar');
addEventListener('keydown', (event) => {
  const typing = ['INPUT', 'SELECT'].includes(event.target.tagName);
  if (event.key === 'F11') { event.preventDefault(); setWindow({ full: !state.me.full }); }
  if (event.key === 'Escape') {
    if (!$('menu').hidden) closeMenu();
    else if (state.editing && state.sel) select(null);
    else if (state.editing) edit(false);
    else if (state.me.full) setWindow({ full: false });
  }
  if (!state.editing || typing) return;
  if (event.ctrlKey && event.key.toLowerCase() === 'z') { event.preventDefault(); if (event.shiftKey) travel(state.redo, state.undo); else travel(state.undo, state.redo); }
  if (event.ctrlKey && event.key.toLowerCase() === 'y') { event.preventDefault(); travel(state.redo, state.undo); }
  if (event.key === 'Delete') removeSelected();
});

start();
