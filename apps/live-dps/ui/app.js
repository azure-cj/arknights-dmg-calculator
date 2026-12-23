'use strict';

// Live DPS: squad, builds and DPS numbers. The math happens in Rust; this page
// calls it through the Tauri commands in src-tauri/src/lib.rs.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const STORE_KEY = 'livedps.v1';
// `pick` is the enemy chosen from a stage or by name: { name, rank, stage,
// forms, form }, where stage is { id, code, name, mode } or null, and form is
// which of forms ({ name, def, res }) it is in now, if it has any. Typed
// numbers have no pick.
const DEFAULT_ENEMY = { def: 300, res: 20, targets: 1, pick: null };
// The panel over the game in live mode: shown or not, and at which edge.
const DEFAULT_PANEL = { show: true, side: 'left' };
const RARITY_COLOR = { 6: '#F2A33A', 5: '#E8C547', 4: '#B79CFF', 3: '#4CC3FF', 2: '#9FD27A', 1: '#AEB6C2' };
const integer = new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 });

const ICON_CLOSE =
  '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>';
const ICON_CHEVRON =
  '<svg class="chev" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 18l6-6-6-6"/></svg>';

const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));
const esc = (value) =>
  String(value).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
const num = (value) => integer.format(Math.round(value));
const skillLevelName = (level) => (level >= 8 ? `M${level - 7}` : `Lv${level}`);
const initials = (name) => name.replace(/[^\p{L}\p{N}]/gu, '').slice(0, 2);
const capitalize = (text) => text.charAt(0).toUpperCase() + text.slice(1);
const clone = (value) => JSON.parse(JSON.stringify(value));

function clampInt(value, min, max) {
  const n = Math.round(Number(value));
  return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : min;
}

// ---------------------------------------------------------------- saved state

let saved = loadSaved();

function loadSaved() {
  try {
    const value = JSON.parse(localStorage.getItem(STORE_KEY));
    if (value && Array.isArray(value.squad)) {
      const panel = { ...DEFAULT_PANEL, ...value.panel };
      if (panel.side !== 'right') panel.side = 'left';
      panel.show = Boolean(panel.show);
      return { squad: value.squad, enemy: { ...DEFAULT_ENEMY, ...value.enemy }, panel };
    }
  } catch (_) {
    // First run, or storage isn't readable.
  }
  return { squad: [], enemy: { ...DEFAULT_ENEMY }, panel: { ...DEFAULT_PANEL } };
}

function persist() {
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify(saved));
  } catch (_) {
    // Storage unavailable: the squad lasts until the app closes.
  }
}

// ------------------------------------------------------------- data from Rust

const details = new Map();

function operatorDetail(id) {
  if (!details.has(id)) {
    const load = invoke('operator', { id }).catch((err) => {
      details.delete(id);
      throw err;
    });
    details.set(id, load);
  }
  return details.get(id);
}

function currentEnemy() {
  return {
    def: Math.max(0, Number(saved.enemy.def) || 0),
    res: Math.min(100, Math.max(0, Number(saved.enemy.res) || 0)),
  };
}

// What the numbers are worked out against, in a few words. Safe as HTML.
function versus() {
  const { def, res } = currentEnemy();
  const { pick } = saved.enemy;
  const form = pick && formOf(pick);
  return `vs ${pick ? `${esc(pick.name)} · ` : ''}${form ? `${esc(form.name)} · ` : ''}DEF ${num(def)} · RES ${num(res)}`;
}

const formOf = (pick) => pick.forms?.[pick.form];

// A saved build with the number of targets from the enemy section, which is
// where the player sets it.
function withTargets(build) {
  return { ...build, targets: Math.max(1, Math.round(Number(saved.enemy.targets) || 1)) };
}

function compute(id, build) {
  return invoke('compute', { id, build: withTargets(build), enemy: currentEnemy() });
}

// -------------------------------------------------------------------- avatars

const avatarUrls = new Map();
const avatarLoads = new Map();
const avatarKey = (id, elite) => `${id}:${elite >= 2 ? 2 : 0}`;

function loadAvatar(id, elite) {
  const key = avatarKey(id, elite);
  if (!avatarLoads.has(key)) {
    const load = invoke('avatar', { id, elite })
      .then((url) => {
        if (url) avatarUrls.set(key, url);
        return url;
      })
      .catch(() => {
        avatarLoads.delete(key); // offline or the wiki is down: try again next time
        return null;
      });
    avatarLoads.set(key, load);
  }
  return avatarLoads.get(key);
}

// A square avatar with a rarity-coloured edge. Shows initials until the picture arrives.
function tile(op, size, elite, { big = false, load = true } = {}) {
  const url = avatarUrls.get(avatarKey(op.id, elite));
  const color = RARITY_COLOR[op.rarity] || RARITY_COLOR[1];
  const inner = url ? `<img src="${url}" alt="">` : `<span>${esc(initials(op.name))}</span>`;
  const pending = !url && load ? ` data-avatar="${esc(op.id)}" data-elite="${elite}"` : '';
  return `<span class="av${big ? ' big' : ''}" style="width:${size}px;height:${size}px" aria-hidden="true"${pending}>${inner}<i style="background:${color}"></i></span>`;
}

function fillAvatars(root) {
  for (const node of $$('[data-avatar]', root)) {
    loadAvatar(node.dataset.avatar, Number(node.dataset.elite)).then((url) => {
      if (!url || !node.isConnected) return;
      const img = document.createElement('img');
      img.alt = '';
      img.src = url;
      node.firstElementChild?.replaceWith(img);
    });
  }
}

// --------------------------------------------------------------------- sheets

const layer = $('#sheet-layer');
let editing = null; // { index, id, build } while the build sheet is open

function openSheet(html) {
  layer.innerHTML =
    '<div class="scrim" data-close></div>' +
    `<section class="sheet" role="dialog" aria-modal="true"><div class="handle" aria-hidden="true"></div>${html}</section>`;
  layer.hidden = false;
  // Android's back button goes back in history, so it closes the sheet.
  history.pushState({ sheet: true }, '');
  wireClose();
  return $('.sheet', layer);
}

// Replaces what the open sheet shows, keeping its history entry.
function swapSheet(html) {
  const sheet = $('.sheet', layer);
  sheet.innerHTML = `<div class="handle" aria-hidden="true"></div>${html}`;
  wireClose();
  return sheet;
}

function wireClose() {
  for (const node of $$('[data-close]', layer)) node.onclick = () => history.back();
}

window.addEventListener('popstate', () => {
  if (layer.hidden) return;
  layer.hidden = true;
  layer.innerHTML = '';
  editing = null;
});

// ------------------------------------------------------------------ first run

function showFirstRun(status = {}) {
  const intro = status.outdated
    ? "This version of the app reads more from the game data, like stages and enemies, so it needs a fresh copy. It's about 4 MB. Your squad stays as it is."
    : "First, the app downloads the game data: every operator, skill, stage and enemy from the English server. It's about 4 MB and stays on this device.";
  $('#app').innerHTML = `
    <section class="onboard">
      <div class="logo" aria-hidden="true"><i></i><i></i><i></i></div>
      <h1>Live DPS</h1>
      <p>${intro}</p>
      <p class="faint small">Operator pictures come from arknights.wiki.gg the first time each operator is shown.</p>
      <button class="btn primary" id="get-data" type="button">${status.outdated ? 'Update game data' : 'Download game data'}</button>
      <div class="progress" id="progress" hidden>
        <div class="bar"><span></span></div>
        <p class="faint small" id="progress-label"></p>
      </div>
      <p class="error" id="data-error" hidden></p>
    </section>`;
  $('#get-data').addEventListener('click', downloadData);
}

async function downloadData() {
  const button = $('#get-data');
  const error = $('#data-error');
  button.disabled = true;
  button.textContent = 'Downloading…';
  error.hidden = true;
  $('#progress').hidden = false;
  const stop = await listen('data-progress', (event) => {
    const { step, steps, label } = event.payload;
    $('#progress .bar span').style.width = `${Math.round((step / steps) * 100)}%`;
    $('#progress-label').textContent = label;
  });
  try {
    await invoke('download_data');
    showHome();
  } catch (err) {
    button.disabled = false;
    button.textContent = 'Try again';
    error.hidden = false;
    error.textContent = `Couldn't get the game data: ${err}. Check the connection and try again.`;
  } finally {
    stop();
  }
}

// ----------------------------------------------------------------------- home

function showHome() {
  const e = saved.enemy;
  $('#app').innerHTML = `
    <header class="top">
      <h1>Live DPS</h1>
      <span class="tag" title="Game data from the English server">EN</span>
    </header>
    ${liveCard()}
    <section class="section" aria-labelledby="squad-title">
      <div class="section-head">
        <h2 class="label" id="squad-title">Squad · <span id="squad-count">0</span></h2>
        <span class="faint small" id="versus"></span>
      </div>
      <ul class="rows" id="squad"></ul>
      <button class="btn dashed" id="add" type="button">+ Add operator</button>
    </section>
    <section class="section" aria-labelledby="enemy-title">
      <h2 class="label" id="enemy-title">Enemy</h2>
      <div id="picked"></div>
      <div class="grid3">
        <label class="lbl">DEF<input class="field num" id="def" type="number" inputmode="numeric" min="0" value="${esc(e.def)}"></label>
        <label class="lbl">RES<input class="field num" id="res" type="number" inputmode="numeric" min="0" max="100" value="${esc(e.res)}"></label>
        <label class="lbl">Targets hit<input class="field num" id="targets" type="number" inputmode="numeric" min="1" value="${esc(e.targets)}"></label>
      </div>
      <p class="faint small">Talents that depend on the fight count only when you switch them on in an operator's build. Not included yet: traits, module effects beyond stats, and buffs from teammates.</p>
    </section>`;
  for (const key of ['def', 'res', 'targets']) {
    $(`#${key}`).addEventListener('change', (event) => {
      saved.enemy[key] = Number(event.target.value) || 0;
      // Other numbers than the picked enemy's: it's no longer that one.
      if (key !== 'targets') saved.enemy.pick = null;
      persist();
      renderPicked();
      renderSquad();
    });
  }
  renderPicked();
  $('#add').addEventListener('click', openSearch);
  $('#live')?.addEventListener('click', wholeScreen ? () => startLive(0) : openWindows);
  renderSquad();
}

// The enemy picked, or the button to pick one. The same in live mode.
function renderPicked() {
  const box = $('#picked');
  if (!box) return;
  const { pick } = saved.enemy;
  box.innerHTML = pick
    ? `<button class="card picked" id="pick-enemy" type="button">
        <span class="grow"><span class="name">${esc(pick.name)}</span><span class="sub">${esc(pick.stage ? stageLine(pick.stage) : 'Usual stats, no stage picked')}</span></span>
        ${rankTag(pick.rank)}${ICON_CHEVRON}
      </button>
      ${formSwitch(pick)}
      <p class="faint small">Skill damage is worked out as if this enemy is the one being hit.${pick.forms?.length ? " When it changes form, tap the new one: the app can't see that by itself." : ''}</p>`
    : '<button class="btn dashed" id="pick-enemy" type="button">Pick a stage and its boss or enemy</button>';
  $('#pick-enemy').addEventListener('click', openEnemies);
  for (const node of $$('[data-form]', box)) {
    node.addEventListener('click', () => {
      const form = Number(node.dataset.form);
      const { def, res } = pick.forms[form];
      setEnemy({ ...saved.enemy, def, res, pick: { ...pick, form } });
      $(`[data-form="${form}"]`)?.focus();
    });
  }
}

// The boss's forms, to switch between while it's being fought.
function formSwitch(pick) {
  if (!pick.forms?.length) return '';
  const buttons = pick.forms.map(
    (form, i) => `<button type="button" data-form="${i}" aria-pressed="${i === pick.form}">${esc(form.name)}<span>DEF ${num(form.def)} · RES ${num(form.res)}</span></button>`,
  );
  return `<div class="seg forms" role="group" aria-label="Form of ${esc(pick.name)}">${buttons.join('')}</div>`;
}

const stageLine = (stage) => [stage.code, stage.name, stage.mode].filter(Boolean).join(' · ');
const rankTag = (rank) => (rank === 'normal' ? '' : `<span class="rank ${rank === 'boss' ? 'boss' : ''}">${rank === 'boss' ? 'Boss' : 'Elite'}</span>`);

// The card at the top of the home screen: live mode where the device has
// it, and what's still to come where it doesn't.
function liveCard() {
  if (!canLive) {
    return `
    <section class="card" aria-labelledby="overlay-title">
      <span class="soon">Not here yet</span>
      <h2 id="overlay-title">Live overlay</h2>
      <p>Counting damage while you play works on Android and Windows so far, not on this device. You can still set up your squad and compare their damage.</p>
    </section>`;
  }
  return `
    <section class="card" aria-labelledby="overlay-title">
      <h2 id="overlay-title">Live</h2>
      <p>${
        wholeScreen
          ? "Reads the screen while you play and counts each operator's damage as the battle goes. Android asks you to share the screen; nothing leaves this phone. Then open the game and start a stage."
          : "Watches the game's window and counts each operator's damage as the battle goes. Open the game first: an emulator, or scrcpy showing your phone."
      }</p>
      <button class="btn primary" id="live" type="button" disabled>Start live</button>
      <p class="error" id="live-note"${liveNote ? '' : ' hidden'}>${esc(liveNote)}</p>
    </section>`;
}

let squadRenders = 0;

async function renderSquad() {
  const list = $('#squad');
  if (!list) return;
  const mine = ++squadRenders;
  $('#squad-count').textContent = saved.squad.length;
  $('#versus').innerHTML = versus();
  const start = $('#live');
  if (start) start.disabled = !saved.squad.length;
  if (!saved.squad.length) {
    list.innerHTML = '<li class="empty faint small">No operators yet. Add the ones you bring to a stage.</li>';
    return;
  }
  const rows = await Promise.all(saved.squad.map((member, index) => squadRow(member, index)));
  if (mine !== squadRenders) return;
  list.innerHTML = rows.join('');
  for (const node of $$('[data-index]', list)) {
    node.addEventListener('click', () => openBuild(Number(node.dataset.index)));
  }
  fillAvatars(list);
}

async function squadRow(member, index) {
  try {
    const op = await operatorDetail(member.id);
    const report = await compute(member.id, member.build);
    const h = report.headline;
    const value = h.value == null ? h.label : `${h.approx ? '~' : ''}${num(h.value)}`;
    const unit = h.value == null ? 'not counted' : `${h.label}${h.approx ? ', approx.' : ''}`;
    return `<li><button class="row" type="button" data-index="${index}">
        ${tile(op, 40, member.build.elite)}
        <span class="grow"><span class="name">${esc(op.name)}</span><span class="sub">${esc(buildSummary(op, member.build))}</span></span>
        <span class="value"><span class="num">${esc(value)}</span><span class="sub">${esc(unit)}</span></span>
        ${ICON_CHEVRON}
      </button></li>`;
  } catch (err) {
    return `<li><button class="row" type="button" data-index="${index}">
        <span class="grow"><span class="name">${esc(member.id)}</span><span class="sub error">${esc(err)}</span></span>
        ${ICON_CHEVRON}
      </button></li>`;
  }
}

function buildSummary(op, b) {
  const parts = [op.class, `E${b.elite} ${b.level}`];
  if (b.skill != null && op.skills[b.skill]) parts.push(`S${b.skill + 1} ${skillLevelName(b.skill_level)}`);
  if (b.module && op.modules[b.module.index]) parts.push(`${op.modules[b.module.index].type_name} ${b.module.level}`);
  return parts.join(' · ');
}

// --------------------------------------------------------------------- search

function openSearch() {
  const sheet = openSheet(`
    <div class="sheet-head">
      <h2 class="grow">Add operator</h2>
      <button class="icon-btn" type="button" data-close aria-label="Close">${ICON_CLOSE}</button>
    </div>
    <input class="field" id="query" type="search" placeholder="Search by name" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Operator name">
    <ul class="rows" id="results"><li class="empty faint small">Type a name, for example Exusiai.</li></ul>`);
  const input = $('#query', sheet);
  let latest = 0;
  input.addEventListener('input', async () => {
    const mine = ++latest;
    let results = [];
    try {
      results = await invoke('search', { query: input.value });
    } catch (_) {
      // Shown as "no match".
    }
    if (mine === latest) showResults(results, input.value);
  });
  setTimeout(() => input.focus(), 60);
}

function showResults(results, query) {
  const list = $('#results');
  if (!list) return;
  if (!results.length) {
    const hint = query.trim() ? 'No operator matches that name.' : 'Type a name, for example Exusiai.';
    list.innerHTML = `<li class="empty faint small">${hint}</li>`;
    return;
  }
  // Pictures are only fetched once the list is short, to go easy on the wiki.
  const load = results.length <= 8;
  list.innerHTML = results
    .map(
      (op) => `<li><button class="row" type="button" data-id="${esc(op.id)}">
        ${tile(op, 36, 2, { load })}
        <span class="grow"><span class="name">${esc(op.name)}</span><span class="sub">${op.rarity}★ ${esc(op.class)} · ${esc(capitalize(op.damage_type))}</span></span>
      </button></li>`,
    )
    .join('');
  for (const node of $$('[data-id]', list)) node.addEventListener('click', () => addOperator(node.dataset.id));
  fillAvatars(list);
}

async function addOperator(id) {
  try {
    const build = await invoke('default_build', { id });
    saved.squad.push({ id, build });
    persist();
    renderSquad();
    openBuild(saved.squad.length - 1, true);
  } catch (err) {
    const list = $('#results');
    if (list) list.innerHTML = `<li class="empty error">${esc(err)}</li>`;
  }
}

// ---------------------------------------------------------------- enemy sheet

let enemyLoads = 0; // counts searches and stages opened, so a late answer is dropped

// Straight to the enemies of the stage picked before, if there is one:
// changing from one of them to the boss is the usual reason to come back.
function openEnemies() {
  openSheet('');
  const { pick } = saved.enemy;
  if (pick?.stage) showStage(pick.stage);
  else showEnemySearch();
}

function showEnemySearch(query = '') {
  enemyLoads += 1;
  const sheet = swapSheet(`
    <div class="sheet-head">
      <h2 class="grow">Pick a stage or enemy</h2>
      <button class="icon-btn" type="button" data-close aria-label="Close">${ICON_CLOSE}</button>
    </div>
    <input class="field" id="enemy-query" type="search" placeholder="Stage or enemy, for example 7-18" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Stage or enemy">
    <div class="stack" id="enemy-results"></div>`);
  const input = $('#enemy-query', sheet);
  input.value = query;
  const search = async () => {
    const mine = ++enemyLoads;
    let found = { stages: [], enemies: [] };
    let problem = '';
    try {
      found = await invoke('find_enemy', { query: input.value });
    } catch (err) {
      problem = String(err);
    }
    if (mine === enemyLoads) showFound(found, input.value, problem);
  };
  input.addEventListener('input', search);
  search();
  setTimeout(() => input.focus(), 60);
}

function showFound({ stages, enemies }, query, problem) {
  const box = $('#enemy-results');
  if (!box) return;
  if (problem || (!stages.length && !enemies.length)) {
    const hint = query.trim() ? 'No stage or enemy matches that.' : "Type a stage's code or name, or an enemy's name.";
    box.innerHTML = problem ? `<p class="error">${esc(problem)}</p>` : `<p class="faint small">${hint}</p>`;
    return;
  }
  const stageRows = stages
    .map(
      (s, i) => `<li><button class="row" type="button" data-stage="${i}">
        <span class="grow"><span class="name">${esc(s.code)} · ${esc(s.name)}</span><span class="sub">${esc([s.area, s.mode].filter(Boolean).join(' · '))}</span></span>
        ${ICON_CHEVRON}
      </button></li>`,
    )
    .join('');
  box.innerHTML =
    (stages.length ? `<div><h3 class="label">Stages</h3><ul class="rows">${stageRows}</ul></div>` : '') +
    (enemies.length ? `<div><h3 class="label">Enemies, with their usual stats</h3><ul class="rows">${enemyRows(enemies)}</ul></div>` : '');
  for (const node of $$('[data-stage]', box)) {
    node.addEventListener('click', () => {
      const { id, code, name, mode } = stages[Number(node.dataset.stage)];
      showStage({ id, code, name, mode }, query);
    });
  }
  wireEnemies(box, enemies, null);
}

// One row for each form of a boss, so picking takes a single tap.
const withForms = (enemies) =>
  enemies.flatMap((e) => (e.forms.length ? e.forms.map(({ def, res }, form) => ({ ...e, def, res, form })) : [{ ...e, form: null }]));

function enemyRows(enemies) {
  const { pick } = saved.enemy;
  const { def, res } = currentEnemy();
  return withForms(enemies)
    .map((e, i) => {
      const form = formOf(e);
      const chosen = pick?.name === e.name && formOf(pick)?.name === form?.name && def === e.def && res === e.res;
      return `<li><button class="row" type="button" data-enemy="${i}" aria-pressed="${chosen}">
        <span class="grow"><span class="name">${esc(e.name)}</span><span class="sub">${form ? `${esc(form.name)} · ` : ''}DEF ${num(e.def)} · RES ${num(e.res)}${form ? '' : ` · ${num(e.hp)} HP`}</span></span>
        ${rankTag(e.rank)}
      </button></li>`;
    })
    .join('');
}

function wireEnemies(box, enemies, stage) {
  const rows = withForms(enemies);
  for (const node of $$('[data-enemy]', box)) {
    node.addEventListener('click', () => pickEnemy(rows[Number(node.dataset.enemy)], stage));
  }
}

// The enemies of one stage, the boss first.
async function showStage(stage, query = '') {
  const mine = ++enemyLoads;
  const sheet = swapSheet(`
    <div class="sheet-head">
      <div class="grow"><h2>${esc(stage.code)} · ${esc(stage.name)}</h2>${stage.mode ? `<span class="faint small">${esc(stage.mode)}</span>` : ''}</div>
      <button class="icon-btn" type="button" data-close aria-label="Close">${ICON_CLOSE}</button>
    </div>
    <div id="stage-enemies"><p class="faint small">Getting the stage's enemies…</p></div>
    <button class="btn" type="button" id="other-stage">Pick another stage</button>`);
  $('#other-stage', sheet).addEventListener('click', () => showEnemySearch(query));
  const box = $('#stage-enemies', sheet);
  let enemies;
  try {
    enemies = await invoke('stage_enemies', { id: stage.id });
  } catch (err) {
    if (mine !== enemyLoads || !box.isConnected) return;
    box.innerHTML = `<div class="stack"><p class="error">Couldn't get this stage's enemies: ${esc(err)}.</p><button class="btn" type="button" id="stage-again">Try again</button></div>`;
    $('#stage-again', box).addEventListener('click', () => showStage(stage, query));
    return;
  }
  if (mine !== enemyLoads || !box.isConnected) return;
  if (!enemies?.length) {
    box.innerHTML = '<p class="muted small">There\'s no enemy list for this stage: it\'s from an old event. Search for the enemy by its name instead.</p>';
    return;
  }
  box.innerHTML = `<ul class="rows">${enemyRows(enemies)}</ul>`;
  wireEnemies(box, enemies, stage);
}

function pickEnemy({ name, rank, def, res, forms, form }, stage) {
  history.back();
  // Damage to this one alone: an attack that hits five enemies still hits
  // it once.
  setEnemy({ def, res, targets: 1, pick: { name, rank, stage, forms, form } });
}

// Counts against another enemy from here on, live or not.
async function setEnemy(enemy) {
  saved.enemy = enemy;
  persist();
  renderPicked();
  if (live?.shown) {
    $('#live-versus').innerHTML = versus();
    await tellEnemy();
    return;
  }
  for (const key of ['def', 'res', 'targets']) $(`#${key}`).value = saved.enemy[key];
  renderSquad();
}

// Tells the running watch whom to count against from here on.
async function tellEnemy() {
  let problem = '';
  try {
    await invoke('live_enemy', { squad: squadFor(), enemy: currentEnemy() });
  } catch (err) {
    problem = `Still counting against the enemy before: ${err}`;
  }
  const error = $('#live-enemy-error');
  if (!error) return;
  error.hidden = !problem;
  error.textContent = problem;
}

// ---------------------------------------------------------------- build sheet

async function openBuild(index, replace = false) {
  const member = saved.squad[index];
  if (!member) return;
  editing = { index, id: member.id, build: clone(member.build) };
  const html = '<div class="stack" id="build"><p class="faint small">Loading…</p></div>';
  if (replace && !layer.hidden) swapSheet(html);
  else openSheet(html);
  await renderBuild();
}

let buildRenders = 0;

async function renderBuild() {
  if (!editing) return;
  const mine = ++buildRenders;
  const { id, build } = editing;
  let op;
  try {
    op = await operatorDetail(id);
  } catch (err) {
    const box = $('#build');
    if (!box) return;
    box.innerHTML = `<p class="error">${esc(err)}</p><div class="actions"><button class="btn danger" type="button" id="remove">Remove</button></div>`;
    $('#remove', box).onclick = removeEditing;
    return;
  }
  let report = null;
  let error = null;
  try {
    report = await compute(id, build);
  } catch (err) {
    error = String(err);
  }
  const box = $('#build');
  if (!box || !editing || mine !== buildRenders) return;
  box.innerHTML = buildSheet(op, build, report, error);
  wireBuild(box, op);
  fillAvatars(box);
}

function buildSheet(op, b, report, error) {
  const elites = op.max_levels
    .map((_, e) => `<button type="button" data-elite="${e}" aria-pressed="${e === b.elite}">E${e}</button>`)
    .join('');
  const potentials = [1, 2, 3, 4, 5, 6]
    .map((p) => `<button type="button" data-potential="${p}" aria-pressed="${p === b.potential}">${p}</button>`)
    .join('');
  const skills = op.skills.length
    ? op.skills.map((skill, i) => skillCard(skill, i, b, report)).join('')
    : '<p class="faint small">This operator has no skills.</p>';
  const levelCap = maxSkillLevel(op, b);
  const skillLevels = Array.from({ length: levelCap }, (_, k) => k + 1)
    .map((l) => `<button type="button" data-skill-level="${l}" aria-pressed="${l === b.skill_level}">${l >= 8 ? `M${l - 7}` : l}</button>`)
    .join('');

  let modules = '';
  if (op.modules.length) {
    const choices = op.modules
      .map((m, i) => {
        const open = moduleUnlocked(m, b);
        const title = open ? m.name : `Unlocks at E${m.unlock_elite} Lv${m.unlock_level}`;
        return `<button type="button" data-module="${i}" aria-pressed="${b.module?.index === i}" title="${esc(title)}" ${open ? '' : 'disabled'}>${esc(m.type_name)}</button>`;
      })
      .join('');
    modules = `<div class="lbl" role="group" aria-label="Module">Module
        <div class="chips"><button type="button" data-module="" aria-pressed="${!b.module}">None</button>${choices}</div>
      </div>`;
    if (b.module && op.modules[b.module.index]) {
      const levels = Array.from({ length: op.modules[b.module.index].levels }, (_, k) => k + 1)
        .map((l) => `<button type="button" data-module-level="${l}" aria-pressed="${l === b.module.level}">${l}</button>`)
        .join('');
      modules += `<div class="lbl" role="group" aria-label="Module level">Module level<div class="chips">${levels}</div></div>`;
    }
  }

  let preview = '';
  if (report) {
    const chosen = b.skill != null ? report.skills[b.skill] : null;
    const skillPart =
      chosen && chosen.value != null
        ? `S${b.skill + 1} <span class="num accent">${chosen.approx ? '~' : ''}${num(chosen.value)}</span> <span class="faint small">${esc(chosen.unit)}</span>`
        : '';
    const none = op.deals_damage ? 'Pick a skill: only skills are counted' : 'Heals or supports: not counted in damage';
    preview = `<div class="preview">
        <span class="faint small">${versus()} · ATK ${num(report.stats.atk)} · attacks every ${report.stats.interval.toFixed(2)} s</span>
        <span>${skillPart || none}</span>
      </div>`;
  }

  return `
    <div class="sheet-head">
      ${tile(op, 56, b.elite, { big: true })}
      <div class="grow">
        <h2>${esc(op.name)}</h2>
        <span class="faint small">${op.rarity}★ ${esc(op.class)} · ${esc(capitalize(op.damage_type))}</span>
      </div>
      <button class="icon-btn" type="button" data-close aria-label="Close without saving">${ICON_CLOSE}</button>
    </div>
    <div class="grid2">
      <div class="lbl" role="group" aria-label="Promotion">Promotion<div class="seg">${elites}</div></div>
      <label class="lbl">Level (max ${op.max_levels[b.elite]})
        <input class="field num" id="level" type="number" inputmode="numeric" min="1" max="${op.max_levels[b.elite]}" value="${b.level}">
      </label>
    </div>
    <div class="grid21">
      <div class="lbl" role="group" aria-label="Potential">Potential<div class="chips">${potentials}</div></div>
      <label class="lbl">Trust %
        <input class="field num" id="trust" type="number" inputmode="numeric" min="0" max="200" value="${Math.round(b.trust_pct)}">
      </label>
    </div>
    <div class="lbl" role="radiogroup" aria-label="Skill">Skill<div class="skills">${skills}</div></div>
    ${levelCap ? `<div class="lbl" role="group" aria-label="Skill level">Skill level<div class="chips">${skillLevels}</div></div>` : ''}
    ${modules}
    ${report && op.deals_damage ? talentList(report.talents, b) : ''}
    ${error ? `<p class="error">${esc(error)}</p>` : ''}
    ${preview}
    <div class="actions">
      <button class="btn danger" type="button" id="remove">Remove</button>
      <button class="btn primary" type="button" id="done">Done</button>
    </div>`;
}

function skillCard(skill, i, b, report) {
  const row = report ? report.skills[i] : null;
  const locked = skill.unlock_elite > b.elite;
  let value = '';
  if (!locked && row && row.value != null) {
    value = `<span class="num">${row.approx ? '~' : ''}${num(row.value)}</span><span class="sub">${esc(row.unit)}${row.approx ? ', approx.' : ''}</span>`;
  } else if (!locked && row) {
    value = `<span class="sub">${esc(row.unit)}</span>`;
  }
  const sub = locked ? `Unlocks at E${skill.unlock_elite}` : row?.detail || '';
  return `<button class="skill" type="button" role="radio" aria-checked="${b.skill === i}" data-skill="${i}" ${locked ? 'disabled' : ''}>
      <span class="slot">S${i + 1}</span>
      <span class="grow"><span class="name">${esc(skill.name)}</span><span class="sub">${esc(sub)}</span></span>
      <span class="value">${value}</span>
    </button>`;
}

const TALENT_STATUS = {
  always: 'Always on',
  skill: 'During skills',
  'no-skill': 'Outside skills',
  others: 'Buffs teammates only',
};

// Talents that depend on the fight (the enemy, HP, positions...) are switches;
// the rest show when they count.
function talentList(talents, b) {
  if (!talents.length) return '';
  const on = b.talents_on || [];
  const cards = talents.map((t) => talentCard(t, on.includes(t.index))).join('');
  const switches = talents.some((t) => t.when === 'situational' && t.modeled !== 'none');
  return `<div class="lbl" role="group" aria-label="Talents">Talents
      <div class="talents">${cards}</div>
      ${switches ? '<span class="faint small">Switch on the ones that apply in your stage.</span>' : ''}
    </div>`;
}

function talentCard(t, on) {
  const text = `<span class="sub">${esc(t.description)}</span>`;
  const relevant = t.when !== 'locked' && t.when !== 'others';
  const note = t.modeled === 'partial' && relevant ? `<span class="note">Part of this isn't counted yet.</span>` : '';
  if (t.when === 'situational' && t.modeled !== 'none') {
    return `<button class="talent" type="button" role="switch" aria-checked="${on}" data-talent="${t.index}">
        <span class="talent-head"><span class="name">${esc(t.name)}</span><span class="switch" aria-hidden="true"></span></span>
        ${text}${note}
      </button>`;
  }
  let status = TALENT_STATUS[t.when] || '';
  if (t.when === 'locked') status = `Unlocks at ${t.unlock}`;
  else if (t.modeled === 'none' && t.when !== 'others') status = 'Not counted yet';
  return `<div class="talent${t.counted ? '' : ' off'}">
      <span class="talent-head"><span class="name">${esc(t.name)}</span><span class="status">${esc(status)}</span></span>
      ${text}${note}
    </div>`;
}

function wireBuild(box, op) {
  const b = editing.build;
  const update = (change) => () => {
    change();
    renderBuild();
  };
  for (const node of $$('[data-elite]', box)) node.onclick = update(() => setElite(op, b, Number(node.dataset.elite)));
  for (const node of $$('[data-potential]', box)) node.onclick = update(() => (b.potential = Number(node.dataset.potential)));
  for (const node of $$('[data-skill]', box)) {
    node.onclick = update(() => {
      const hadSkill = b.skill != null;
      b.skill = Number(node.dataset.skill);
      const cap = maxSkillLevel(op, b);
      b.skill_level = hadSkill ? Math.min(Math.max(b.skill_level, 1), cap) : cap;
    });
  }
  for (const node of $$('[data-skill-level]', box)) node.onclick = update(() => (b.skill_level = Number(node.dataset.skillLevel)));
  for (const node of $$('[data-module]', box)) {
    node.onclick = update(() => {
      if (node.dataset.module === '') {
        b.module = null;
        return;
      }
      const index = Number(node.dataset.module);
      const level = b.module?.index === index ? b.module.level : op.modules[index].levels;
      b.module = { index, level };
    });
  }
  for (const node of $$('[data-module-level]', box)) node.onclick = update(() => (b.module.level = Number(node.dataset.moduleLevel)));
  for (const node of $$('[data-talent]', box)) {
    node.onclick = update(() => {
      const index = Number(node.dataset.talent);
      const on = new Set(b.talents_on || []);
      if (on.has(index)) on.delete(index);
      else on.add(index);
      b.talents_on = [...on].sort((x, y) => x - y);
    });
  }
  $('#level', box).onchange = update(() => {
    b.level = clampInt($('#level', box).value, 1, op.max_levels[b.elite]);
    dropLockedModule(op, b);
  });
  $('#trust', box).onchange = update(() => (b.trust_pct = clampInt($('#trust', box).value, 0, 200)));
  $('#done', box).onclick = () => {
    saved.squad[editing.index].build = b;
    persist();
    history.back();
    renderSquad();
  };
  $('#remove', box).onclick = removeEditing;
}

function removeEditing() {
  if (!editing) return;
  saved.squad.splice(editing.index, 1);
  persist();
  history.back();
  renderSquad();
}

// Skill levels: up to 4 at E0, 7 at E1, masteries (8-10) at E2.
function maxSkillLevel(op, b) {
  if (b.skill == null || !op.skills[b.skill]) return 0;
  const cap = b.elite === 0 ? 4 : b.elite === 1 ? 7 : 10;
  return Math.min(op.skills[b.skill].levels, cap);
}

function lastUnlockedSkill(op, elite) {
  for (let i = op.skills.length - 1; i >= 0; i -= 1) {
    if (op.skills[i].unlock_elite <= elite) return i;
  }
  return null;
}

function moduleUnlocked(m, b) {
  return b.elite > m.unlock_elite || (b.elite === m.unlock_elite && b.level >= m.unlock_level);
}

function dropLockedModule(op, b) {
  if (b.module && !moduleUnlocked(op.modules[b.module.index], b)) b.module = null;
}

function setElite(op, b, elite) {
  b.elite = elite;
  b.level = op.max_levels[elite];
  if (b.skill == null || op.skills[b.skill].unlock_elite > elite) {
    b.skill = lastUnlockedSkill(op, elite);
    b.skill_level = Math.max(1, maxSkillLevel(op, b));
  } else {
    b.skill_level = Math.min(b.skill_level, maxSkillLevel(op, b));
  }
  dropLockedModule(op, b);
}

// ----------------------------------------------------------------------- live

// A game drawn smaller than this part of 1080 pixels tall has bars under
// its operators too small to read reliably.
const SMALL_GAME = 0.6;

let canLive = false; // this device has live mode
let wholeScreen = false; // it reads the whole screen, so there's no window to pick
let live = null; // while a watch runs: { stops, rows, unseen, shown }
let liveNote = ''; // why the last watch ended, for the home screen

const clock = (seconds) => {
  const whole = Math.max(0, Math.floor(seconds));
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
};

// What a window is, in a few words: the program it belongs to and its size.
function windowLine(w) {
  const size = w.minimized ? 'minimised' : `${w.width}×${w.height}`;
  return w.app ? `${w.app} · ${size}` : size;
}

async function openWindows() {
  // A start is still under way: picking another window would do nothing.
  if (live) return;
  const sheet = openSheet(`
    <div class="sheet-head">
      <h2 class="grow">Pick the game's window</h2>
      <button class="icon-btn" type="button" data-close aria-label="Close">${ICON_CLOSE}</button>
    </div>
    <p class="faint small">An emulator, or scrcpy showing your phone. Keep the whole window on screen, and not minimised.</p>
    <p class="error" id="windows-error" hidden></p>
    <ul class="rows" id="windows"><li class="empty faint small">Looking…</li></ul>`);
  const list = $('#windows', sheet);
  try {
    const windows = await invoke('live_windows');
    if (!list.isConnected) return;
    if (!windows.length) {
      list.innerHTML = '<li class="empty faint small">No windows found. Open the game first.</li>';
      return;
    }
    list.innerHTML = windows
      .map(
        (w) => `<li><button class="row" type="button" data-window="${esc(w.id)}">
        <span class="grow"><span class="name">${esc(w.title)}</span><span class="sub">${esc(windowLine(w))}</span></span>
        ${ICON_CHEVRON}
      </button></li>`,
      )
      .join('');
    for (const node of $$('[data-window]', list)) {
      node.addEventListener('click', () => startLive(Number(node.dataset.window)));
    }
  } catch (err) {
    if (list.isConnected) list.innerHTML = `<li class="empty error">${esc(err)}</li>`;
  }
}

async function startLive(windowId) {
  // One start at a time: a second would begin a second watch.
  if (live) return;
  const buttons = wholeScreen ? [$('#live')] : $$('#windows button');
  const error = wholeScreen ? $('#live-note') : $('#windows-error');
  for (const node of buttons) node.disabled = true;
  if (error) error.hidden = true;
  // Listening comes first, so nothing the watch says right away is missed.
  liveNote = '';
  const mine = { stops: [], rows: null, unseen: [], shown: false, last: null };
  live = mine;
  try {
    mine.stops = await Promise.all([
      listen('live-update', (event) => {
        if (live !== mine) return;
        mine.last = event.payload;
        if (mine.shown) renderLive(event.payload);
      }),
      // Sent only when the watch ends by itself: its window was closed, or
      // the phone stopped sharing its screen.
      listen('live-stopped', (event) => {
        if (live === mine) leaveLive(event.payload.reason);
      }),
    ]);
    const asked = { squad: squadFor(), enemy: currentEnemy() };
    const started = await invoke('live_start', {
      window: windowId,
      ...asked,
      panel: saved.panel,
    });
    if (live !== mine) return; // it ended while starting
    mine.unseen = started.unseen;
    // Only the window list is closed: another sheet opened meanwhile stays.
    if ($('#windows')) history.back();
    showLive();
    // Another enemy was picked while it was starting.
    if (JSON.stringify(asked) !== JSON.stringify({ squad: squadFor(), enemy: currentEnemy() })) await tellEnemy();
  } catch (err) {
    for (const stop of mine.stops) stop();
    if (live === mine) live = null;
    for (const node of buttons) node.disabled = false;
    if (error) {
      error.hidden = false;
      error.textContent = `Couldn't start: ${err}`;
    }
  }
}

// The squad with its builds, as live mode takes it.
function squadFor() {
  return saved.squad.map((member) => ({ id: member.id, build: withTargets(member.build) }));
}

function showLive() {
  const unseen = live.unseen.length
    ? `<p class="error">Not followed, because their picture couldn't be loaded: ${esc(live.unseen.join(', '))}. Check the connection and start again.</p>`
    : '';
  $('#app').innerHTML = `
    <header class="top">
      <h1>Live</h1>
      <span class="tag" id="live-state">Waiting</span>
    </header>
    <section class="card totals" aria-label="The whole squad">
      <div><span class="label">Squad DPS</span><span class="num" id="team-dps">0</span></div>
      <div><span class="label">Damage</span><span class="num" id="team-total">0</span></div>
      <div><span class="label">Game time</span><span class="num" id="live-clock">0:00</span></div>
    </section>
    <p class="muted small" id="live-hint" hidden></p>
    <section class="section" aria-labelledby="live-squad-title">
      <div class="section-head">
        <h2 class="label" id="live-squad-title">Operators</h2>
        <span class="faint small" id="live-versus">${versus()}</span>
      </div>
      <ul class="rows live" id="live-rows" aria-live="off"><li class="empty faint small">Waiting for the first picture…</li></ul>
      ${unseen}
    </section>
    <section class="section" aria-labelledby="enemy-title">
      <h2 class="label" id="enemy-title">Enemy</h2>
      <div id="picked"></div>
      <p class="faint small">Changing it counts from then on. Damage counted before stays.</p>
      <p class="error" id="live-enemy-error" hidden></p>
    </section>
    <section class="section" aria-labelledby="panel-title">
      <h2 class="label" id="panel-title">Panel over the game</h2>
      <div class="seg" id="panel-choice" role="group" aria-labelledby="panel-title">
        <button type="button" data-panel="left">Left</button>
        <button type="button" data-panel="right">Right</button>
        <button type="button" data-panel="off">Off</button>
      </div>
      <p class="error" id="panel-error" hidden></p>
    </section>
    <div class="actions">
      <button class="btn" id="new-battle" type="button">New battle</button>
      <button class="btn danger" id="stop-live" type="button">Stop</button>
    </div>
    <p class="faint small" id="live-foot"></p>
    <p class="small note" id="live-small" hidden>The game is drawn small here, so skills may be missed. Make its window bigger if you can.</p>`;
  for (const node of $$('[data-panel]')) node.addEventListener('click', () => choosePanel(node.dataset.panel));
  markPanel();
  renderPicked();
  $('#new-battle').addEventListener('click', () => invoke('live_new_battle'));
  $('#stop-live').addEventListener('click', async () => {
    const mine = live;
    $('#stop-live').disabled = true;
    try {
      await invoke('live_stop');
    } finally {
      if (live === mine) leaveLive(null);
    }
  });
  live.shown = true;
  if (live.last) renderLive(live.last);
}

function markPanel() {
  const chosen = saved.panel.show ? saved.panel.side : 'off';
  for (const node of $$('[data-panel]')) node.setAttribute('aria-pressed', String(node.dataset.panel === chosen));
}

async function choosePanel(choice) {
  saved.panel = choice === 'off' ? { ...saved.panel, show: false } : { show: true, side: choice };
  persist();
  markPanel();
  const error = $('#panel-error');
  try {
    await invoke('live_panel', { panel: saved.panel });
    if (error) error.hidden = true;
  } catch (err) {
    if (error) {
      error.hidden = false;
      error.textContent = String(err);
    }
  }
}

// What the tag in the corner says for each thing the screen can show.
const LIVE_STATES = {
  looking: { tag: 'Waiting', hint: 'Waiting for the stage to start. Open one in the game.' },
  battle: { tag: '', hint: '' },
  paused: { tag: 'Paused', hint: '' },
  away: { tag: 'No battle', hint: 'No battle on screen now. These are the numbers of the last one.' },
  hidden: { tag: 'Hidden', hint: "No pictures are coming from the game's window. If it's minimised or hidden, bring it back." },
};

// Where the screen itself is read, some hints are different.
const PHONE_HINTS = {
  looking: 'Waiting for the stage to start. Open the game and go into one.',
  hidden: 'No pictures are coming from the screen. Go back to the game to carry on.',
};

function renderLive(update) {
  if (!$('#live-rows')) return;
  const battle = update.battle;
  const state = { ...(LIVE_STATES[update.screen] || LIVE_STATES.looking) };
  if (wholeScreen && PHONE_HINTS[update.screen]) state.hint = PHONE_HINTS[update.screen];
  const tag = $('#live-state');
  tag.textContent = update.screen === 'battle' ? `${battle.speed}×` : state.tag;
  tag.classList.toggle('on', update.screen === 'battle');
  tag.classList.toggle('wait', update.screen === 'paused' || update.screen === 'hidden');
  const hint = $('#live-hint');
  hint.hidden = !state.hint;
  hint.textContent = state.hint;
  $('#team-dps').textContent = num(battle.team_live_dps);
  $('#team-total').textContent = num(battle.team_total_damage);
  $('#live-clock').textContent = clock(battle.game_time);
  $('#live-foot').textContent = update.width
    ? `Reading a ${update.width}×${update.height} picture, ${Math.round(update.pictures_per_second)} a second.`
    : '';
  $('#live-small').hidden = !(update.scale != null && update.scale < SMALL_GAME);

  if (!live.rows) {
    live.rows = new Map();
    buildLiveRows(battle.operators);
  }
  for (const o of battle.operators) {
    const row = live.rows.get(o.id);
    if (!row) continue;
    row.node.classList.toggle('off', !o.deployed);
    row.node.classList.toggle('casting', o.skill_active);
    row.dps.textContent = o.skill_active ? num(o.live_dps) : '–';
    let what = 'Not placed yet';
    if (o.skill_active) what = 'Skill on';
    else if (o.deployed) what = 'Skill off';
    else if (o.time_deployed > 0) what = 'Off the field';
    if (o.bursts) what += ` · ${o.bursts} skill ${o.bursts === 1 ? 'use' : 'uses'}`;
    row.state.textContent = what;
    row.total.textContent = `${num(o.total_damage)} damage`;
  }
}

// One row per operator, in squad order, so the rows never jump about.
async function buildLiveRows(operators) {
  const mine = live;
  const list = $('#live-rows');
  const rows = await Promise.all(
    operators.map(async (o) => {
      const member = saved.squad.find((m) => m.id === o.id);
      const elite = member ? member.build.elite : 0;
      let picture = '';
      try {
        picture = tile(await operatorDetail(o.id), 36, elite);
      } catch (_) {
        // No picture, then: the name is enough.
      }
      return `<li class="off" data-op="${esc(o.id)}"><div class="row">
        ${picture}
        <span class="grow"><span class="name">${esc(o.name)}</span><span class="sub" data-state>Not placed yet</span></span>
        <span class="value"><span class="num" data-dps>–</span><span class="sub" data-total>0 damage</span></span>
      </div></li>`;
    }),
  );
  if (live !== mine || !list.isConnected) return;
  list.innerHTML = rows.join('');
  for (const node of $$('[data-op]', list)) {
    mine.rows.set(node.dataset.op, {
      node,
      dps: $('[data-dps]', node),
      state: $('[data-state]', node),
      total: $('[data-total]', node),
    });
  }
  fillAvatars(list);
  if (mine.last) renderLive(mine.last);
}

function leaveLive(reason) {
  if (!live) return;
  for (const stop of live.stops) stop();
  live = null;
  liveNote = reason ? `Live stopped: ${reason}.` : '';
  if ($('#windows')) history.back();
  showHome();
}

// ----------------------------------------------------------------------- boot

async function boot() {
  try {
    const status = await invoke('status');
    canLive = Boolean(status.live);
    wholeScreen = Boolean(status.whole_screen);
    // A page that was reloaded knows nothing of a watch it started before:
    // it's ended here, or it would run on with nothing to stop it.
    if (canLive) await invoke('live_stop').catch(() => {});
    if (status.ready) showHome();
    else showFirstRun(status);
  } catch (err) {
    $('#app').innerHTML = `<p class="error">The app couldn't start: ${esc(err)}</p>`;
  }
}

boot();
