# Arknights Live DPS Overlay

Shows estimated live DPS for each deployed operator while you play a stage
or run auto-deploy. It works on an **Android phone** and on **PC** (emulator,
or a phone mirrored to the PC).

> **Numbers are estimates.** Arknights shows no damage numbers and runs combat
> on the device, so real per-operator damage can only be read from the game's
> memory. That breaks the game's terms and risks a ban. Instead, this project
> reads the screen to see who is deployed, whose skill is on and how fast the
> game is running. It then works out each operator's theoretical DPS for that
> state from the game's own data.

## How it fits together

```
 game tables ─▶ akdata export ─▶ operators.json ─┐
 (excel/*.json)  (dps-data)       (bundle, ~4 MB) │ OperatorData + player's BuildChoice
                                                  ▼
                ┌──────────── dps-core (Rust, shared) ────────────┐
 screen frames ─▶ recognizer ─▶ BattleEvent ─▶ Battle tracker ───▶ BattleSnapshot ─▶ overlay
                │  (todo)                      + damage engine     (JSON)          │
                └──────────────────────────────────────────────────┘
   Android (Tauri 2 + Kotlin plugin)                           PC (Tauri 2)
   MediaProjection capture                                     Windows Graphics Capture of the
   overlay drawn over the game                                 emulator or scrcpy window
                                                               transparent click-through window
```

One Tauri 2 app (`apps/live-dps`) serves both platforms. It captures frames
and draws the snapshot, and all the logic lives in the shared Rust crates, so
a fix there reaches both.

| Crate | What it does |
|---|---|
| `crates/dps-core` | Damage formulas, stat math, and the live battle tracker |
| `crates/dps-data` | Reads the game tables, converts them to a compact bundle, and turns an operator plus build into a tracker setup |
| `crates/akdata` | Command-line tool: download tables and avatars, export the bundle, print an operator's DPS |
| `apps/live-dps` | The Tauri 2 app for Android and PC: squad, operator builds and DPS (the live overlay comes next) |

## Status

| Part | State |
|---|---|
| Damage engine: physical, arts and true damage, the 5% floor, DEF/RES ignore, ASPD, hits and targets | ✅ |
| Stats: level interpolation, trust (capped at 100%), potential, module | ✅ |
| Live tracker: deploy, retreat, skill on/off, 2x speed, pause, next-attack skills, instant skills | ✅ |
| Game data import: operators, stats, potentials, trust, skills (all levels), module stats | ✅ |
| Operator avatars from arknights.wiki.gg (base and Elite 2 art) | ✅ |
| App for Android and PC: squad, builds, DPS per skill, wiki avatars (`apps/live-dps`) | ✅ test builds from GitHub Actions |
| Screen recognizer (deploy bar, skill bars, speed and pause buttons) | ⏳ needs a screen recording from the real game |
| Live overlay (floating panel on Android, docked panel on PC) | ⏳ needs the recognizer |

## Phone app

GitHub builds the Android app on every push that touches `apps/live-dps` or
the engine crates ([workflow](.github/workflows/android.yml)), so no Android
Studio is needed. The APK goes to the **android-latest** pre-release.

1. On the phone, sign in to GitHub in the browser and open the repository's
   Releases page, then **Android test build (latest)**.
2. Download `LiveDPS.apk` and open it. Android asks once to allow installs
   from the browser.
3. On first launch the app downloads the game data (about 2.5 MB) from
   ArknightsAssets/ArknightsGamedata. Avatars come from arknights.wiki.gg as
   operators are shown. Neither is packed into the APK.

The APK is for 64-bit ARM phones (almost every phone from the last several
years). It's signed with the development key in
`apps/live-dps/signing/dev.p12` (password `android`), so new builds install
over old ones. That key is public, so use a private key before publishing
the app anywhere.

To run the same app on Windows: `cd apps/live-dps`, `npm install`, then
`npx tauri dev`.

## Try it

```bash
cargo run --release -p akdata -- fetch --server en    # ~50 MB into data/en/
cargo run --release -p akdata -- export --server en   # writes data/en/operators.json
cargo run --release -p akdata -- images               # ~30 MB of avatars into data/images/
cargo run --release -p akdata -- show Exusiai --def 300
```

```
Exusiai  [char_103_angel]  6-star Sniper (fastshot), Physical damage
Build    E2 Lv90, potential 1, trust 100%, no module
Stats    HP 1673  ATK 630  DEF 161  RES 0  interval 1.00s  ASPD 100
Enemy    DEF 300  RES 0

Normal attack          330 DPS   (330 per hit, every 1.00s)
 S1 Charging Mode              632 DPS averaged into normal attacks   [next-attack M3, 4 SP per attack, auto]
 S2 Shooting Mode             1950 DPS while active (15s)   [timed M3, 35 SP per second]
>S3 Overloading Mode          2208 DPS while active (15s)   [timed M3, 30 SP per second, auto]
```

`show` takes `--elite`, `--level`, `--potential`, `--trust`, `--skill`,
`--skill-level` (1-10 or M1-M3), `--module 1:3`, `--targets`, `--def` and
`--res`. Run `akdata --help` for details. Servers: `en`, `cn`, `jp`, `kr`, `tw`.

`images` looks up each operator's avatar on the wiki by English name
(`Exusiai icon.png`, `Exusiai Elite 2 icon.png`) and saves them by operator
id: `data/images/char_103_angel.png` and `char_103_angel_e2.png`.
`data/images/index.json` lists what was found; use
`OperatorImages::for_elite` to pick the right one for a build. Files already
downloaded are skipped, so re-running it only fetches new operators. Avatars
are keyed by id, so they work for every server's data.

Tests:

```bash
cargo test --workspace                        # unit tests + synthetic fixture tables
cargo test -p dps-data -- --ignored           # checks against the real tables in data/en
cargo run -p dps-core --example simulate      # scripted battle through the live tracker
```

## How skills are read

Each skill level's parameters are read generically. Every parameter falls
into one of three groups:

- **Applied:** ATK +%, ATK multiplier, ASPD, attack interval, hits per
  attack, max targets, DEF/RES ignore.
- **Ignored:** effects that don't change the operator's own damage (healing,
  block, DP, stun, slow, range, ...).
- **Unhandled:** anything else. It's listed on the skill, and the skill's
  numbers are marked approximate (`~` in `akdata show`).

The skill's type decides how the tracker uses it:

| Kind | Example | Tracker behaviour |
|---|---|---|
| Timed / ammo | Exusiai S3, Fuze S1 | Skill profile applies while the skill bar is active |
| Next-attack | Kroos S1, Power Strike | Averaged into normal attacks (1 in `SP cost + 1` attacks) |
| Instant | Ch'en S3 | One burst of damage each time it's used |
| Passive | Utage S2 | Effect applied while marked active; approximate |
| Utility | heals, DP gain | No change |

With the current EN data, 404 of 920 skills (44%) are fully modeled. The
rest are flagged as approximate and are candidates for per-operator overrides.

## Platform notes

**Android (main target)**
- Screen capture uses `MediaProjection` from a foreground service of type
  `mediaProjection`. The user approves capture each session; recent Android
  versions require this.
- The overlay is a `TYPE_APPLICATION_OVERLAY` view, which needs the "Display
  over other apps" permission. It's click-through during battle and draggable
  when unlocked.
- Frames are scaled to 1280×720 before recognition, so templates work on any
  phone resolution.
- Builds run on GitHub Actions (see [Phone app](#phone-app)). Building
  locally instead needs Java 17, the Android SDK command-line tools and the
  NDK, plus `rustup target add aarch64-linux-android`. Android Studio itself
  isn't required.

**PC**
- Captures the window of an emulator (MuMu, LDPlayer, BlueStacks), or of
  [scrcpy](https://github.com/Genymobile/scrcpy) mirroring your phone over
  USB. Phone players can use the PC version without an emulator this way.
- The overlay is a transparent, always-on-top, click-through Tauri window
  placed over the game window.

**iPhone:** not supported. iOS doesn't let one app draw over another, so an
in-game overlay isn't possible there.

## Known limits

- Talents, trait effects (e.g. a caster's splash damage) and module
  trait/talent upgrades aren't applied yet; only module stats are.
- Team buffs from other operators aren't applied yet.
- The tracker assumes a deployed operator is always attacking. It can't see
  idle time between waves, so totals run high on stages with gaps.
- DPS is calculated against one chosen enemy (DEF/RES), not whichever enemy
  each operator is actually hitting.
- About half of all skills need per-operator overrides to be exact (see above).

## Data and credits

Game tables come from
[ArknightsAssets/ArknightsGamedata](https://github.com/ArknightsAssets/ArknightsGamedata),
which publishes current data for every server.
(`Kengxxiao/ArknightsGameData_YoStar`, the older EN source, was archived in
November 2025.) Downloaded tables go in `data/`, which isn't committed.

Operator avatars come from the community wiki,
[arknights.wiki.gg](https://arknights.wiki.gg). The art belongs to
Hypergryph / Yostar, so it's downloaded onto each player's device and never
committed or bundled with the app.

[MaaAssistantArknights](https://github.com/MaaAssistantArknights/MaaAssistantArknights)
already recognizes deploy cards and battle state from screenshots, so its
approach is worth studying. It's AGPL-licensed, so copying its code would make
this project AGPL as well.

Arknights is © Hypergryph / Yostar. This is a non-commercial fan tool.
