'use strict';
// Draws one tile of each kind. Every kind gives { update(data) }, called when its readings change.

const esc = (text) => String(text ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const clamp = (value, low, high) => Math.min(high, Math.max(low, value));

/** The ends of a scale when the game gives no maximum. */
const RANGES = {
  heart_rate: [40, 200], body_temp: [30, 43], g_current: [0, 12], speed: [0, 1300], alt: [0, 30000], radar_alt: [0, 2000],
  vsi: [-200, 200], atmo_density: [0, 1.3], ext_temp: [-150, 150], ambient_radiation: [0, 2], pressure: [0, 1200], gravity: [0, 2],
  fps: [0, 144], server_fps: [0, 30], ping: [0, 250], qt_eta: [0, 600], crime_stat: [0, 5], wpn_decoys: [0, 48], wpn_noise: [0, 10],
};
/** A drop in one of these is damage, so they flash without being asked to. */
const VITAL = new Set(['health', 'hull', 'shields', 'shield_front', 'shield_back', 'shield_left', 'shield_right']);
const isShield = (id) => id.startsWith('shield');

/** Sets a text only when it changed, and tells the styles how long it is, so it fits its tile. */
function put(box, part, html) {
  const el = box.querySelector('.' + part);
  const value = String(html ?? '');
  if (el.dataset.t === value) return;
  el.dataset.t = value;
  el.innerHTML = value;
  box.style.setProperty({ lab: '--ll', val: '--vl', sub: '--sl' }[part], Math.max(2, el.textContent.length));
}
const putText = (box, part, text) => put(box, part, esc(text));

/** The state a number is in: '' is fine, then warn, bad and crit. */
function levelOf(tile, field, n) {
  if (n == null) return '';
  const low = tile.low || field.low || [], high = tile.high || field.high || [];
  const past = (k) => (low[k] != null && n <= low[k]) || (high[k] != null && n >= high[k]);
  return past(2) ? 'crit' : past(1) ? 'bad' : past(0) ? 'warn' : '';
}

function setLevel(el, level) {
  el.classList.toggle('warn', level === 'warn');
  el.classList.toggle('bad', level === 'bad' || level === 'crit');
  el.classList.toggle('good', level === 'good');
  el.classList.toggle('crit', level === 'crit');
}

function shapeOf(tile, field, el) {
  if (tile.visual && tile.visual !== 'auto') return tile.visual;
  if (field.id === 'heading') return 'compass';
  if (field.id === 'heart_rate') return 'pulse';
  if (['Ratio01', 'Gauge'].includes(field.kind)) return el.clientWidth >= el.clientHeight * 1.6 ? 'bar' : 'fill';
  return 'number';
}

const CRACKS = '<svg class="cracks" viewBox="0 0 100 40" preserveAspectRatio="none"><path d="M0 9l14 4 6-6 9 9-4 8 10 5M14 13l-5 12 7 8M100 30l-16-5-5 7-9-8 3-9-8-6M84 25l6-12-5-8M47 40l2-9-7-4 5-8"/></svg>';
const TEXTS = '<div class="lab"></div><div class="val"></div><div class="sub"></div>';
const POINTS = 'N NE E SE S SW W NW'.split(' ');

function reading(tile, el, deck) {
  const field = deck.fields[tile.field], face = el.querySelector('.face');
  if (!field) {
    face.innerHTML = TEXTS;
    putText(face, 'lab', 'PICK A READING');
    return { update() {} };
  }
  const shape = shapeOf(tile, field, el);
  el.classList.add('v-' + (shape === 'pulse' ? 'graph' : shape));
  const ring = 'pathLength="100" d="M22 82A42 42 0 1 1 78 82"';
  const parts = {
    bar: '<div class="track"><i class="ghost"></i><i class="now"></i></div>' + CRACKS,
    fill: '<div class="fill"></div>' + CRACKS,
    ring: `<svg viewBox="0 0 100 100"><path class="ringt" ${ring}/><path class="ring" ${ring}/></svg>`,
    graph: '<canvas></canvas>', pulse: '<canvas></canvas>', compass: '<svg></svg>',
  };
  face.innerHTML = (parts[shape] ?? '') + TEXTS;
  if (shape !== 'compass') putText(face, 'lab', tile.label || (el.clientWidth > 190 ? field.name : field.label).toUpperCase());
  const unit = field.unit && field.unit !== '%' ? field.unit : '';
  let range = null, n = null, top = 0;
  const span = (now) => {
    const usual = RANGES[field.id] || [0, 100];
    const low = tile.min ?? (now.m != null ? 0 : usual[0]);
    let high = tile.max ?? now.m ?? usual[1];
    // Quantum travel and the like: the scale follows what it has to show.
    if (tile.max == null && now.m == null) { top = Math.max(top * 0.999, n ?? 0); high = Math.max(high, top); }
    return [low, high > low ? high : low + 1];
  };
  // What was just lost stays white for a moment and then drains after the bar.
  const ghost = face.querySelector('.ghost');
  let level = 0, behind = 0, seen = 0;
  const trailing = (time) => {
    const step = Math.min((time - seen) / 1000, 0.1);
    seen = time;
    if (behind === level) return;
    behind = level > behind ? level : Math.max(level, behind - Math.max(0.04, (behind - level) * 2.2) * step);
    ghost.style.transform = `scaleX(${behind})`;
  };
  const scale = (part) => {
    level = part;
    if (shape === 'bar') face.querySelector('.now').style.transform = `scaleX(${part})`;
    if (shape === 'fill') face.querySelector('.fill').style.transform = `scaleY(${part})`;
    if (shape === 'ring') face.querySelector('.ring').style.strokeDashoffset = 100 - part * 100;
  };
  /** "1.00" of 1 says little on a big tile; what is full at 1 or 100 reads better as a percentage. */
  const wording = (now) => {
    if (['Gauge', 'Ratio01'].includes(field.kind) && n != null && now.m === 1 && !now.t.endsWith('%')) return `${Math.round(n * 100)}%`;
    if (field.id === 'health' && n != null) return String(n > 0 && n < 1 ? 1 : Math.round(n));
    return now.t;
  };
  const canvas = face.querySelector('canvas');
  const trail = [];
  let sampled = 0, beat = 0, drawn = 0;
  return {
    field: field.id,
    update(data) {
      const now = data[field.id];
      n = now?.n ?? null;
      el.classList.toggle('none', now == null);
      if (now == null) {
        put(face, 'val', '—');
        putText(face, 'sub', '');
        setLevel(el, '');
        el.classList.remove('cracked');
        scale(0);
        behind = 0;
        if (ghost) ghost.style.transform = 'scaleX(0)';
        return;
      }
      if (shape === 'compass') {
        const turn = ((Math.round(n ?? 0) % 360) + 360) % 360;
        put(face, 'val', n == null ? '—' : `${String(turn).padStart(3, '0')}°<small>${POINTS[Math.round(turn / 45) % 8]}</small>`);
        if (n != null) compass(face.querySelector('svg'), n);
      } else {
        put(face, 'val', esc(wording(now)) + (n != null && unit && !now.t.endsWith(unit) ? `<small>${esc(unit)}</small>` : ''));
      }
      range = span(now);
      const part = n == null ? 0 : clamp((n - range[0]) / (range[1] - range[0]), 0, 1);
      let tone = levelOf(tile, field, n);
      if (field.kind === 'Bool') tone = now.b ? 'good' : field.id === 'breathable' ? 'bad' : '';
      if (field.id.startsWith('ann_')) tone = { NOMINAL: 'good', MINOR_FLASHING: 'warn', MINOR_ON: 'warn', MAJOR_ON: 'bad', MAJOR_FLASHING: 'crit' }[now.e] || '';
      // NAV and a quantum jump take the shields down; that is not damage.
      const resting = isShield(field.id) && !data['@held'];
      if (resting) tone = '';
      putText(face, 'sub', resting ? 'OFF FOR NOW' : '');
      setLevel(el, tone);
      el.classList.toggle('cracked', (field.id === 'hull' || field.id === 'health') && part < 0.25);
      scale(part);
    },
    /** Moving pictures: the trace of a graph and the heartbeat. */
    frame: (ghost && trailing) || (canvas && ((time) => {
      if (time - drawn < 33) return;
      const wide = canvas.clientWidth, high = canvas.clientHeight, dense = devicePixelRatio || 1;
      if (canvas.width !== Math.round(wide * dense) || canvas.height !== Math.round(high * dense)) {
        canvas.width = Math.round(wide * dense);
        canvas.height = Math.round(high * dense);
      }
      const step = Math.min((time - drawn) / 1000, 0.1);
      drawn = time;
      const pulse = shape === 'pulse', most = pulse ? 110 : 150;
      if (pulse) {
        // One beat is a P wave, the QRS spike and a T wave; its pace is the heart rate.
        beat = (beat + (step * (n ?? 0)) / 60) % 1;
        const bump = (at, size, width) => size * Math.exp(-(((beat - at) / width) ** 2));
        trail.push(n == null ? 0 : bump(0.2, 0.12, 0.03) - bump(0.31, 0.16, 0.02) + bump(0.36, 1, 0.028) - bump(0.41, 0.28, 0.02) + bump(0.62, 0.22, 0.05));
      } else {
        if (time - sampled < 200) return;
        sampled = time;
        if (n == null) trail.length = 0; else trail.push(n);
      }
      if (trail.length > most) trail.shift();
      const pen = canvas.getContext('2d');
      pen.setTransform(dense, 0, 0, dense, 0, 0);
      pen.clearRect(0, 0, wide, high);
      if (trail.length < 2) return;
      const low = pulse ? -0.35 : Math.min(...trail), up = pulse ? 1.1 : Math.max(...trail);
      const room = Math.max(up - low, Math.abs(up) * 0.05, 1e-3);
      pen.beginPath();
      trail.forEach((value, k) => pen.lineTo(((k + most - trail.length) / (most - 1)) * wide, high - 5 - ((value - low) / room) * (high - 12)));
      pen.strokeStyle = getComputedStyle(el).getPropertyValue('--c').trim();
      pen.lineWidth = 2.5;
      pen.lineJoin = 'round';
      pen.shadowColor = pen.strokeStyle;
      pen.shadowBlur = 8;
      pen.stroke();
      pen.shadowBlur = 0;
    })),
  };
}

function compass(svg, heading) {
  const wide = svg.clientWidth || 200, high = svg.clientHeight || 50, scale = Math.max(2.2, wide / 110);
  let out = '';
  for (let at = Math.ceil((heading - wide / 2 / scale) / 5) * 5; (at - heading) * scale < wide / 2; at += 5) {
    const x = (wide / 2 + (at - heading) * scale).toFixed(1), big = at % 15 === 0;
    out += `<path d="M${x} 0v${big ? high * 0.32 : high * 0.17}" stroke="#a45cff" stroke-width="${big ? 2 : 1}"/>`;
    if (at % 30 === 0) {
      const turn = ((at % 360) + 360) % 360;
      out += `<text x="${x}" y="${high * 0.74}" text-anchor="middle" fill="#b9a3da" font-size="${Math.min(20, high * 0.4)}">${{ 0: 'N', 90: 'E', 180: 'S', 270: 'W' }[turn] ?? turn}</text>`;
    }
  }
  svg.setAttribute('viewBox', `0 0 ${wide} ${high}`);
  svg.innerHTML = out + `<path d="M${wide / 2 - 6} 0h12l-6 10z" fill="#fff"/>`;
}

const BLANK = '<svg viewBox="0 0 64 64"><path d="M32 6l24 14v24L32 58 8 44V20z"/></svg>';

function button(tile, el, deck) {
  const face = el.querySelector('.face'), action = deck.actions[tile.press?.action];
  face.innerHTML = `<div class="ico">${action?.icon || BLANK}</div><div class="sub"></div>`;
  putText(face, 'sub', tile.label || action?.label || 'PICK ONE');
  el.classList.toggle('bad', !!action?.danger);
  return { update() {} };
}

function toggle(tile, el, deck) {
  const face = el.querySelector('.face'), field = deck.fields[tile.field];
  face.innerHTML = '<div class="lab"></div><div class="val"></div><div class="lamp"></div>';
  putText(face, 'lab', tile.label || (field ? (el.clientWidth > 190 ? field.name : field.label).toUpperCase() : 'PICK ONE'));
  return {
    update(data) {
      const now = data[tile.field], state = now?.s || 'unknown';
      const moving = state === 'deploying' || state === 'retracting';
      put(face, 'val', now == null || state === 'unknown' ? '—' : moving ? '···' : esc(now.t));
      setLevel(el, { on: 'good', off: 'bad', deploying: 'warn', retracting: 'warn' }[state] || '');
      el.classList.toggle('moving', moving);
      el.classList.toggle('none', state === 'unknown');
    },
  };
}

function quantum(tile, el) {
  const face = el.querySelector('.face');
  face.innerHTML = TEXTS + '<div class="track"><i class="now"></i></div>';
  putText(face, 'lab', tile.label || 'QUANTUM DRIVE');
  return {
    update(data) {
      const now = data['@quantum'];
      el.classList.toggle('none', now == null);
      setLevel(el, now?.k === 'ready' ? 'good' : now?.k === 'cool' ? 'warn' : '');
      putText(face, 'val', now?.word ?? '—');
      const left = now?.eta != null ? `${Math.floor(now.eta / 60)}:${String(now.eta % 60).padStart(2, '0')}` : null;
      putText(face, 'sub', [now?.dest, now?.dist, left, now?.note].filter(Boolean).join(' · '));
      face.querySelector('.track').hidden = now?.pct == null;
      face.querySelector('.now').style.transform = `scaleX(${(now?.pct ?? 0) / 100})`;
    },
  };
}

// Seen from above, nose up: front, back, left, right, as the game lists them; or two sides; or a bubble.
const ARCS = {
  4: ['M24 21A41 41 0 0 1 76 21', 'M24 79A41 41 0 0 0 76 79', 'M17 29A41 41 0 0 0 17 71', 'M83 29A41 41 0 0 1 83 71'],
  2: ['M12 45A39 39 0 0 1 88 45', 'M12 57A39 39 0 0 0 88 57'],
  1: ['M50 9A41 41 0 1 1 49.9 9'],
  0: [],
};

function shieldMap(tile, el, deck) {
  const face = el.querySelector('.face');
  el.classList.add('v-map');
  let count = -1, last = [];
  const build = (faces) => {
    count = faces;
    last = [];
    face.innerHTML = `<svg viewBox="0 0 100 100">${ARCS[faces].map((d) => `<path class="arc" d="${d}"/>`).join('')}
      <path d="M50 22l7 21 18 18-2 5-18-4-2 9 5 5H42l5-5-2-9-18 4-2-5 18-18z" fill="#2b1650" stroke="#a45cff" stroke-width="1.4"/>
      <text x="50" y="58" text-anchor="middle" font-size="12" class="hull"></text></svg><div class="sub"></div>`;
  };
  return {
    update(data) {
      const faces = data['@faces'], held = data['@held'], hull = data.hull?.n;
      const shown = faces ? (ARCS[faces.length] ? faces.length : 1) : 0;
      if (shown !== count) build(shown);
      const text = face.querySelector('.hull');
      text.textContent = hull == null ? '' : Math.round(hull) + '%';
      text.setAttribute('fill', hull <= 25 ? '#ff3350' : hull <= 50 ? '#ffae2b' : '#fff');
      el.classList.toggle('none', faces == null);
      putText(face, 'sub', faces == null ? 'NO SHIELDS' : held ? '' : 'SHIELDS OFF FOR NOW');
      face.querySelectorAll('.arc').forEach((arc, k) => {
        const level = faces[k];
        arc.style.setProperty('--a', !held ? '#4a3568' : level <= 0.25 ? '#ff3350' : level <= 0.5 ? '#ffae2b' : '#a45cff');
        arc.style.opacity = held ? 0.35 + 0.65 * level : 0.5;
        arc.style.strokeDasharray = held && level > 0.01 ? '' : '3 13';
        if (held && last[k] - level >= 0.015 && deck.effects() !== 'off') {
          arc.classList.add('hit');
          clearTimeout(arc.timer);
          arc.timer = setTimeout(() => arc.classList.remove('hit'), 260);
        }
        last[k] = level;
      });
    },
  };
}

function hal(tile, el) {
  const face = el.querySelector('.face');
  face.innerHTML = '<div class="eye"></div>' + TEXTS;
  el.classList.toggle('wide', el.clientWidth > el.clientHeight * 1.5);
  putText(face, 'lab', tile.label || 'HAL');
  return {
    update(data) {
      const now = data['@hal'];
      el.classList.toggle('none', now == null);
      el.classList.toggle('talk', !!now?.talking);
      setLevel(el, { warn: 'warn', bad: 'bad' }[now?.level] || '');
      putText(face, 'val', now?.head ?? 'STANDING BY');
      putText(face, 'sub', now?.detail ?? '');
    },
  };
}

function voice(tile, el, deck) {
  const face = el.querySelector('.face');
  face.innerHTML = '<div class="lab"></div><div class="val"></div><div class="lamp"></div>';
  el.classList.add('k-switch');
  putText(face, 'lab', tile.label || 'HAL VOICE');
  return {
    update() {
      put(face, 'val', deck.voiceOn() ? 'ON' : 'OFF');
      setLevel(el, deck.voiceOn() ? 'good' : 'bad');
    },
  };
}

function mission(tile, el) {
  const face = el.querySelector('.face');
  face.innerHTML = TEXTS;
  return {
    update(data) {
      const now = data['@mission'];
      el.classList.toggle('none', now == null);
      putText(face, 'lab', (tile.label || 'MISSION') + (now?.total ? ` ${now.done}/${now.total}` : ''));
      putText(face, 'val', now?.title ?? 'No contract tracked');
      putText(face, 'sub', now?.goal ?? '');
    },
  };
}

function pageTile(tile, el, deck) {
  const face = el.querySelector('.face');
  face.innerHTML = '<div class="ico"><svg viewBox="0 0 64 64"><path d="M14 10h30l8 8v36H14zM24 26v4h18v-4zm0 10v4h18v-4z" fill-rule="evenodd"/></svg></div><div class="sub"></div>';
  putText(face, 'sub', tile.label || deck.pageName(tile.press?.page) || 'PICK A PAGE');
  return { update() {} };
}

const ART = {
  boom: '<svg viewBox="0 0 64 64"><path fill="#7a2bff" d="M32 0l6 13 14-9-3 16 15 2-12 11 12 11-15 2 3 16-14-9-6 11-6-11-14 9 3-16-15-2 12-11L0 22l15-2-3-16 14 9z"/><path fill="#ff5bd0" d="M32 13l4 8 9-4-2 9 9 3-8 5 6 8-10-1-2 9-6-7-7 6-1-9-10 0 6-8-8-5 9-3-2-9 9 4z"/></svg>',
  clap: '<svg viewBox="0 0 64 64"><path fill="#7a2bff" d="M12 58L9 38l13-20c2-3 6-1 5 2l-4 9 12 6-3 23z"/><path fill="#c7a6ff" d="M30 60l-3-18 7-21c1-3 6-2 5 1l-1 9 11-13c2-3 6 0 4 3l3-1c3-1 4 3 2 5l-2 23-10 12z"/><path stroke="#ff7ad9" stroke-width="3" stroke-linecap="round" d="M28 10l-3-7M38 9l2-8M48 11l5-6" fill="none"/></svg>',
};

function sound(tile, el) {
  const face = el.querySelector('.face'), name = String(tile.press?.sound ?? '');
  face.innerHTML = `<div class="ico${ART[name] ? ' raw' : ''}">${ART[name] || '<svg viewBox="0 0 64 64"><path d="M8 24h11l15-13v42L19 40H8zM41 22c7 6 7 14 0 20l-3-4c4-4 4-8 0-12z"/></svg>'}</div><div class="sub"></div>`;
  putText(face, 'sub', tile.label || { boom: 'BOOM', clap: 'CLAP' }[name] || name.replace(/^own:|\.\w+$/g, '') || 'PICK A SOUND');
  return { update() {} };
}

const KINDS = { reading, switch: toggle, button, sound, page: pageTile, quantum, shields: shieldMap, hal, voice, mission };
