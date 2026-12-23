'use strict';

// The panel over the game: draws the numbers the watch sends, and nothing
// at all while the game isn't the window in use.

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

let rows = new Map(); // operator id -> { node, dps, sum }
let order = ''; // the ids the rows were built for

function draw(update) {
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
  const inBattle = running || update.screen === 'paused';
  $('clock').textContent = inBattle || seen.length ? clock(battle.game_time) : '';
  $('team').textContent = inBattle ? integer.format(Math.round(battle.team_live_dps)) : '';

  const ids = seen.map((o) => o.id).join('|');
  if (ids !== order) build(seen, ids);
  for (const o of seen) {
    const row = rows.get(o.id);
    row.node.className = o.skill_active ? 'skill' : o.deployed ? '' : 'off';
    row.dps.textContent = o.skill_active ? integer.format(Math.round(o.live_dps)) : '–';
    row.sum.textContent = short(o.total_damage);
  }

  let note = NOTES[update.screen] || '';
  if (inBattle && !seen.length) note = 'Place an operator';
  $('note').textContent = note;
  const footer = document.querySelector('footer');
  footer.hidden = !seen.length;
  $('total').textContent = short(battle.team_total_damage);
}

function build(seen, ids) {
  const list = $('rows');
  list.textContent = '';
  rows = new Map();
  for (const o of seen) {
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

listen('live-update', (event) => draw(event.payload));
