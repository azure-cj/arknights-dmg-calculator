# Arknights Live DPS Overlay

Shows estimated live skill DPS for each deployed operator while you play a stage
or run auto-deploy. It works on an **Android phone** and on **PC** (emulator,
or a phone mirrored to the PC).

> **Numbers are estimates.** Arknights shows no damage numbers and runs combat
> on the device, so real per-operator damage can only be read from the game's
> memory. That breaks the game's terms and risks a ban. Instead, this project
> reads the screen to see who is deployed, whose skill is on and how fast the
> game is running. It then works out each operator's theoretical DPS for that
> state from the game's own data.
>
> **Only skills are counted.** Nothing on screen says whether an operator has
> anyone to hit, so normal attacks would be counted for operators that just
> stand there. An operator deals 0 until its skill is on.

## How it fits together

```
 game tables ─▶ akdata export ─▶ operators.json ─┐
 (excel/*.json)  (dps-data)     (bundle, ~7 MB) │ OperatorData + player's BuildChoice
                                                  ▼
                ┌──────────── dps-core (Rust, shared) ────────────┐
 screen frames ─▶ screen reader ─▶ BattleEvent ─▶ Battle tracker ─▶ BattleSnapshot ─▶ overlay
                │  (dps-vision)                   + damage engine   (JSON)          │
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
| `crates/dps-vision` | The screen reader: turns captured frames into tracker events. It reads the game clock (speed, slow motion, pause) and sees operators placed, leaving the field and using their skills |
| `crates/dps-capture` | Live mode: takes pictures of the game's window on PC, or is handed the phone's screen on Android, runs the screen reader on them and hands out the numbers a few times a second |
| `crates/akdata` | Command-line tool: download tables and avatars, export the bundle, print an operator's DPS |
| `apps/live-dps` | The Tauri 2 app for Android and PC: squad, operator builds and DPS, and live mode with a panel over the game. The Kotlin part for Android is in `screen-plugin` |

## Status

| Part | State |
|---|---|
| Damage engine: physical, arts and true damage, the 5% floor, DEF/RES ignore, ASPD, hits and targets, critical hits | ✅ |
| Stats: level interpolation, trust (capped at 100%), potential, module | ✅ |
| Live tracker: deploy, retreat, skill on/off, 2x speed, pause, next-attack skills, instant skills | ✅ |
| Game data import: operators, stats, potentials, trust, skills (all levels), talents, module stats | ✅ |
| Talents: applied when they count; situational ones switch on per build | ✅ |
| Operator avatars from arknights.wiki.gg (base and Elite 2 art) | ✅ |
| App for Android and PC: squad, builds, DPS per skill, wiki avatars (`apps/live-dps`) | ✅ test builds from GitHub Actions |
| Screen reader, game clock: 1x/2x, slow motion while an operator is selected, pause, battle on screen | ✅ checked on 4 recordings |
| Screen reader, operators: placed and leaving the field, from the deploy bar | ✅ checked on 3 recordings |
| Screen reader, skills starting and ending, from the bars under each operator | ✅ checked on 2 recordings |
| Live mode on PC: watches the game's window, with the numbers in the app and in a panel over the game | ✅ checked by playing a recording in a window |
| Live mode on Android: reads the phone's screen, with a panel floating over the game | 🧪 tried on one phone, before skill-only damage and enemy picking |

## Phone app

GitHub builds the Android app on every push that touches `apps/live-dps` or
the engine crates ([workflow](.github/workflows/android.yml)), so no Android
Studio is needed. The APK goes to the **android-latest** pre-release.
What that page says and its pictures are in `.github/release`.

1. On the phone, open the repository's Releases page in the browser, then
   **Live DPS for Android (test build)**.
2. Download `LiveDPS.apk` and open it. Android asks once to allow installs
   from the browser.
3. On first launch the app downloads the game data (about 4 MB) from
   ArknightsAssets/ArknightsGamedata. Avatars come from arknights.wiki.gg as
   operators are shown. Neither is packed into the APK.

When an update reads more from the game data (talents did), the app asks to
download it again on start. The squad is kept.

The APK is for 64-bit ARM phones (almost every phone from the last several
years). It's signed with a private key, so new builds install over old ones
and only this repository can make an update. The key is the repository secret
`ANDROID_SIGNING_KEY`: a PKCS12 file in base64, with the alias `livedps` and
the password `android`. The workflow checks every APK for its fingerprint:

    1e0cb6a86aad168adafc280b30deb4a4a38702be0a1ad0846fa5b7759827903c

Builds up to commit `3b5181b` were signed with a development key that was
public. Those have to be uninstalled once before a newer one installs, and
that key shouldn't be trusted any more.

To run the same app on Windows: `cd apps/live-dps`, `npm install`, then
`npx tauri dev`.

## Live mode on PC

The Windows app can watch the game while you play and count each operator's
damage as the battle goes.

1. Open the game in a window: an emulator, or
   [scrcpy](https://github.com/Genymobile/scrcpy) showing your phone. Keep
   the whole window on screen and not minimised. It can be behind other
   windows.
2. In the app, pick your stage and enemy and add the operators you bring.
   The app then asks for each one's build (promotion, level, skill and its
   level, potential, trust, module): the numbers are only right for your
   own. An operator you skip is counted as fully raised and marked
   **Build not set**. Then press **Start live** and pick the game's window.
3. Start a stage. The app's window shows every operator's damage per second,
   total damage and whether their skill is on. A small panel with the same
   numbers floats over the game, at its left or right edge. Clicks go
   through it to the game, and it hides while you use another program.
   **Panel over the game** in the app sets its side, its size, how far down
   it sits, and whether it lists everyone or only skills that are on.

The panel never reaches the deploy bar. When not every operator fits, it
keeps those whose skill is on, then those on the field, then those who did
the most damage. The home screen keeps the last battle's results.

If the boss changes form, switch it in the app: the reader can't see that by
itself. A new battle, or another try, starts in the first form again.

A new battle is noticed by itself. After ten seconds without a battle on
screen, the next one counts as new, unless the operators that were on the
field are still out of the deploy bar: looking at something else for a
while doesn't lose the battle. **New battle** starts the numbers over by
hand; in a battle it keeps who is on the field. The numbers are counted
against the enemy set on the home screen.

A running battle never stands still on screen. If no new picture comes for
two seconds (the window was hidden, or the game hangs), the app stops
counting and says so, and goes on when the pictures are back.

The game should be drawn at least about 650 pixels tall. Below that the bars
under the operators are too small to read their skills, and the app says so.
It needs Windows 10 version 1903 or later; before Windows 11, Windows draws
a yellow border around a window that is being watched.

To see what the reader makes of any window, without the app:

```bash
cargo run --release -p dps-capture --example watch                                   # the windows on screen
cargo run --release -p dps-capture --example watch -- 60 "<part of the title>" <operator id>...
```

It prints each change as it sees it for 60 seconds, then the totals. To try
it without the game, play a recording in a window, for example
`ffplay -an <video>`.

## Live mode on Android

1. Pick your stage and enemy, add your squad and press **Start live**. The
   first time, the app says what Android is about to ask for.
2. Android opens the "Display over other apps" setting: allow
   it for Live DPS (it's for the panel). Then allow screen sharing. Android
   asks that every time. The pictures are read on the phone and thrown away;
   nothing is sent anywhere.
3. Open the game and start a stage. The panel shows over the game only.

Drag the panel by its top bar to move it, and tap that bar to fold it down to
one line or open it again. When the boss changes form, tap **Switch** at the
bottom of the panel. Touches anywhere else on it go through to the game. It
stays above the deploy bar and below the buttons in the top corners, and
remembers where you left it.

The screen reader sees the panel too, and can't read a health bar under it.
So the panel is small and looks after that itself:

- It shows as many lines as fit without covering the bars of the operators
  it follows, down to its top bar alone.
- After you place an operator it steps aside for a moment, until the reader
  has found that operator's bars.
- When it can't help covering someone, its top line says **Hides** and the
  name. Drag it somewhere else: the operator is followed again as soon as
  its bars are back in sight, and a skill that started meanwhile is picked
  up from there.

To stop, go back to the app and press **Stop**, or end the screen sharing
from the status bar. Locking the phone can end it too: newer Android versions
turn screen sharing off then.

## Try it

```bash
cargo run --release -p akdata -- fetch --server en    # ~90 MB into data/en/
cargo run --release -p akdata -- export --server en   # writes data/en/operators.json
cargo run --release -p akdata -- images               # ~30 MB of avatars into data/images/
cargo run --release -p akdata -- show Exusiai --def 300
```

```
Exusiai  [char_103_angel]  6-star Sniper (fastshot), Physical damage
Build    E2 Lv90, potential 1, trust 100%, no module
Stats    HP 1673  ATK 630  DEF 161  RES 0  interval 1.00s  ASPD 100
Enemy    DEF 300  RES 0

Normal attack          412 DPS   (368 per hit, every 0.89s)
 S1 Charging Mode             2005 damage per use   [next-attack M3, 4 SP per attack, auto]
 S2 Shooting Mode             2396 DPS while active (15s)   [timed M3, 35 SP per second]
>S3 Overloading Mode          3120 DPS while active (15s)   [timed M3, 30 SP per second, auto]

Talents
  1 Fast Cartridge           always on
      ASPD +12
  2 Angel's Blessings        always on
      ATK +6%; Max HP +10%; The same buff is given to a random ally when
      Exusiai is deployed
```

`show` takes `--elite`, `--level`, `--potential`, `--trust`, `--skill`,
`--skill-level` (1-10 or M1-M3), `--module 1:3`, `--targets`, `--talents 1,2`
(situational talents to count), `--def` and `--res`. Run `akdata --help` for
details. Servers: `en`, `cn`, `jp`, `kr`, `tw`.

`images` looks up each operator's avatars on the wiki by English name
(`Exusiai icon.png`, `Exusiai Elite 2 icon.png`, `Exusiai Skin 1 icon.png`)
and saves them by operator id: `data/images/char_103_angel.png`,
`char_103_angel_e2.png` and `char_103_angel_skin1.png`. Every skin the wiki
has is fetched. The app does the same for the operators in your squad, and
looks for new skins again after a week.
`data/images/index.json` lists what was found; use
`OperatorImages::for_elite` to pick the right one for a build. Files already
downloaded are skipped, so re-running it only fetches new operators. Avatars
are keyed by id, so they work for every server's data.

Tests:

```bash
cargo test --workspace                        # unit tests + synthetic fixture tables
cargo test -p dps-data -- --ignored           # checks against the real tables in data/en
cargo test -p dps-vision --release -- --ignored   # screen reader on the recordings in data/footage (and avatars in data/images)
cargo run -p dps-core --example simulate      # scripted battle through the live tracker
```

## How skills are read

Each skill level's parameters are read generically. Every parameter falls
into one of three groups:

- **Applied:** ATK +% and flat ATK, ATK multiplier, damage multiplier,
  ASPD, attack interval, hits per attack, max targets, DEF/RES ignore,
  critical hits.
- **Ignored:** effects that don't change the operator's own damage (healing,
  block, DP, stun, slow, range, ...). The skill's text helps here: a number
  it shows as a charge count, dodge chance or DP gain isn't damage.
- **Unhandled:** anything else. It's listed on the skill, and the skill's
  numbers are marked approximate (`~` in `akdata show`).

That alone is right for about half of the skills. The others deal extra
hits, damage over time or a blast at the end, or use a parameter in their own
way. `crates/dps-data/src/fixes/skills.json` says how, by skill id and in
terms of the game's own parameters, so a fix holds at every skill level (the
format is described in `fixes.rs`). Each skill's official text was read
against its numbers for this, twice. A fix can carry a note on what still
isn't counted; such a skill is shown as approximate.

The skill's type decides how the tracker uses it:

| Kind | Example | Tracker behaviour |
|---|---|---|
| Timed / ammo | Exusiai S3, Fuze S1 | Skill profile applies while the skill bar is active |
| Next-attack | Kroos S1, Power Strike | One hit each time it goes off, seen from the skill bar emptying |
| Instant | Ch'en S3 | One burst of damage each time it's used, or on placing for skills that strike then (Projekt Red S2) |
| Passive | Utage S2 | Counts from placing, for as long as the skill says. One without a time limit never turns on, so it isn't counted |
| Utility | heals, DP gain | No change |

With the current EN data, 597 of 920 skills (65%) are fully modeled; most of
the others carry a note on something small that's left out, such as a
summon's own damage, elemental damage, or a bonus that depends on the enemy.
How a skill changes the attack interval isn't in the game's data in full
(seconds for some skills, a percentage for others), so each was looked up on
the wiki.

## Stages and enemies

Damage is worked out against one enemy. Pick a stage by its code or name,
then its boss or any other enemy in it; or search for an enemy by name; or
type DEF and RES yourself. It can be changed during a battle, and counts from
then on. An attack that hits several enemies counts once for a picked one.

The screen doesn't say who is being hit, so the app can't tell damage to the
boss from damage to others: it takes the picked enemy to be the target of
every skill.

26 bosses change their DEF or RES during the fight, like Patriot (1,500 DEF in
his first form, 500 in his second). They're listed once per form, and buttons
switch between the forms while live. The app can't see the change, so the
player taps it. Which talent makes a form is written by hand in
`crates/dps-data/src/fixes/forms.json`; the numbers come from the game data.

The bundle has every stage's code and name and every enemy's usual stats.
Which enemies a stage has is read from the stage's own file, about 50 KB,
fetched when it's first picked. The file can give an enemy other stats than
usual, and its rules for Challenge Mode are applied: DEF +10%, say, or a
stronger enemy in another's place. The code is in
`crates/dps-data/src/stages.rs`. Of 3,112 stages, 2,818 have a file; the
others are from old events, and the app says so.

## How talents are read

A talent has versions that unlock with promotion, level and potential. As in
the game, the last version a build has unlocked is the one that counts.
Talents that only heal, defend or give DP are left out.

Effects are read the same way as skill parameters. The talent's text then
decides when it counts:

| When | Example | Counted |
|---|---|---|
| Always | Exusiai: ASPD +12 | In every number |
| During skills | Kirin R Yato: ATK +13% while the skill is active | Only in skill numbers |
| Outside skills | Fiammetta: ASPD +27 while no skill is active | Only in the normal attack figure, which isn't counted live |
| Situational | Absinthe: +24% damage to enemies below 40% HP | Only when switched on |
| Teammates only | Eyjafjalla: Casters' ATK +14% | Not in the operator's own numbers; for teammates if it's on the team list below |

Situational talents depend on the fight: the enemy's type or HP, blocking,
kills, time on the field. They're off until switched on: in the app with the
switch on the talent, in `akdata show` with `--talents`. A talent that deals
a separate hit (an explosion, extra Arts damage) or works by chance in a way
that can't be averaged is flagged approximate, like a skill.

With the current EN data, 307 talents change damage: 107 always on, 12 only
during or outside skills, 170 situational and 18 for teammates only. 189 are
fully modeled.

### Class traits

A few classes change their own damage in a way the skill data doesn't say.
These are counted, with the game's numbers:

| Class | Trait | Counted |
|---|---|---|
| Hunter | 120% ATK while there's ammo | Always |
| Mech-Accord Caster | The drone hits along with every attack | Always, at the drone's full 110% ATK |
| Instructor | 120% ATK on enemies they don't block | When switched on |
| Tactician | 150% ATK on enemies their Reinforcements block | When switched on |
| Spreadshooter | 150% on the row straight ahead | When switched on |

The ones to switch on show in the build as **Class trait**, after the
talents. A skill whose own numbers hold the trait already doesn't get it
twice. Other traits (a Lord's 80% at range, a Flinger's aftershock outside
the skills that have it, splash and chain damage on more enemies) and what
modules add to a trait aren't counted.

### What teammates do for each other

In live mode the tracker also counts what operators do for each other's
damage: more ATK or attack speed for allies, and an enemy with less DEF or
RES or one that takes more damage. `crates/dps-data/src/fixes/team.json`
lists the talents and skills, 44 so far, each in terms of the game's own
parameters so the numbers follow the build. Some of them:

| From | For | What |
|---|---|---|
| Eyjafjalla, Siege, Horn, Pepe, Podenco, Schwarz | Their class | ATK % while on the field |
| Angelina, Thorns the Lodestar | Everyone | Attack speed |
| Skadi, Andreana, Rosa, Closure | Their faction | ATK % or attack speed, all battle |
| Sora, Skadi the Corrupting Heart, Heidi, Civilight Eterna | Everyone | Inspiration: a part of their ATK, during the skill |
| Ifrit, Logos, Pramanix | The enemy | Less RES or DEF |
| Suzuran, Gnosis, Saria, Saileach, Skyfire | The enemy | Takes more damage |

A talent counts while its operator is on the field, a skill while it's on.
ATK % and attack speed add up. Inspiration and "takes more damage" don't
stack: the strongest counts, an operator's own included, and Bards give
Inspiration without getting any. The enemy's DEF and RES lose flat amounts
first and percentages after. An operator's own talents and skills are in its
own numbers already and aren't given to it a second time.

A talent that depends on the fight (Skyfire's and Sesa's on blocked or
hit enemies, Suzuran's on Slowed ones) counts for teammates while its
switch is on in the operator's build, as it does for the operator. Suzuran's
third skill slows everything, so then it counts either way.

Nothing on screen says who stands in whose range, so every effect is taken
to reach everyone it could. Effects left out: ones aimed at one ally the
game picks (Warfarin, Aak), ones that follow a single hit for a few seconds
(Haze, Meteorite, Eyjafjalla's second skill), and ones that depend on the
enemy's HP. A condition on the ally that can't be seen is taken as met:
Pallas's and Titi's "HP above", Gnosis's Cold, Matsukiri's 30 seconds on
the field. The build editor lists what a build gives under **For the team**, and
the live screen names what is counted at the moment.

## How the screen is read

`dps-vision` works only from pixels, the same way on a phone and a PC. It
reads the game clock from the two buttons in the top-right corner, the
deploy bar along the bottom to see operators placed and leaving the field,
and the bars under each operator to see their skills.

### Game clock

| On screen | Meaning | Game speed |
|---|---|---|
| "1X" or "2X" over the arrows, pause bars | Normal play | 1 or 2 |
| Arrows without "1X"/"2X" (the screen may dim) | An operator is selected or being placed | 0.2 |
| A play triangle where the pause bars were | Paused | 0 |
| No buttons | Menus, loading, results | 0 |

The pause icon is the anchor. Its size gives the scale of the whole HUD and
everything else is measured from it, so the reader works on any screen
shape and resolution, and with the black bars a recording adds. Each change
has to show on two frames in a row before it counts, so one odd frame while
a button fades doesn't flip it.

The slow motion while selecting was measured, not guessed: the DP bar under
the DP counter fills once per game second, and while an operator is selected
it moves at 0.2 of its 1x speed, whether the game was at 1x or 2x.

### Operators

The deploy bar shows a card for each operator, summon or device that can be
placed. Every card has two small boxes along its top edge: the class icon on
a light box and the DP cost on a dark one. Where the light box meets the dark
one is the same spot on every card, and the cards are packed against the
right edge of the screen, so those spots give the place and size of each
card.

Each card is compared with the squad's avatars from the wiki, scaled to the
card. On the recordings a card scores 0.93-0.97 against its own avatar and at
most about 0.72 against any of the 800 others, so the reader knows whose card
it is.

While an operator waits to be redeployed its card is red, with a ring and a
countdown over it. The avatar still shows through faintly, and that's enough
to recognise it the same way: 0.94-0.96 against its own avatar on the
recordings, and no clear match for cards of units outside the squad, such as
summons and devices cooling down.

So on every reading each squad member's card is ready, cooling down, or not
in the bar, and the events follow from how that changes, whatever went
unseen in between:

| The member's card was | And now is | Event |
|---|---|---|
| Ready | Gone (the cards left of it slide right) | Deployed |
| Ready | Cooling down | Deployed, then Retreated: placed and already off the field |
| Gone | Cooling down, or ready | Retreated |
| Cooling down | Gone | Deployed: placed again the moment it could be |
| Cooling down | Ready | None |

A change has to last 3 readings before it counts, or 15 if several cards go
at once (that's more often something passing over the bar). Readings are
skipped while the screen is dimmed for placing an operator, while a card in
the middle of the bar can't be seen, and while a card the reader doesn't
know is still changing: when two cards swap places under a swirling effect,
for example. A card that can't be recognised for a moment, but still shows
the member's class icon in the member's place, still counts as that member,
unless it's a card that was elsewhere in the bar and slid in.

Cards are found by their two boxes, so a mouse pointer over the boxes of the
leftmost card would make it seem to have left the bar, as it does when its
operator is placed. It's kept as long as the place it was in still looks
the same.

### Skills

Every operator on the field has two small bars under it: health, in light
blue, and right below it the skill bar. The skill bar is yellow-green while
it fills up and orange while the skill runs, when it drains instead. Both
bars are the same size wherever the operator stands (112 pixels wide on a
1920x1080 screen), and enemy health bars are red or orange with nothing blue
above them, so they aren't picked up.

| What the skill bar does | Event |
|---|---|
| Turns orange | SkillStarted |
| Goes back to green, or empty | SkillEnded |
| Drops from full to empty with no orange in between | SkillStarted, then SkillEnded: a skill that's over at once |

Whose bars they are comes from timing. An operator's bars show up when it's
placed: after its card was last seen in the deploy bar, and before the
deploy bar reports the card gone. So the operator gets the first full bars
to appear since its card was last seen. Placing an operator by hand dims
the screen, and its bars show as soon as the screen is back to normal. That
narrows it down further: bars that turn up later in play, or after the
screen was dimmed again for the next operator, aren't taken. Operators
don't move, so from then on the bars at that spot are theirs until they
leave the field. An operator whose card is back in the bar isn't on the
field, so bars standing where its own were belong to whoever was placed
there next: they're followed apart, and take the spot over once the first
operator is reported gone.

Some scenery looks like a health bar. The blue box around a tile to defend
has edges of the same colour and thickness, and it lights up right after
the screen comes back, just like a new operator's bars. So every spot where
a bar was ever seen is remembered for the whole battle, and what was there
before is never taken for a new operator.

A change in a skill bar has to show on two readings. Readings where
something covers the skill bar are left out, so an effect passing over it
doesn't end the skill.

### Checking it

The DP bar checks the clock. The reader's events drive the live tracker
over four stage clears from YouTube (16:9, 16:10, and a phone recording
letterboxed into 16:9, one of them on the Japanese server), and the
tracker's game time is compared with the DP bar over the same frames. Read
at 30 frames a second, they agree within 2% over each clip. The bar stops
once DP reaches its cap of 99, so the comparison only covers the time
before that.

For operators, three of the clips are checked event by event: when each
operator is placed, when they leave, and when their skills start and end,
against what the video shows. One shows an operator's card swapping places
with another under an effect, and one has subtitles burned in over the
deploy bar and a mouse pointer passing over the cards. Skills are used in
two of them, six times in all; in the third the recognised operators have
no skills, and none may be reported. The events are also fed to the live
tracker, which refuses a skill for an operator that isn't on the field.

Live capture is checked the same way: one of the recordings is played in a
1280×720 window behind the other windows, and the app watches that window.
Every event comes at the same moment as when the file is read directly,
within 0.1 to 0.3 seconds, at about 30 pictures a second. Watching costs
about 15% of one processor core on a small laptop.

The recordings aren't in the repository (they belong to the people who made
them). Their YouTube ids are listed in `crates/dps-vision/tests/footage.rs`,
which expects them in `data/footage/<id>/video.mp4`; those tests are ignored
by default and need ffmpeg, and the operator checks also need the avatars in
`data/images`. To watch the reader on any recording:

```bash
cargo run --release -p dps-vision --example scan -- <video> [fps]    # one line per change
cargo run --release -p dps-vision --example clock -- <video> [fps]   # game time vs the DP bar
cargo run --release -p dps-vision --example operators -- <video> <fps> <start> <length> <operator id>...   # the deploy bar, and operators' events
```

## Platform notes

**Android (main target)**
- Screen capture uses `MediaProjection` from a foreground service of type
  `mediaProjection`. The user approves capture each session; recent Android
  versions require this.
- The overlay is a `TYPE_APPLICATION_OVERLAY` view, which needs the "Display
  over other apps" permission. Touches go through it; from Android 12 on that
  needs it to be at least 20% see-through. Its top bar and the boss's form
  are the exceptions: an empty window over each takes the touches there.
- The system scales the pictures so their shorter side is 864 pixels, on any
  phone. They go to Rust through JNI, 30 a second at most.
- The capture sees the panel too. The app tells the reader where the panel
  is, so nothing under it is read as the game, and the panel uses none of
  the colours the reader looks for. It sizes itself to stay off the bars of
  the operators being followed, and steps aside while a newly placed one is
  found. On a recording, an operator placed under the panel is found within
  a second of the panel stepping aside, and its skill is caught at the same
  moment as with no panel.
- Builds run on GitHub Actions (see [Phone app](#phone-app)). Building
  locally instead needs Java 17, the Android SDK command-line tools and the
  NDK, plus `rustup target add aarch64-linux-android`. Android Studio itself
  isn't required.

**PC (Windows)**
- Takes pictures of one window through Windows.Graphics.Capture: an
  emulator's, or [scrcpy](https://github.com/Genymobile/scrcpy)'s mirroring
  your phone over USB. Phone players can use the PC version without an
  emulator this way. It works while the window is covered by others, and
  the mouse pointer isn't in the pictures.
- The overlay is a transparent, always-on-top, click-through Tauri window
  placed over the game window. It isn't in the pictures the reader gets.
- So far it has been run against recordings played in a window, not against
  an emulator. Emulators that draw their own toolbars inside the window
  (around the game) aren't handled yet: use their full-screen mode.

**iPhone:** not supported. iOS doesn't let one app draw over another, so an
in-game overlay isn't possible there.

## Known limits

- Only some class traits are counted (see [Class traits](#class-traits)),
  and module trait and talent upgrades aren't applied yet; only module
  stats are.
- The numbers assume the build you set. An operator left at **Build not
  set** is counted as fully raised, which is far too high for most.
- When a talent counts is read from its English text, so an unusual wording
  can put a talent in the wrong group.
- Team buffs are counted from a list of 44 talents and skills, as if
  everyone is in range. The rest aren't counted.
- Live mode on Android has only had a first try on a phone, before the panel
  learned to keep off the health bars. A health bar that does end up under
  the panel can't be read: the panel then says whom it hides, and the
  operator is followed again once it's dragged away.
- On PC, live mode reads the inside of one window. The game has to fill it (black
  bars around the game are fine, an emulator's own toolbars are not), all
  of it has to be on screen, and it can't be minimised. A game drawn less
  than about 650 pixels tall loses skill reading.
- On PC the panel over the game sits at the game's left or right edge only,
  and the boss's form is switched in the app. It shows while the game's
  program or the app is the one in use.
- Resizing the game's window in a battle is followed as long as the game
  keeps its shape. If its shape changes (say 16:9 to 4:3), the skills of
  operators already on the field aren't followed until they're placed again.
- A new try of a stage started within ten seconds of the last one is added
  to it, until **New battle** is pressed.
- A skin is recognised once the wiki has its avatar. Amiya's Guard and Medic
  forms aren't in the operator data, so they aren't recognised.
- Skills are followed for operators the reader saw being placed. If it
  starts in the middle of a battle, those already on the field are left out.
- An operator whose bars are hidden when it lands is waited for, for about
  three seconds of play. If they haven't shown by then, or the screen is
  dimmed again first, its skills aren't reported. Operators placed while the
  game is paused are reported together and can get each other's bars.
- Auto-deploy hasn't been checked on a recording: the reader has only seen
  stages played by hand. Operators placed with no dimming are matched to
  the first new bars since their card was last seen.
- Operators are read about ten times a second, with an extra look in between
  when a skill bar seems to change; the reader's waiting times are counted
  in readings.
- Something covering the deploy bar for a while (on recordings, burned-in
  subtitles) can hold events back by a second or two. Over a cooldown card
  it can look like the operator was placed again, until the card shows
  again.
- Damage outside skills isn't counted. While a skill is on, the operator is
  taken to be hitting something the whole time, so a skill used with no
  enemy in range still counts.
- DPS is calculated against one chosen enemy, not whichever enemy each
  operator is actually hitting. A boss's new form counts once the player taps
  it. Other changes to an enemy's DEF or RES in the fight aren't followed: ones
  that build up bit by bit, or come from the map. Integrated Strategies stages
  aren't in the stage list.
- About a third of all skills are approximate (see above).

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
