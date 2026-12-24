'use strict';

// The panel over the game on PC: draws the numbers the watch sends, and
// nothing at all while the game isn't the window in use. The phone's panel
// is the same, drawn by Panel.kt from what src-tauri/src/panel.rs says.

const { listen } = window.__TAURI__.event;

const integer = new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 });
const $ = (id) => document.getElementById(id);

// 9,870 then 12.3k then 1.23M: totals have to fit a narrow column.
function short(value) {
  const n = Math.round(value);
  if (n < 10000) return integer.format(n);
  if (n < 999950) return `${(n / 1000).toFixed(1)}k`;
  return `${(n / 1e6).toFixed(2)}M`;
}

function clock(seconds) {
  const whole = Math.max(0, Math.floor(seconds));
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
}

const NOTES = {
  looking: 'Waiting for the stage to start',
  away: 'No battle on screen',
};

// How the player wants it: what the app's own page saved (`panel` in
// app.js). The window is made to the same scales in src-tauri/src/live.rs.
const SCALES = { small: 0.85, medium: 1, large: 1.25 };
// The part of the game's height above its deploy bar.
const ABOVE_CARDS = 0.8;
// In the page's own pixels: a line, and everything else on the panel.
const LINE = 19;
const REST = 66;

let look = {};
let latest = null;

function readLook() {
  try {
    look = JSON.parse(localStorage.getItem('livedps.v1')).panel || {};
  } catch (_) {
    look = {};
  }
  document.documentElement.style.zoom = SCALES[look.size] || 1;
}

let rows = new Map(); // operator id -> { node, dps, sum }
let order = ''; // the ids the rows were built for

// How many lines fit between the panel's top and the deploy bar.
function room(game) {
  const down = Math.min(0.6, Math.max(0.12, Number(look.down) || 0.16));
  const tall = ((ABOVE_CARDS - down) * game.height) / window.devicePixelRatio / (SCALES[look.size] || 1);
  return Math.max(1, Math.floor((tall - REST) / LINE));
}

// The operators that fit, in squad order: whoever has a skill on first, then
// whoever is on the field, then whoever did the most.
function fitting(operators, lines) {
  if (operators.length <= lines) return operators;
  const kept = [...operators]
    .sort((a, b) => b.skill_active - a.skill_active || b.deployed - a.deployed || b.total_damage - a.total_damage)
    .slice(0, Math.max(1, lines - 1));
  return operators.filter((o) => kept.includes(o));
}

function draw(update) {
  latest = update;
  const panel = $('panel');
  // Over the game only: when another program is in use, or the game is
  // minimised, the panel would sit on top of something else.
  const show = update.screen !== 'hidden' && update.window && update.window.front;
  panel.hidden = !show;
  if (!show) return;

  const battle = update.battle;
  const state = $('state');
  const running = update.screen === 'battle';
  state.textContent = running ? `${battle.speed}×` : update.screen === 'paused' ? 'Paused' : 'Live DPS';
  state.className = running ? 'on' : update.screen === 'paused' ? 'wait' : '';

  // Operators count once they've been on the field in this battle.
  const seen = battle.operators.filter((o) => o.deployed || o.time_deployed > 0);
  const wanted = look.only_skills ? seen.filter((o) => o.skill_active) : seen;
  const shown = fitting(wanted, room(update.window));
  const inBattle = running || update.screen === 'paused';
  $('clock').textContent = inBattle || seen.length ? clock(battle.game_time) : '';
  $('team').textContent = inBattle ? integer.format(Math.round(battle.team_live_dps)) : '';

  const ids = shown.map((o) => o.id).join('|');
  if (ids !== order) build(shown, ids);
  for (const o of shown) {
    const row = rows.get(o.id);
    row.node.className = o.skill_active ? 'skill' : o.deployed ? '' : 'off';
    row.dps.textContent = o.skill_active ? integer.format(Math.round(o.live_dps)) : '–';
    row.sum.textContent = short(o.total_damage);
  }

  let note = NOTES[update.screen] || '';
  if (inBattle && !seen.length) note = 'Place an operator';
  else if (inBattle && !shown.length) note = 'No skill is on';
  else if (shown.length < wanted.length) note = `${note ? `${note} · ` : ''}+${wanted.length - shown.length} more${note ? '' : ' in the app'}`;
  $('note').textContent = note;
  document.querySelector('footer').hidden = !seen.length;
  $('total').textContent = short(battle.team_total_damage);
}

function build(shown, ids) {
  const list = $('rows');
  list.textContent = '';
  rows = new Map();
  for (const o of shown) {
    const node = document.createElement('li');
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = o.name;
    const dps = document.createElement('span');
    dps.className = 'dps num';
    const sum = document.createElement('span');
    sum.className = 'sum num';
    node.append(name, dps, sum);
    list.append(node);
    rows.set(o.id, { node, dps, sum });
  }
  order = ids;
}

readLook();
// The app's page changed something: it's shown right away.
window.addEventListener('storage', () => {
  readLook();
  if (latest) draw(latest);
});
listen('live-update', (event) => draw(event.payload));
