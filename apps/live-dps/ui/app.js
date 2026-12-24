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
// The panel over the game in live mode: shown or not, at which edge, how big,
// with everyone or only the skills that are on, and (on PC) how far down.
const DEFAULT_PANEL = { show: true, side: 'left', size: 'medium', only_skills: false, down: 0.16 };
// How many builds of operators no longer in the squad are remembered.
const KEPT_MOST = 60;
const SIZES = { small: 'Small', medium: 'Medium', large: 'Large' };
const CLASSES = ['Vanguard', 'Guard', 'Defender', 'Sniper', 'Caster', 'Medic', 'Supporter', 'Specialist'];
const RARITY_COLOR = { 6: '#F2A33A', 5: '#E8C547', 4: '#B79CFF', 3: '#4CC3FF', 2: '#9FD27A', 1: '#AEB6C2' };
const integer = new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 });

const ICON_CLOSE =
  '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>';
const ICON_CHEVRON =
  '<svg class="chev" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 18l6-6-6-6"/></svg>';

const ICON_CHECK =
  '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 13l4 4L19 7"/></svg>';
const ICON_PLUS =
  '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>';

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
      if (!SIZES[panel.size]) panel.size = 'medium';
      panel.show = Boolean(panel.show);
      panel.only_skills = Boolean(panel.only_skills);
      panel.down = Number(panel.down) || DEFAULT_PANEL.down;
      // Older versions let the same operator in twice, which the game doesn't.
      const squad = value.squad.filter((member, i, all) => all.findIndex((other) => other.id === member.id) === i);
      // `last` is the last battle's result, `told` whether the first start
      // was explained, `kept` the builds of operators taken out of the squad.
      return { squad, enemy: { ...DEFAULT_ENEMY, ...value.enemy }, panel, last: value.last || null, told: Boolean(value.told), kept: keptBuilds(value.kept) };
    }
  } catch (_) {
    // First run, or storage isn't readable.
  }
  return { squad: [], enemy: { ...DEFAULT_ENEMY }, panel: { ...DEFAULT_PANEL }, last: null, told: false, kept: [] };
}

// The builds of operators that were taken out of the squad, newest last:
// one that comes back is as the player had set it. Only so many are kept.
function keptBuilds(list) {
  if (!Array.isArray(list)) return [];
  return list.filter((one) => one && typeof one.id === 'string' && one.build).slice(-KEPT_MOST);
}

function persist() {
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify(saved));
  } catch (_) {
    // Storage unavailable: the squad lasts until the app closes.
  }
}

// ------------------------------------------------------------- pressed or not

// A field says it changed as soon as something else is pressed. Drawing the
// page anew at that moment would take the pressed button away before its
// click, so that waits until the mouse button is up again.
let pressed = false;
let waiting = [];

function released() {
  pressed = false;
  const ready = waiting;
  waiting = [];
  // The click itself comes right after this event.
  setTimeout(() => ready.forEach((go) => go()));
}

window.addEventListener('pointerdown', () => (pressed = true), true);
for (const end of ['pointerup', 'pointercancel', 'blur']) window.addEventListener(end, (event) => (end !== 'blur' || event.target === window) && released(), true);

const letGo = () => (pressed ? new Promise((go) => waiting.push(go)) : Promise.resolve());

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

// Whom the numbers are worked out against, in a few words.
function versus() {
  const { def, res } = currentEnemy();
  const { pick } = saved.enemy;
  if (!pick) return `vs DEF ${num(def)} · RES ${num(res)}`;
  const form = formOf(pick);
  return `vs ${pick.name}${form ? ` · ${form.name}` : ''}`;
}

// The enemy as live mode takes it: with the forms it can change to, so that
// the panel on the phone can switch them too.
function liveEnemy() {
  const { pick } = saved.enemy;
  return { ...currentEnemy(), forms: pick?.forms || [], form: pick?.form || 0 };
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
// While the build sheet is open: { id, build, ask (the build was never set,
// so the sheet asks for it), fresh (it isn't drawn yet) }.
let editing = null;
// While builds are asked for one after another: { ids, at }.
let tour = null;
// Who was in the squad when the list of operators was opened.
let squadBefore = null;
let openedFrom = null; // what had the focus before the sheet

function openSheet(html) {
  // Taking a step back is for the screen it was made on.
  $('.toast')?.remove();
  openedFrom = document.activeElement;
  layer.innerHTML =
    '<div class="scrim" data-close></div>' +
    `<section class="sheet" role="dialog" aria-modal="true"><div class="handle" aria-hidden="true"></div>${html}</section>`;
  layer.hidden = false;
  // Nothing behind the sheet can be reached or scrolled while it's open.
  $('#app').inert = true;
  document.documentElement.classList.add('sheet-open');
  // Android's back button goes back in history, so it closes the sheet.
  history.pushState({ sheet: true }, '');
  wireClose();
  wireDrag($('.sheet', layer));
  return $('.sheet', layer);
}

// The sheet's top can be pulled down to close it, as its handle promises.
function wireDrag(sheet) {
  let from = null;
  let by = 0;
  sheet.addEventListener('pointerdown', (event) => {
    if (!event.target.closest('.handle, .sheet-head') || event.target.closest('button')) return;
    from = event.clientY;
    by = 0;
    sheet.setPointerCapture(event.pointerId);
    sheet.style.transition = 'none';
  });
  sheet.addEventListener('pointermove', (event) => {
    if (from == null) return;
    by = Math.max(0, event.clientY - from);
    sheet.style.transform = `translateY(${by}px)`;
  });
  const done = () => {
    if (from == null) return;
    from = null;
    sheet.style.transition = '';
    sheet.style.transform = '';
    if (by > 80) history.back();
  };
  sheet.addEventListener('pointerup', done);
  sheet.addEventListener('pointercancel', () => {
    by = 0;
    done();
  });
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
  // What was being typed counts too: leaving the field saves it.
  if (layer.contains(document.activeElement)) document.activeElement.blur();
  layer.hidden = true;
  layer.innerHTML = '';
  $('#app').inert = false;
  document.documentElement.classList.remove('sheet-open');
  editing = null;
  const asked = Boolean(tour);
  tour = null;
  // Whatever was changed in it is saved already.
  renderSquad();
  if (openedFrom?.isConnected) openedFrom.focus({ preventScroll: true });
  // The button that asked for the builds is gone once they're all set.
  if (asked && document.activeElement === document.body) $('#live')?.focus({ preventScroll: true });
  // The list of operators was closed: the builds of the new ones come next.
  startTour(newlyAdded());
});

window.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && !layer.hidden) history.back();
});

// A short message above the bottom bar, with a way to take the step back.
let toastTimer = 0;

function toast(text, label, action) {
  $('.toast')?.remove();
  const node = document.createElement('div');
  node.className = 'toast';
  node.setAttribute('role', 'status');
  node.innerHTML = `<span>${esc(text)}</span><button type="button">${esc(label)}</button>`;
  $('button', node).onclick = () => {
    node.remove();
    action();
  };
  document.body.append(node);
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => node.remove(), 6000);
}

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
    await settleBuilds();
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
  $('#app').innerHTML = `
    <header class="top">
      <h1>Live DPS</h1>
      <span class="faint small">English server</span>
    </header>
    <div class="cols">
      <div class="col">
        ${canLive ? '' : notHereCard()}
        ${lastCard()}
        <section class="section" aria-labelledby="enemy-title">
          <h2 class="label" id="enemy-title">Stage and enemy</h2>
          <div id="picked"></div>
          <details class="fold" id="own-numbers">
            <summary><span class="grow">Set the numbers yourself</span><span class="faint" id="own-summary"></span>${ICON_CHEVRON}</summary>
            <div class="grid3">
              <label class="lbl">DEF<input class="field num" id="def" type="number" inputmode="numeric" min="0"></label>
              <label class="lbl">RES<input class="field num" id="res" type="number" inputmode="numeric" min="0" max="100"></label>
              <label class="lbl">Targets hit<input class="field num" id="targets" type="number" inputmode="numeric" min="1"></label>
            </div>
          </details>
        </section>
      </div>
      <section class="section col main" aria-labelledby="squad-title">
        <div class="section-head">
          <h2 class="label" id="squad-title">Squad</h2>
          <span class="faint small" id="squad-count"></span>
        </div>
        <ul class="rows" id="squad"></ul>
        ${canLive ? '' : unsetNote()}
        <button class="btn dashed" id="add" type="button">${ICON_PLUS} Add operators</button>
      </section>
      <div class="col rest">
        ${canLive ? panelSettings() : ''}
        <details class="fold">
          <summary><span class="grow">What the numbers count</span>${ICON_CHEVRON}</summary>
          <p class="faint small">Damage while a skill is on, worked out from the game's data for the build you set. Talents and class traits that depend on the fight count only when you switch them on in an operator's build. The best-known buffs from teammates count as if everyone is in range. Not counted yet: module effects beyond stats, and the less common team buffs. It stays an estimate: the game shows no damage numbers to read.</p>
        </details>
      </div>
    </div>
    ${
      canLive
        ? `<div class="dock">
      <p class="error" id="live-note"${liveNote ? '' : ' hidden'}>${esc(liveNote)}</p>
      ${unsetNote()}
      <button class="btn primary" id="live" type="button">Start live</button>
      <p class="faint small" id="ready"></p>
    </div>`
        : ''
    }`;
  for (const key of ['def', 'res', 'targets']) {
    $(`#${key}`).addEventListener('change', (event) => {
      saved.enemy[key] = Number(event.target.value) || 0;
      // Other numbers than the picked enemy's: it's no longer that one.
      if (key !== 'targets') saved.enemy.pick = null;
      persist();
      letGo().then(renderPicked);
      renderSquad();
    });
  }
  renderPicked();
  wirePanel();
  $('#last')?.addEventListener('click', openLast);
  $('#add').addEventListener('click', openSearch);
  $('#live')?.addEventListener('click', nextStep);
  $('#set-builds').addEventListener('click', () => startTour(saved.squad.filter(unset).map((member) => member.id)));
  renderSquad();
}

// Said next to the start while operators are counted with a build nobody
// set: what that means for the numbers, and the way to set them.
function unsetNote() {
  return `<div class="nudge" id="unset-note" hidden>
      <p id="unset-text"></p>
      <button class="btn" id="set-builds" type="button">Set builds</button>
    </div>`;
}

function markUnset() {
  const note = $('#unset-note');
  if (!note) return;
  const count = saved.squad.filter(unset).length;
  note.hidden = !count;
  note.parentElement.classList.toggle('nudged', count > 0);
  if (!count) return;
  const one = count === 1;
  $('#unset-text').innerHTML = `${count} ${one ? 'operator is' : 'operators are'} counted as fully raised. <span class="more">Set ${one ? 'its build' : 'their builds'} for closer numbers.</span>`;
  $('#set-builds').textContent = one ? 'Set build' : 'Set builds';
}

// The button at the bottom always does what comes next.
function nextStep() {
  if (!saved.squad.length) openSearch();
  else if (!wholeScreen) openWindows();
  else if (!saved.told) explainStart();
  else startLive(0);
}

// Android asks for three things in a row, two of them on pages of its own:
// said once, before the first of them appears.
function explainStart() {
  const sheet = openSheet(`
    <div class="sheet-head">
      <h2 class="grow">Before the first start</h2>
      <button class="icon-btn" type="button" data-close aria-label="Close">${ICON_CLOSE}</button>
    </div>
    <p class="muted">Android will ask you for these, one after the other:</p>
    <ol class="steps">
      ${saved.panel.show ? '<li><b>Display over other apps</b><span>Shows the numbers on top of the game. Switch it on for Live DPS, then come back here.</span></li>' : ''}
      <li><b>Notifications</b><span>Lets you stop live mode without opening the app.</span></li>
      <li><b>Sharing your screen</b><span>How the app sees the battle. The pictures are read on this phone and never sent anywhere. Android asks this every time.</span></li>
    </ol>
    <p class="muted">Then open the game and start your stage.</p>
    <button class="btn primary" type="button" id="understood">Continue</button>`);
  $('#understood', sheet).addEventListener('click', () => {
    saved.told = true;
    persist();
    history.back();
    startLive(0);
  });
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
      ${formSwitch(pick)}`
    : `<button class="card picked" id="pick-enemy" type="button">
        <span class="grow"><span class="name">Pick your stage</span><span class="sub">Then its boss, or the enemy you want to hit</span></span>
        ${ICON_CHEVRON}
      </button>`;
  $('#pick-enemy').addEventListener('click', openEnemies);
  for (const node of $$('[data-form]', box)) {
    node.addEventListener('click', () => {
      const form = Number(node.dataset.form);
      const { def, res } = pick.forms[form];
      setEnemy({ ...saved.enemy, def, res, pick: { ...pick, form } });
      $(`[data-form="${form}"]`)?.focus();
    });
  }
  const own = $('#own-summary');
  if (!own) return;
  const { def, res } = currentEnemy();
  const targets = Math.max(1, Math.round(Number(saved.enemy.targets) || 1));
  own.textContent = `DEF ${num(def)} · RES ${num(res)}${targets > 1 ? ` · ${targets} hit` : ''}`;
  for (const key of ['def', 'res', 'targets']) $(`#${key}`).value = saved.enemy[key];
}

// The boss's forms, to switch between while it's being fought.
function formSwitch(pick) {
  if (!pick.forms?.length) return '';
  const buttons = pick.forms.map(
    (form, i) => `<button type="button" data-form="${i}" aria-pressed="${i === pick.form}">${esc(form.name)}<span>DEF ${num(form.def)} · RES ${num(form.res)}</span></button>`,
  );
  const how = wholeScreen && saved.panel.show ? 'tap its form on the panel over the game, or here' : 'tap its new form here';
  return `<div class="seg forms" role="group" aria-label="Form of ${esc(pick.name)}">${buttons.join('')}</div>
    <p class="faint small">When it changes in the fight, ${how}.</p>`;
}

const stageLine = (stage) => [stage.code, stage.name, stage.mode].filter(Boolean).join(' · ');
const rankTag = (rank) => (rank === 'normal' ? '' : `<span class="rank ${rank === 'boss' ? 'boss' : ''}">${rank === 'boss' ? 'Boss' : 'Elite'}</span>`);

// In place of live mode where the device doesn't have it.
function notHereCard() {
  return `
    <section class="card" aria-labelledby="overlay-title">
      <h2 id="overlay-title">No live mode on this device</h2>
      <p>Counting damage while you play works on Android and Windows. You can still set up your squad here and compare their damage.</p>
    </section>`;
}

let squadRenders = 0;

async function renderSquad() {
  const list = $('#squad');
  if (!list) return;
  const mine = ++squadRenders;
  const count = saved.squad.length;
  $('#squad-count').textContent = count ? `${count} · DPS while the skill is on` : '';
  // With nobody in the squad, the button at the bottom is the one that adds.
  $('#add').hidden = canLive && !count;
  markStart();
  markUnset();
  if (!count) {
    list.innerHTML = '<li class="empty faint">No operators yet. Add the ones you bring, then set each one\'s build: the numbers are only right for your own.</li>';
    return;
  }
  const rows = await Promise.all(saved.squad.map(squadRow));
  await letGo();
  if (mine !== squadRenders) return;
  const focused = focusedIn(list);
  list.innerHTML = rows.join('');
  for (const node of $$('[data-member]', list)) node.addEventListener('click', () => openBuild(node.dataset.member));
  fillAvatars(list);
  if (focused) $(focused, list)?.focus({ preventScroll: true });
}

// The button at the bottom of the home screen, and the line under it.
function markStart() {
  const start = $('#live');
  if (!start) return;
  const count = saved.squad.length;
  start.disabled = Boolean(live);
  if (live) start.textContent = 'Starting…';
  else start.textContent = count ? 'Start live' : 'Add operators';
  $('#ready').textContent = count ? `${count} ${count === 1 ? 'operator' : 'operators'} ${versus()}` : 'Add the operators you bring, then start.';
}

async function squadRow(member) {
  try {
    const op = await operatorDetail(member.id);
    const report = await compute(member.id, member.build);
    const h = report.headline;
    const value = h.value == null ? h.label : `${h.approx ? '~' : ''}${num(h.value)}`;
    const unit = h.value == null ? 'not counted' : `${h.label}${h.approx ? ', approx.' : ''}`;
    // A build nobody set is said to be one, in place of the class.
    const summary = unset(member)
      ? `<span class="sub flagged"><span class="unset">Build not set</span><span>${esc(buildSummary(op, member.build, false))}</span></span>`
      : `<span class="sub">${esc(buildSummary(op, member.build))}</span>`;
    return `<li><button class="row" type="button" data-member="${esc(member.id)}">
        ${tile(op, 40, member.build.elite)}
        <span class="grow"><span class="name">${esc(op.name)}</span>${summary}</span>
        <span class="value"><span class="num">${esc(value)}</span><span class="sub">${esc(unit)}</span></span>
        ${ICON_CHEVRON}
      </button></li>`;
  } catch (err) {
    return `<li><button class="row" type="button" data-member="${esc(member.id)}">
        <span class="grow"><span class="name">${esc(member.id)}</span><span class="sub error">${esc(err)}</span></span>
        ${ICON_CHEVRON}
      </button></li>`;
  }
}

function buildSummary(op, b, withClass = true) {
  const parts = [`E${b.elite} ${b.level}`];
  if (withClass) parts.unshift(op.class);
  if (b.skill != null && op.skills[b.skill]) parts.push(`S${b.skill + 1} ${skillLevelName(b.skill_level)}`);
  if (b.module && op.modules[b.module.index]) parts.push(`${op.modules[b.module.index].type_name} ${b.module.level}`);
  return parts.join(' · ');
}

// ------------------------------------------------------- builds set, or not

// Every operator starts fully raised, which few are: the numbers are only
// right once the player has set the build. `confirmed` on a squad member says
// whether they did.
const unset = (member) => member.confirmed === false;

// Whether two builds are the same, but for the number of targets (which is
// the enemy's to say).
function sameBuild(a, b) {
  const module = (m) => (m ? `${m.index}:${m.level}` : '');
  return (
    ['elite', 'level', 'potential', 'skill', 'skill_level'].every((key) => (a[key] ?? null) === (b[key] ?? null)) &&
    Math.round(a.trust_pct) === Math.round(b.trust_pct) &&
    module(a.module) === module(b.module) &&
    String(a.talents_on || []) === String(b.talents_on || [])
  );
}

// A squad saved before builds were asked for says nothing about them: a
// build that was changed from the fully raised start is the player's own,
// one that wasn't is not.
async function settleBuilds() {
  const open = saved.squad.filter((member) => typeof member.confirmed !== 'boolean');
  if (!open.length) return;
  await Promise.all(
    open.map(async (member) => {
      try {
        const start = await invoke('default_build', { id: member.id });
        if (typeof member.confirmed !== 'boolean') member.confirmed = !sameBuild(member.build, start);
      } catch (_) {
        // Not in the game data any more: its row says so.
      }
    }),
  );
  persist();
}

function confirmBuild(id) {
  const member = saved.squad.find((one) => one.id === id);
  if (!member || member.confirmed === true) return;
  member.confirmed = true;
  persist();
}

// An operator taken out of the squad: a build the player set is remembered
// for when it comes back.
function keepBuild(member) {
  if (unset(member)) return;
  saved.kept = [...saved.kept.filter((one) => one.id !== member.id), { id: member.id, build: member.build }].slice(-KEPT_MOST);
}

const dropKept = (id) => (saved.kept = saved.kept.filter((one) => one.id !== id));

// The operators added since the list of them was opened whose build isn't
// set: one that came back with its build isn't asked again.
function newlyAdded() {
  const before = squadBefore;
  squadBefore = null;
  if (!before) return [];
  return saved.squad.filter((member) => !before.has(member.id) && unset(member)).map((member) => member.id);
}

// Asks for the builds of these operators, one after another.
function startTour(ids) {
  const list = ids.filter((id) => saved.squad.some((member) => member.id === id));
  if (!list.length) return;
  tour = { ids: list, at: 0 };
  openBuild(list[0]);
}

// On to the next build, or out after the last.
function tourNext() {
  if (!tour) return;
  let member;
  do {
    tour.at += 1;
    member = saved.squad.find((one) => one.id === tour.ids[tour.at]);
  } while (!member && tour.at < tour.ids.length);
  if (!member) {
    history.back();
    return;
  }
  editing = { id: member.id, build: clone(member.build), ask: true, fresh: true };
  renderBuild();
}

// --------------------------------------------------------------------- search

function openSearch() {
  squadBefore = new Set(saved.squad.map((member) => member.id));
  const sheet = openSheet(`
    <div class="sheet-head">
      <h2 class="grow">Add operators</h2>
      <button class="icon-btn" type="button" data-close aria-label="Close">${ICON_CLOSE}</button>
    </div>
    <input class="field" id="query" type="search" placeholder="Search by name" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Operator name">
    <div class="filters" id="classes" role="group" aria-label="Class">
      ${['All', ...CLASSES].map((name, i) => `<button type="button" data-class="${i ? name : ''}" aria-pressed="${!i}">${name}</button>`).join('')}
    </div>
    <p class="error" id="add-error" hidden></p>
    <ul class="rows" id="results"></ul>
    <div class="sheet-foot">
      <span class="grow muted small" id="added"></span>
      <button class="btn primary" type="button" id="add-done" data-close>Done</button>
    </div>`);
  sheet.classList.add('tall');
  const input = $('#query', sheet);
  let latest = 0;
  let wanted = '';
  const search = async () => {
    const mine = ++latest;
    let results = [];
    try {
      results = await invoke('search', { query: input.value, class: wanted || null });
    } catch (_) {
      // Shown as "no match".
    }
    if (mine === latest) showResults(results);
  };
  input.addEventListener('input', search);
  for (const node of $$('[data-class]', sheet)) {
    node.addEventListener('click', () => {
      wanted = node.dataset.class;
      for (const other of $$('[data-class]', sheet)) other.setAttribute('aria-pressed', String(other === node));
      search();
    });
  }
  markAdded();
  search();
  // On a phone the keyboard would hide the list there is to choose from.
  if (!wholeScreen) setTimeout(() => input.focus(), 60);
}

function showResults(results) {
  const list = $('#results');
  if (!list) return;
  if (!results.length) {
    list.innerHTML = '<li class="empty faint">No operator matches that.</li>';
    return;
  }
  // Pictures are only fetched once the list is short, to go easy on the wiki.
  const load = results.length <= 8;
  list.innerHTML = results
    .map(
      (op) => `<li><button class="row pickable" type="button" data-id="${esc(op.id)}">
        ${tile(op, 40, 2, { load })}
        <span class="grow"><span class="name">${esc(op.name)}</span><span class="sub">${op.rarity}★ ${esc(op.class)} · ${esc(capitalize(op.damage_type))}</span></span>
        <span class="mark">${ICON_PLUS}</span>
      </button></li>`,
    )
    .join('');
  for (const node of $$('[data-id]', list)) node.addEventListener('click', () => toggleOperator(node.dataset.id));
  markAdded();
  fillAvatars(list);
}

// Shows who in the list is in the squad, and how many that makes.
function markAdded() {
  const added = $('#added');
  if (!added) return;
  const inSquad = new Set(saved.squad.map((member) => member.id));
  added.textContent = inSquad.size ? `${inSquad.size} in your squad` : 'Tap to add';
  // The builds of the new ones are asked for next.
  const next = saved.squad.some((member) => squadBefore && !squadBefore.has(member.id) && unset(member));
  $('#add-done').textContent = next ? 'Next' : 'Done';
  for (const node of $$('#results [data-id]')) {
    const on = inSquad.has(node.dataset.id);
    if (node.getAttribute('aria-pressed') === String(on)) continue;
    node.setAttribute('aria-pressed', String(on));
    $('.mark', node).innerHTML = on ? ICON_CHECK : ICON_PLUS;
  }
}

// A tap adds an operator, another takes it out again: the list stays open,
// so a whole squad is a dozen taps.
async function toggleOperator(id) {
  const error = $('#add-error');
  if (error) error.hidden = true;
  const at = saved.squad.findIndex((member) => member.id === id);
  if (at >= 0) {
    keepBuild(saved.squad[at]);
    saved.squad = saved.squad.filter((member) => member.id !== id);
  } else {
    try {
      // As the player had it before, or fully raised until they say.
      const kept = saved.kept.find((one) => one.id === id);
      const member = kept ? { id, build: kept.build, confirmed: true } : { id, build: await invoke('default_build', { id }), confirmed: false };
      // A second tap may have been faster than the answer.
      if (saved.squad.some((other) => other.id === id)) return;
      saved.squad.push(member);
      dropKept(id);
    } catch (err) {
      if (error) {
        error.hidden = false;
        error.textContent = String(err);
      }
      return;
    }
  }
  persist();
  markAdded();
  // The list was closed before the answer came.
  if (layer.hidden) renderSquad();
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
    <input class="field" id="enemy-query" type="search" placeholder="Stage or enemy" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Stage or enemy">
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
  // Nothing can be picked before something is typed.
  setTimeout(() => input.focus(), 60);
}

function showFound({ stages, enemies }, query, problem) {
  const box = $('#enemy-results');
  if (!box) return;
  if (problem || (!stages.length && !enemies.length)) {
    const hint = query.trim() ? 'No stage or enemy matches that.' : "Type your stage's code, like 7-18, or its name. You can also search for an enemy.";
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
    await tellEnemy();
    return;
  }
  renderSquad();
}

// The form was switched on the panel over the game, or went back to the first
// with a new battle: live mode counts against it already, so the page only
// has to follow.
function formSwitched(form) {
  const { pick } = saved.enemy;
  if (!pick?.forms?.[form]) return;
  const { def, res } = pick.forms[form];
  saved.enemy = { ...saved.enemy, def, res, pick: { ...pick, form } };
  persist();
  renderPicked();
}

// Tells the running watch whom to count against from here on.
async function tellEnemy() {
  let problem = '';
  try {
    await invoke('live_enemy', { squad: squadFor(), enemy: liveEnemy() });
  } catch (err) {
    problem = `Still counting against the enemy before: ${err}`;
  }
  const error = $('#live-enemy-error');
  if (!error) return;
  error.hidden = !problem;
  error.textContent = problem;
}

// ---------------------------------------------------------------- build sheet

// Changes are saved as they're made, so there's no way to lose them. A build
// nobody set yet is asked for: saving it, or changing it, makes it the
// player's own.
async function openBuild(id) {
  const member = saved.squad.find((one) => one.id === id);
  if (!member) return;
  editing = { id, build: clone(member.build), ask: unset(member), fresh: true };
  openSheet('<div class="stack" id="build"><p class="faint small">Loading…</p></div>');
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
  await letGo();
  const box = $('#build');
  if (!box || !editing || mine !== buildRenders) return;
  const focused = focusedIn(box);
  const walk = tour ? { at: tour.at, of: tour.ids.length } : null;
  box.innerHTML = buildSheet(op, build, report, error, { ask: editing.ask, walk });
  wireBuild(box, op);
  fillAvatars(box);
  if (editing.fresh) {
    // A build that was just opened starts at its top, where its name is read.
    editing.fresh = false;
    const sheet = box.closest('.sheet');
    sheet.setAttribute('aria-labelledby', 'build-title');
    sheet.scrollTop = 0;
    $('#build-title', box).focus({ preventScroll: true });
  } else if (focused) {
    $(focused, box)?.focus({ preventScroll: true });
  }
}

// A selector for the control that has the focus, to find it again once the
// sheet is drawn anew.
function focusedIn(box) {
  const node = document.activeElement;
  if (!node || !box.contains(node)) return null;
  if (node.id) return `#${node.id}`;
  const [name] = node.getAttributeNames().filter((attribute) => attribute.startsWith('data-'));
  return name ? `${node.localName}[${name}="${node.getAttribute(name)}"]` : null;
}

// `ask`: the build was never set, so the sheet says why it matters and saves
// it. `walk`: it's one of several asked for in a row, { at, of }.
function buildSheet(op, b, report, error, { ask = false, walk = null } = {}) {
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

  // What the build comes to: always in sight at the bottom.
  let result = '';
  if (report) {
    const chosen = b.skill != null ? report.skills[b.skill] : null;
    result =
      chosen && chosen.value != null
        ? `<span><span class="num accent">${chosen.approx ? '~' : ''}${num(chosen.value)}</span> <span class="muted small">S${b.skill + 1} ${esc(chosen.unit)}</span></span><span class="faint small">${esc(versus())}</span>`
        : `<span class="muted small">${op.deals_damage ? 'Pick a skill: only skills are counted' : 'Heals or supports: not counted in damage'}</span>`;
  }
  const stats = report ? `<p class="faint small">ATK ${num(report.stats.atk)} · attacks every ${report.stats.interval.toFixed(2)} s</p>` : '';

  const more = walk ? walk.of - walk.at - 1 : 0;
  const title = walk
    ? `${esc(op.name)}'s build${walk.of > 1 ? ` <span class="step">(${walk.at + 1} of ${walk.of})</span>` : ''}`
    : esc(op.name);
  // Leaving the builds that are still to come is said in words.
  const close = more
    ? '<button class="text-btn" type="button" data-close>Skip all</button>'
    : `<button class="icon-btn" type="button" data-close aria-label="Close">${ICON_CLOSE}</button>`;
  let finish = '<button class="btn primary" type="button" data-close>Done</button>';
  if (ask) finish = `<button class="btn primary" type="button" id="save">${more ? 'Save and next' : 'Save'}</button>`;
  if (walk) finish = `<button class="btn" type="button" id="skip">Skip</button>${finish}`;

  return `
    <div class="sheet-head">
      ${tile(op, 56, b.elite, { big: true })}
      <div class="grow">
        <h2 id="build-title" tabindex="-1">${title}</h2>
        <span class="faint small">${op.rarity}★ ${esc(op.class)} · ${esc(capitalize(op.damage_type))}</span>
      </div>
      ${close}
    </div>
    ${ask ? '<p class="hint">The numbers are only right for your own build. This one starts fully raised.</p>' : ''}
    <div class="lbl" role="radiogroup" aria-label="Skill">Skill<div class="skills">${skills}</div></div>
    ${levelCap ? `<div class="lbl" role="group" aria-label="Skill level">Skill level<div class="chips five">${skillLevels}</div></div>` : ''}
    ${modules}
    <div class="lbl" role="group" aria-label="Promotion">Promotion<div class="seg">${elites}</div></div>
    <div class="grid2">
      <label class="lbl">Level (max ${op.max_levels[b.elite]})
        <input class="field num" id="level" type="number" inputmode="numeric" min="1" max="${op.max_levels[b.elite]}" value="${b.level}">
      </label>
      <label class="lbl">Trust %
        <input class="field num" id="trust" type="number" inputmode="numeric" min="0" max="200" value="${Math.round(b.trust_pct)}">
      </label>
    </div>
    <div class="lbl" role="group" aria-label="Potential">Potential<div class="chips six">${potentials}</div></div>
    ${stats}
    ${report && op.deals_damage ? talentList(report.talents, b) : ''}
    ${report ? teamList(report.team) : ''}
    ${error ? `<p class="error">${esc(error)}</p>` : ''}
    ${walk ? '' : '<button class="btn danger" type="button" id="remove">Remove from squad</button>'}
    <div class="sheet-foot${walk ? ' walk' : ''}">
      <span class="grow">${result}</span>
      ${finish}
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

// What the build does for its teammates' damage in live mode.
function teamList(team) {
  if (!team?.length) return '';
  const cards = team
    .map(
      (t) => `<div class="talent">
      <span class="talent-head"><span class="name">${esc(t.name)}</span><span class="status">${esc(t.when)}</span></span>
      <span class="sub">${esc(t.text)}</span>
    </div>`,
    )
    .join('');
  return `<div class="lbl" role="group" aria-label="For the team">For the team
      <div class="talents">${cards}</div>
      <span class="faint small">Counted for teammates in live mode, as if they are in range.</span>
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
  const { id, build: b } = editing;
  // What is still on screen from the build before does nothing to this one.
  const current = () => editing?.build === b;
  const update = (change) => () => {
    const member = saved.squad.find((one) => one.id === id);
    if (!member || !current()) return;
    change();
    member.build = clone(b);
    // Changed by the player: it's theirs now.
    member.confirmed = true;
    persist();
    renderBuild();
  };
  for (const node of $$('button[data-elite]', box)) {
    const elite = Number(node.dataset.elite);
    // The one it has already would only put the level back to the highest.
    if (elite !== b.elite) node.onclick = update(() => setElite(op, b, elite));
  }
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
  const remove = $('#remove', box);
  if (remove) remove.onclick = removeEditing;
  // Saved as it is: the build is the player's own, changed or not.
  const save = $('#save', box);
  if (save) {
    save.onclick = () => {
      if (!current()) return;
      confirmBuild(id);
      if (tour) tourNext();
      else history.back();
    };
  }
  const skip = $('#skip', box);
  if (skip) skip.onclick = () => current() && tourNext();
  wireClose();
}

async function removeEditing() {
  if (!editing) return;
  const { id } = editing;
  // A second tap before the sheet is gone does nothing.
  editing = null;
  const index = saved.squad.findIndex((member) => member.id === id);
  if (index < 0) return;
  const [gone] = saved.squad.splice(index, 1);
  keepBuild(gone);
  persist();
  history.back();
  const name = await operatorDetail(id).then((op) => op.name, () => 'Operator');
  toast(`${name} removed`, 'Undo', () => {
    if (saved.squad.some((member) => member.id === id)) return;
    saved.squad.splice(index, 0, gone);
    dropKept(id);
    persist();
    renderSquad();
  });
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

// ---------------------------------------------------------------- last battle

// Takes in the newest numbers of a watch. Damage only grows in a battle: when
// there's less of it, the numbers were started over, and what they were is
// kept. Whom it was dealt to is noted while it is: another enemy may be
// picked after the battle.
function follow(watch, update) {
  const before = watch.last?.battle.team_total_damage || 0;
  const now = update.battle.team_total_damage;
  if (now < before) keepResult(watch);
  if (now !== before) watch.versus = versus();
  watch.last = update;
}

// The numbers of a battle can still be looked at after it, and after live mode.
function keepResult(watch) {
  const { battle } = watch.last || {};
  if (!battle || !(battle.team_total_damage > 0)) return;
  saved.last = {
    versus: watch.versus,
    time: battle.game_time,
    total: battle.team_total_damage,
    operators: battle.operators
      .filter((o) => o.total_damage > 0)
      .map((o) => ({ id: o.id, name: o.name, total: o.total_damage, average: o.average_dps, skill: o.time_skill, bursts: o.bursts })),
  };
  persist();
}

function lastCard() {
  const { last } = saved;
  if (!last) return '';
  return `<button class="card picked" id="last" type="button">
      <span class="grow"><span class="name">Last battle</span><span class="sub">${esc(last.versus)} · ${clock(last.time)}</span></span>
      <span class="value"><span class="num">${num(last.total)}</span><span class="sub">damage</span></span>
      ${ICON_CHEVRON}
    </button>`;
}

async function openLast() {
  const { last } = saved;
  if (!last) return;
  const best = [...last.operators].sort((a, b) => b.total - a.total);
  const sheet = openSheet(`
    <div class="sheet-head">
      <div class="grow"><h2>Last battle</h2><span class="faint small">${esc(last.versus)} · ${clock(last.time)}</span></div>
      <button class="icon-btn" type="button" data-close aria-label="Close">${ICON_CLOSE}</button>
    </div>
    <p class="result"><span class="num">${num(last.total)}</span> <span class="muted">skill damage in all</span></p>
    <ul class="rows live" id="last-rows"></ul>
    <button class="btn danger" type="button" id="forget">Clear this result</button>`);
  $('#forget', sheet).addEventListener('click', () => {
    saved.last = null;
    persist();
    $('#last')?.remove();
    history.back();
  });
  const rows = await Promise.all(
    best.map(async (o) => {
      let picture = '';
      try {
        picture = tile(await operatorDetail(o.id), 40, saved.squad.find((m) => m.id === o.id)?.build.elite || 0);
      } catch (_) {
        // The name is enough.
      }
      const how = o.bursts ? `${o.bursts} skill ${o.bursts === 1 ? 'use' : 'uses'}` : `Skill on for ${Math.round(o.skill)} s · ${num(o.average)} a second`;
      return `<li><div class="row">
        ${picture}
        <span class="grow"><span class="name">${esc(o.name)}</span><span class="sub">${how}</span></span>
        <span class="value"><span class="num">${num(o.total)}</span><span class="sub">${Math.round((o.total / last.total) * 100)}%</span></span>
      </div><i class="share" style="width:${((o.total / best[0].total) * 100).toFixed(1)}%"></i></li>`;
    }),
  );
  const list = $('#last-rows', sheet);
  list.innerHTML = rows.join('');
  fillAvatars(list);
}

// -------------------------------------------------------- panel over the game

// How the panel looks. On the home screen as well as in live mode: whoever
// doesn't want it has to be able to say so before the first start.
function panelSettings() {
  const choice = (name, label, options) => `<div class="lbl" role="group" aria-label="${label}">${label}
        <div class="seg">${options.map(([value, text]) => `<button type="button" data-panel="${name}" data-value="${value}">${text}</button>`).join('')}</div>
      </div>`;
  return `<details class="fold" id="panel-box">
      <summary><span class="grow">Panel over the game</span><span class="faint" id="panel-summary"></span>${ICON_CHEVRON}</summary>
      <div class="stack">
        ${choice('side', 'Where', [['left', 'Left'], ['right', 'Right'], ['off', 'Off']])}
        ${choice('size', 'Size', Object.entries(SIZES))}
        ${choice('only_skills', 'Who', [['false', 'Everyone placed'], ['true', 'Skills that are on']])}
        ${
          wholeScreen
            ? '<p class="faint small">In the game, drag the panel by its top bar to move it, or tap the bar to fold it.</p>'
            : `<label class="lbl">How far down<input type="range" id="panel-down" min="12" max="60" step="1" value="${Math.round(saved.panel.down * 100)}"></label>`
        }
        <p class="muted small" id="panel-allow" hidden>If the panel doesn't appear over the game, press Stop and start live again: the app asks Android to allow it then.</p>
        <p class="error" id="panel-error" hidden></p>
      </div>
    </details>`;
}

function wirePanel() {
  if (!$('#panel-box')) return;
  for (const node of $$('[data-panel]')) {
    node.addEventListener('click', () => {
      const { panel: key, value } = node.dataset;
      if (key === 'side') changePanel(value === 'off' ? { show: false } : { show: true, side: value });
      else changePanel({ [key]: key === 'only_skills' ? value === 'true' : value });
    });
  }
  $('#panel-down')?.addEventListener('input', (event) => changePanel({ down: Number(event.target.value) / 100 }));
  markPanel();
}

function markPanel() {
  const { panel } = saved;
  const now = { side: panel.show ? panel.side : 'off', size: panel.size, only_skills: String(panel.only_skills) };
  for (const node of $$('[data-panel]')) {
    node.setAttribute('aria-pressed', String(node.dataset.value === now[node.dataset.panel]));
    // Off: there's nothing else to choose.
    if (node.dataset.panel !== 'side') node.disabled = !panel.show;
  }
  const down = $('#panel-down');
  if (down) down.disabled = !panel.show;
  $('#panel-summary').textContent = panel.show ? `${capitalize(panel.side)} · ${SIZES[panel.size]}` : 'Off';
}

let panelSent = Promise.resolve();

async function changePanel(change) {
  const wasShown = saved.panel.show;
  saved.panel = { ...saved.panel, ...change };
  persist();
  markPanel();
  if (!live) return;
  // Android only asks to allow the panel when live mode starts.
  const allow = $('#panel-allow');
  if (allow && saved.panel.show !== wasShown) allow.hidden = !saved.panel.show || live.withPanel;
  // One at a time, and only the newest: a slider asks many times a second.
  const asked = saved.panel;
  panelSent = panelSent.then(async () => {
    if (asked !== saved.panel) return;
    let problem = '';
    try {
      await invoke('live_panel', { panel: asked });
    } catch (err) {
      problem = String(err);
    }
    const error = $('#panel-error');
    if (!error) return;
    error.hidden = !problem;
    error.textContent = problem;
  });
}

// ----------------------------------------------------------------------- live

// A game drawn smaller than this part of 1080 pixels tall has bars under
// its operators too small to read reliably.
const SMALL_GAME = 0.6;

let canLive = false; // this device has live mode
let wholeScreen = false; // it reads the whole screen, so there's no window to pick
// While a watch runs, or starts: { stops, rows, unseen, shown, last, versus,
// pick (the enemy it began with), withPanel (it began with the panel on) }.
let live = null;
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
  const mine = { stops: [], rows: null, unseen: [], shown: false, last: null, versus: versus(), pick: saved.enemy.pick, withPanel: saved.panel.show };
  live = mine;
  startSays('');
  // Listening comes first, so nothing the watch says right away is missed.
  try {
    mine.stops = await Promise.all([
      listen('live-update', (event) => {
        if (live !== mine) return;
        follow(mine, event.payload);
        if (mine.shown) renderLive(event.payload);
      }),
      // Sent only when the watch ends by itself: its window was closed, or
      // the phone stopped sharing its screen.
      listen('live-stopped', (event) => {
        if (live === mine) leaveLive(event.payload.reason);
      }),
      // The boss's form was tapped on the panel, or a new battle began.
      listen('live-form', (event) => {
        if (live === mine) formSwitched(event.payload);
      }),
    ]);
    const asked = { squad: squadFor(), enemy: liveEnemy() };
    const { panel } = saved;
    const started = await invoke('live_start', { window: windowId, ...asked, panel });
    if (live !== mine) return; // it ended while starting
    mine.unseen = started.unseen;
    // Only the window list is closed: another sheet opened meanwhile stays.
    if ($('#windows')) history.back();
    showLive();
    // Another enemy was picked while it was starting.
    if (JSON.stringify(asked) !== JSON.stringify({ squad: squadFor(), enemy: liveEnemy() })) await tellEnemy();
    if (panel !== saved.panel) changePanel({});
  } catch (err) {
    for (const stop of mine.stops) stop();
    if (live !== mine) return;
    live = null;
    startSays(`Couldn't start: ${err}`);
  }
}

// How a start is going: on the home screen, and in the window list while
// that's open. The list can be closed before the answer comes.
function startSays(problem) {
  liveNote = problem;
  for (const error of [$('#live-note'), $('#windows-error')]) {
    if (!error) continue;
    error.hidden = !problem;
    error.textContent = problem;
  }
  for (const node of $$('#windows button')) node.disabled = Boolean(live);
  markStart();
}

// The squad with its builds, as live mode takes it.
function squadFor() {
  return saved.squad.map((member) => ({ id: member.id, build: withTargets(member.build) }));
}

function showLive() {
  $('.toast')?.remove();
  const unseen = live.unseen.length
    ? `<p class="error">Not followed, because their picture couldn't be loaded: ${esc(live.unseen.join(', '))}. Check the connection and start again.</p>`
    : '';
  $('#app').innerHTML = `
    <header class="top">
      <h1>Live</h1>
      <span class="tag" id="live-state">Waiting</span>
    </header>
    <div class="cols">
      <div class="col">
        <section class="card totals" aria-label="The whole squad">
          <div class="now"><span class="label">Squad DPS</span><span class="num" id="team-dps">0</span></div>
          <div><span class="label">Damage</span><span class="num" id="team-total">0</span></div>
          <div><span class="label">Time</span><span class="num" id="live-clock">0:00</span></div>
        </section>
        <p class="hint" id="live-hint" hidden></p>
        <p class="hint" id="live-small" hidden>The game is drawn small here, so skills may be missed. Make its window bigger if you can.</p>
        <section class="section" aria-labelledby="enemy-title">
          <h2 class="label" id="enemy-title">Enemy</h2>
          <div id="picked"></div>
          <p class="error" id="live-enemy-error" hidden></p>
        </section>
      </div>
      <section class="section col main" aria-labelledby="live-squad-title">
        <h2 class="label" id="live-squad-title">Operators</h2>
        <ul class="rows live" id="live-rows" aria-live="off"><li class="empty faint">Waiting for the first picture…</li></ul>
        <p class="faint small" id="live-team" hidden></p>
        ${unseen}
      </section>
      <div class="col rest">
        ${panelSettings()}
        <p class="faint small" id="live-foot"></p>
      </div>
    </div>
    <div class="dock two">
      <button class="btn" id="new-battle" type="button">New battle</button>
      <button class="btn danger" id="stop-live" type="button">Stop</button>
    </div>`;
  wirePanel();
  renderPicked();
  wireNewBattle($('#new-battle'));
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

// Starting over loses the numbers, so it takes a second tap when there are any.
function wireNewBattle(button) {
  let timer = 0;
  const calm = () => {
    clearTimeout(timer);
    timer = 0;
    button.textContent = 'New battle';
  };
  button.addEventListener('click', () => {
    if (!timer && live?.last?.battle.team_total_damage > 0) {
      button.textContent = 'Tap again to clear';
      timer = setTimeout(calm, 3000);
      return;
    }
    calm();
    invoke('live_new_battle');
  });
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
  // What operators are doing for each other right now.
  const helping = [...new Set(battle.auras || [])];
  const team = $('#live-team');
  if (team) {
    team.hidden = !helping.length;
    team.textContent = helping.length ? `Counted from teammates now: ${helping.join(', ')}.` : '';
  }

  if (!live.rows) {
    live.rows = new Map();
    buildLiveRows(battle.operators);
  }
  const best = Math.max(1, ...battle.operators.map((o) => o.total_damage));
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
    row.share.style.width = `${((o.total_damage / best) * 100).toFixed(1)}%`;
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
      </div><i class="share"></i></li>`;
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
      share: $('.share', node),
    });
  }
  fillAvatars(list);
  if (mine.last) renderLive(mine.last);
}

function leaveLive(reason) {
  if (!live) return;
  for (const stop of live.stops) stop();
  keepResult(live);
  // The form was for that fight: the next one starts as this one did.
  const { pick } = saved.enemy;
  if (pick?.forms?.length) formSwitched(live.pick?.name === pick.name ? live.pick.form : 0);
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
    if (status.ready) {
      await settleBuilds();
      showHome();
    } else {
      showFirstRun(status);
    }
  } catch (err) {
    $('#app').innerHTML = `<p class="error">The app couldn't start: ${esc(err)}</p>`;
  }
}

boot();
