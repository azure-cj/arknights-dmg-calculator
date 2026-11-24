'use strict';

// Live DPS: squad, builds and DPS numbers. The math happens in Rust; this page
// calls it through the Tauri commands in src-tauri/src/lib.rs.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const STORE_KEY = 'livedps.v1';
const DEFAULT_ENEMY = { def: 300, res: 20, targets: 1 };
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
      return { squad: value.squad, enemy: { ...DEFAULT_ENEMY, ...value.enemy } };
    }
  } catch (_) {
    // First run, or storage isn't readable.
  }
  return { squad: [], enemy: { ...DEFAULT_ENEMY } };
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

function compute(id, build) {
  const targets = Math.max(1, Math.round(Number(saved.enemy.targets) || 1));
  return invoke('compute', { id, build: { ...build, targets }, enemy: currentEnemy() });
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
    ? "This version of the app reads more from the game data, like talents, so it needs a fresh copy. It's about 2.5 MB. Your squad stays as it is."
    : "First, the app downloads the game data: every operator, skill and module from the English server. It's about 2.5 MB and stays on this phone.";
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
    <section class="card" aria-labelledby="overlay-title">
      <span class="soon">Coming next</span>
      <h2 id="overlay-title">Live overlay</h2>
      <p>The panel that floats over your battle isn't built yet: the app first has to learn to read the battle screen. For now, set up your squad and compare their damage.</p>
    </section>
    <section class="section" aria-labelledby="squad-title">
      <div class="section-head">
        <h2 class="label" id="squad-title">Squad · <span id="squad-count">0</span></h2>
        <span class="faint small" id="versus"></span>
      </div>
      <ul class="rows" id="squad"></ul>
      <button class="btn dashed" id="add" type="button">+ Add operator</button>
    </section>
    <section class="section" aria-labelledby="enemy-title">
      <h2 class="label" id="enemy-title">Enemy to compare against</h2>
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
      persist();
      renderSquad();
    });
  }
  $('#add').addEventListener('click', openSearch);
  renderSquad();
}

let squadRenders = 0;

async function renderSquad() {
  const list = $('#squad');
  if (!list) return;
  const mine = ++squadRenders;
  const enemy = currentEnemy();
  $('#squad-count').textContent = saved.squad.length;
  $('#versus').textContent = `vs DEF ${num(enemy.def)} · RES ${num(enemy.res)}`;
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
    const enemy = currentEnemy();
    const chosen = b.skill != null ? report.skills[b.skill] : null;
    const skillPart =
      chosen && chosen.value != null
        ? ` · S${b.skill + 1} <span class="num accent">${chosen.approx ? '~' : ''}${num(chosen.value)}</span> <span class="faint small">${esc(chosen.unit)}</span>`
        : '';
    const normal = op.deals_damage
      ? `Normal <span class="num">${report.normal_approx ? '~' : ''}${num(report.normal_dps)}</span> DPS`
      : 'Heals or supports: not counted in damage';
    preview = `<div class="preview">
        <span class="faint small">vs DEF ${num(enemy.def)} · RES ${num(enemy.res)} · ATK ${num(report.stats.atk)} · attacks every ${report.stats.interval.toFixed(2)} s</span>
        <span>${normal}${op.deals_damage ? skillPart : ''}</span>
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

// ----------------------------------------------------------------------- boot

async function boot() {
  try {
    const status = await invoke('status');
    if (status.ready) showHome();
    else showFirstRun(status);
  } catch (err) {
    $('#app').innerHTML = `<p class="error">The app couldn't start: ${esc(err)}</p>`;
  }
}

boot();
