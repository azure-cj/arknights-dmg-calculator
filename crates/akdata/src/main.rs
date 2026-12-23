//! `akdata`: download Arknights game data, export the bundle the apps load,
//! and print an operator's stats and DPS.

use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use dps_core::Enemy;
use dps_data::images::{self, SkinImage};
use dps_data::{
    convert, load_bundle, table_url, BuildChoice, GameData, ImageIndex, ImageKind, ModuleChoice, OperatorData,
    OperatorImages, SkillKind, SkillLevel, SpRecovery, Tables, TalentUpgrade, TalentWhen, FORMAT, SERVERS, TABLES,
};

const BUNDLE: &str = "operators.json";
const IMAGES_DIR: &str = "images";
const IMAGE_INDEX: &str = "index.json";
const USER_AGENT: &str = concat!("akdata/", env!("CARGO_PKG_VERSION"), " (Arknights live DPS overlay)");

const USAGE: &str = "\
akdata - Arknights game data for the live DPS overlay

USAGE:
  akdata fetch  [--server en] [--dir data]
  akdata export [--server en] [--dir data]
  akdata images [operator...] [--dir data]
  akdata show <operator> [options]

  fetch   download the game tables into <dir>/<server>/
  export  convert them into <dir>/<server>/operators.json, the bundle the apps load
  images  download operator avatars, skins included, from arknights.wiki.gg into
          <dir>/images/ (needs the English data; files already there are kept).
          Name operators by full name or id to fetch only theirs; all of them
          take a quarter of an hour, as the wiki is asked once a second
  show    print an operator's stats and DPS (reads the bundle, or the tables if
          there's no bundle yet)

SHOW OPTIONS (default: fully upgraded, potential 1, 100% trust, last skill at max level)
  --elite N  --level N  --potential N  --trust N
  --skill N          skill number 1-3, or 0 for none
  --skill-level N    1-10, or M1/M2/M3
  --module N:L       module number and level, e.g. 1:3
  --targets N        enemies a multi-target skill hits (default 1)
  --talents N,N      situational talents to count, by their number in the
                     Talents list, or `all` (default: none)
  --def N  --res N   enemy DEF and RES (default 0)

SERVERS: en, cn, jp, kr, tw";

struct Args {
    positional: Vec<String>,
    flags: HashMap<String, String>,
}

impl Args {
    fn parse(raw: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut positional = Vec::new();
        let mut flags = HashMap::new();
        let mut raw = raw.peekable();
        while let Some(arg) = raw.next() {
            if let Some(name) = arg.strip_prefix("--") {
                let value = raw.next().ok_or_else(|| format!("--{name} needs a value"))?;
                flags.insert(name.to_owned(), value);
            } else {
                positional.push(arg);
            }
        }
        Ok(Self { positional, flags })
    }

    fn take(&mut self, name: &str) -> Option<String> {
        self.flags.remove(name)
    }

    fn take_num<T: std::str::FromStr>(&mut self, name: &str) -> Result<Option<T>, String> {
        self.take(name)
            .map(|v| v.parse().map_err(|_| format!("--{name}: `{v}` isn't a valid number")))
            .transpose()
    }

    fn finish(&self) -> Result<(), String> {
        match self.flags.keys().next() {
            Some(name) => Err(format!("unknown option --{name}")),
            None => Ok(()),
        }
    }
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || raw.iter().any(|a| a == "-h" || a == "--help" || a == "help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(raw) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(raw: Vec<String>) -> Result<(), String> {
    let mut args = Args::parse(raw.into_iter())?;
    let command = args.positional.remove(0);
    let server = args.take("server").unwrap_or_else(|| "en".into());
    if !SERVERS.contains(&server.as_str()) {
        return Err(format!("unknown server `{server}` (use one of {})", SERVERS.join(", ")));
    }
    let base = PathBuf::from(args.take("dir").unwrap_or_else(|| "data".into()));
    let dir = base.join(&server);
    match command.as_str() {
        "fetch" => {
            args.finish()?;
            fetch(&server, &dir)
        }
        "export" => {
            args.finish()?;
            export(&server, &dir)
        }
        "images" => {
            args.finish()?;
            if server != "en" {
                return Err("images are looked up by English name, so they use the en data; drop --server".into());
            }
            fetch_images(&base, &args.positional)
        }
        "show" => show(&server, &dir, args),
        other => Err(format!("unknown command `{other}`; run `akdata --help`")),
    }
}

fn fetch(server: &str, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    for table in TABLES {
        let url = table_url(server, table);
        let dest = dir.join(table);
        let part = dir.join(format!("{table}.part"));
        let response = ureq::get(&url).call().map_err(|e| format!("downloading {url}: {e}"))?;
        let mut file = File::create(&part).map_err(|e| format!("can't write {}: {e}", part.display()))?;
        let bytes = std::io::copy(&mut response.into_reader(), &mut file)
            .map_err(|e| format!("downloading {url}: {e}"))?;
        drop(file);
        fs::rename(&part, &dest).map_err(|e| format!("can't write {}: {e}", dest.display()))?;
        println!("{:>8.1} MB  {}", bytes as f64 / 1e6, dest.display());
    }
    println!("Done. Next: akdata export --server {server}");
    Ok(())
}

fn load_tables(server: &str, dir: &Path) -> Result<GameData, String> {
    let tables = Tables::load(dir).map_err(|e| format!("{e}\n(run `akdata fetch --server {server}` first)"))?;
    Ok(convert(server, &tables))
}

fn export(server: &str, dir: &Path) -> Result<(), String> {
    let data = load_tables(server, dir)?;
    let path = dir.join(BUNDLE);
    let json = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    fs::write(&path, &json).map_err(|e| format!("can't write {}: {e}", path.display()))?;

    let skills: Vec<&SkillLevel> =
        data.operators.iter().flat_map(|o| &o.skills).filter_map(|s| s.levels.last()).collect();
    let exact = skills.iter().filter(|l| l.is_exact()).count();
    let mut kinds: Vec<(SkillKind, usize)> = Vec::new();
    for l in &skills {
        match kinds.iter_mut().find(|(k, _)| *k == l.kind) {
            Some((_, n)) => *n += 1,
            None => kinds.push((l.kind, 1)),
        }
    }
    kinds.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let modules: usize = data.operators.iter().map(|o| o.modules.len()).sum();

    println!("Wrote {} ({:.1} MB)", path.display(), json.len() as f64 / 1e6);
    println!("  {} operators, {} skills, {} modules", data.operators.len(), skills.len(), modules);
    println!("  {} stages, {} enemies", data.stages.len(), data.enemies.len());
    println!(
        "  skills fully modeled: {exact} of {} ({:.0}%); the rest are approximate",
        skills.len(),
        100.0 * exact as f64 / skills.len().max(1) as f64
    );
    let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{} {n}", kind_name(*k))).collect();
    println!("  skill kinds: {}", kinds.join(", "));

    let talents: Vec<&TalentUpgrade> =
        data.operators.iter().flat_map(|o| &o.talents).filter_map(|t| t.upgrades.last()).collect();
    let count = |when: TalentWhen| talents.iter().filter(|t| t.when == when).count();
    println!(
        "  talents that change damage: {} ({} always on, {} only during or outside skills, {} situational, {} buff teammates only)",
        talents.len(),
        count(TalentWhen::Always),
        count(TalentWhen::DuringSkill) + count(TalentWhen::OutsideSkill),
        count(TalentWhen::Situational),
        count(TalentWhen::OthersOnly)
    );
    let approx = talents.iter().filter(|t| !t.unhandled.is_empty()).count();
    println!("  talents fully modeled: {} of {}; the rest are approximate", talents.len() - approx, talents.len());
    Ok(())
}

/// The wiki is a community site: one request, then this long a pause.
const PAUSE: Duration = Duration::from_secs(1);

/// Downloads the operators' wiki avatars, skins included, into
/// `<base>/images/` and lists them in `index.json`. `only` names the
/// operators, by full name or id; empty means everyone. Avatars already on
/// disk aren't downloaded again.
fn fetch_images(base: &Path, only: &[String]) -> Result<(), String> {
    let data = load_data("en", &base.join("en"))?;
    let out = base.join(IMAGES_DIR);
    fs::create_dir_all(&out).map_err(|e| format!("can't create {}: {e}", out.display()))?;

    let operators: Vec<&OperatorData> = if only.is_empty() {
        data.operators.iter().collect()
    } else {
        only.iter()
            .map(|who| {
                let found = data.operators.iter().find(|op| op.id == *who || op.name.eq_ignore_ascii_case(who));
                found.ok_or_else(|| format!("no operator is called `{who}`"))
            })
            .collect::<Result<_, _>>()?
    };

    // What an earlier run found for the others stays listed.
    let path = out.join(IMAGE_INDEX);
    let mut index: ImageIndex =
        fs::read(&path).ok().and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default();
    index.source = "https://arknights.wiki.gg".into();

    println!("Asking arknights.wiki.gg for the avatars of {} operators...", operators.len());
    let (mut kept, mut downloaded, mut bytes) = (0usize, 0usize, 0u64);
    let mut missing: Vec<&str> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for op in &operators {
        // Elite 2 art only exists for operators that can promote twice.
        let kinds: Vec<ImageKind> =
            ImageKind::ALL.into_iter().filter(|k| *k == ImageKind::Icon || op.phases.len() > 2).collect();
        let (urls, skins) = match ask(op, &kinds) {
            Ok(answer) => answer,
            Err(e) => {
                failed.push(format!("{}: {e}", op.name));
                continue;
            }
        };

        // Fetches one avatar unless it's there; its file name if it is now.
        let mut fetch = |file: String, url: &str| -> Option<String> {
            let dest = out.join(&file);
            if dest.exists() {
                kept += 1;
                return Some(file);
            }
            let result = download(url, &dest);
            std::thread::sleep(PAUSE);
            match result {
                Ok(n) => {
                    downloaded += 1;
                    bytes += n;
                    Some(file)
                }
                Err(e) => {
                    failed.push(format!("{} ({file}): {e}", op.name));
                    None
                }
            }
        };
        let mut found = OperatorImages::default();
        for (kind, url) in kinds.into_iter().zip(urls) {
            match url {
                Some(url) => found.set(kind, fetch(kind.file_name(&op.id), &url)),
                None if kind == ImageKind::Icon => missing.push(&op.name),
                None => {}
            }
        }
        found.skins = skins.iter().filter_map(|s| fetch(images::skin_file_name(&op.id, &s.skin), &s.url)).collect();
        index.operators.insert(op.id.clone(), found);
    }

    let json = serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("can't write {}: {e}", path.display()))?;

    println!(
        "{} lists avatars for {} of {} operators ({} with Elite 2 art) and {} skins",
        path.display(),
        index.operators.values().filter(|i| i.icon.is_some()).count(),
        data.operators.len(),
        index.operators.values().filter(|i| i.elite2_icon.is_some()).count(),
        index.operators.values().map(|i| i.skins.len()).sum::<usize>()
    );
    println!("  downloaded {downloaded} files ({:.1} MB), {kept} were already there", bytes as f64 / 1e6);
    if !missing.is_empty() {
        println!("  no avatar on the wiki for: {}", missing.join(", "));
    }
    if !failed.is_empty() {
        println!("  {} requests failed; run again to retry:", failed.len());
        for f in failed.iter().take(10) {
            println!("    {f}");
        }
    }
    println!("The art belongs to Hypergryph/Yostar; keep it on your device rather than in the repo.");
    Ok(())
}

/// Asks the wiki where an operator's avatars are: one address (if there is
/// one) for each of `kinds`, and the skins.
fn ask(op: &OperatorData, kinds: &[ImageKind]) -> Result<(Vec<Option<String>>, Vec<SkinImage>), String> {
    let titles: Vec<String> = kinds.iter().map(|k| k.wiki_title(&op.name)).collect();
    let answer = ureq::get(&images::avatars_url(&op.name, &titles)).set("User-Agent", USER_AGENT).call();
    std::thread::sleep(PAUSE);
    let body = answer
        .map_err(|e| format!("asking the wiki: {e}"))?
        .into_string()
        .map_err(|e| format!("reading the wiki's answer: {e}"))?;
    let unreadable = |e| format!("reading the wiki's answer: {e}");
    let mut urls = images::parse_imageinfo(&body).map_err(unreadable)?;
    let skins = images::parse_skins(&body, &op.name).map_err(unreadable)?;
    Ok((titles.iter().map(|t| urls.remove(t).flatten()).collect(), skins))
}

/// Downloads `url` to `dest` via a `.part` file, returning the size.
fn download(url: &str, dest: &Path) -> Result<u64, String> {
    let response = ureq::get(url).set("User-Agent", USER_AGENT).call().map_err(|e| e.to_string())?;
    let part = dest.with_extension("part");
    let mut file = File::create(&part).map_err(|e| format!("can't write {}: {e}", part.display()))?;
    let bytes = std::io::copy(&mut response.into_reader(), &mut file).map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&part, dest).map_err(|e| format!("can't write {}: {e}", dest.display()))?;
    Ok(bytes)
}

fn load_data(server: &str, dir: &Path) -> Result<GameData, String> {
    let bundle = dir.join(BUNDLE);
    if bundle.exists() {
        match load_bundle(&bundle) {
            Ok(data) if data.format >= FORMAT => return Ok(data),
            // Exported by an older akdata, which read less from the tables.
            _ => eprintln!(
                "note: {} is out of date, so the tables are read instead; run `akdata export --server {server}` to update it",
                bundle.display()
            ),
        }
    }
    load_tables(server, dir)
}

fn show(server: &str, dir: &Path, mut args: Args) -> Result<(), String> {
    let query = args.positional.join(" ");
    if query.is_empty() {
        return Err("which operator? e.g. `akdata show Exusiai`".into());
    }
    let data = load_data(server, dir)?;
    let op = match data.search(&query).as_slice() {
        [] => return Err(format!("no operator matches `{query}`")),
        [one] => *one,
        many => {
            let names: Vec<String> = many.iter().take(15).map(|o| format!("  {} [{}]", o.name, o.id)).collect();
            return Err(format!("`{query}` matches several operators; use the name or id:\n{}", names.join("\n")));
        }
    };

    let choice = build_choice(op, &mut args)?;
    let enemy = Enemy {
        def: args.take_num("def")?.unwrap_or(0.0),
        res: args.take_num("res")?.unwrap_or(0.0),
    };
    args.finish()?;
    print_operator(op, &choice, &enemy)
}

fn build_choice(op: &OperatorData, args: &mut Args) -> Result<BuildChoice, String> {
    let mut c = BuildChoice::maxed(op);
    if let Some(elite) = args.take_num::<u8>("elite")? {
        c.elite = elite;
        c.level = op.phases.get(usize::from(elite)).map_or(1, |p| p.max_level);
        c.skill = op.skills.iter().rposition(|s| s.unlock_elite <= elite);
    }
    if let Some(level) = args.take_num("level")? {
        c.level = level;
    }
    if let Some(p) = args.take_num("potential")? {
        c.potential = p;
    }
    if let Some(t) = args.take_num("trust")? {
        c.trust_pct = t;
    }
    if let Some(n) = args.take_num::<usize>("skill")? {
        c.skill = n.checked_sub(1);
    }
    // Masteries need elite 2; below that, default to level 7.
    let max_level = c.skill.and_then(|i| op.skills.get(i)).map_or(1, |s| s.levels.len());
    c.skill_level = if c.elite >= 2 { max_level } else { max_level.min(7) } as u8;
    if let Some(v) = args.take("skill-level") {
        c.skill_level = match v.to_uppercase().as_str() {
            "M1" => 8,
            "M2" => 9,
            "M3" => 10,
            n => n.parse().map_err(|_| format!("--skill-level: `{v}` isn't 1-10 or M1-M3"))?,
        };
    }
    if let Some(v) = args.take("module") {
        let (n, l) = v.split_once(':').unwrap_or((v.as_str(), "3"));
        let index: usize = n.parse().map_err(|_| format!("--module: `{v}` should look like 1:3"))?;
        let level: u8 = l.parse().map_err(|_| format!("--module: `{v}` should look like 1:3"))?;
        c.module = index.checked_sub(1).map(|index| ModuleChoice { index, level });
    }
    if let Some(t) = args.take_num("targets")? {
        c.targets = t;
    }
    if let Some(v) = args.take("talents") {
        c.talents_on = match v.as_str() {
            "all" => (0..op.talents.len()).collect(),
            "none" | "0" => Vec::new(),
            list => list
                .split(',')
                .map(|n| {
                    let n: usize = n.trim().parse().map_err(|_| format!("--talents: `{v}` should look like 1,2 or all"))?;
                    n.checked_sub(1).filter(|i| *i < op.talents.len()).ok_or_else(|| match op.talents.len() {
                        0 => format!("--talents: {} has no talents that change damage", op.name),
                        1 => format!("--talents: {} has one talent that changes damage, number 1", op.name),
                        count => format!("--talents: {}'s talents are numbered 1 to {count}", op.name),
                    })
                })
                .collect::<Result<_, _>>()?,
        };
    }
    Ok(c)
}

fn skill_level_name(level: u8) -> String {
    match level {
        8..=10 => format!("M{}", level - 7),
        n => format!("Lv{n}"),
    }
}

fn kind_name(k: SkillKind) -> &'static str {
    match k {
        SkillKind::Timed => "timed",
        SkillKind::Ammo => "ammo",
        SkillKind::Proc => "next-attack",
        SkillKind::Burst => "instant",
        SkillKind::Passive => "passive",
        SkillKind::Utility => "utility",
    }
}

fn sp_name(s: SpRecovery) -> &'static str {
    match s {
        SpRecovery::Time => "per second",
        SpRecovery::Attack => "per attack",
        SpRecovery::Hit => "per hit taken",
        SpRecovery::None => "none",
    }
}

fn print_operator(op: &OperatorData, c: &BuildChoice, enemy: &Enemy) -> Result<(), String> {
    let setup = op.setup(c).map_err(|e| format!("{}: {e}", op.name))?;
    let stats = op.stats(c).map_err(|e| e.to_string())?;
    let module = match c.module {
        Some(m) => {
            let md = &op.modules[m.index];
            format!("module {} {} Lv{}", md.type_name, md.name, m.level)
        }
        None => "no module".into(),
    };

    println!(
        "{}  [{}]  {}-star {} ({}), {:?} damage{}",
        op.name,
        op.id,
        op.rarity,
        op.class_name(),
        op.sub_profession,
        op.damage_type,
        if op.deals_damage { "" } else { ", heals/doesn't attack (DPS shown as 0)" }
    );
    println!(
        "Build    E{} Lv{}, potential {}, trust {}%, {module}",
        c.elite, c.level, c.potential, c.trust_pct
    );
    println!(
        "Stats    HP {:.0}  ATK {:.0}  DEF {:.0}  RES {:.0}  interval {:.2}s  ASPD {:.0}",
        stats.max_hp, stats.atk, stats.def, stats.res, stats.base_attack_time, stats.attack_speed
    );
    println!("Enemy    DEF {:.0}  RES {:.0}\n", enemy.def, enemy.res);

    // Whether a talent counted outside skills (false) or during them (true)
    // has effects that aren't modeled.
    let talent_gap = |during_skill: bool| {
        op.unlocked_talents(c).any(|(i, t)| {
            let (outside, during) = t.when.counts(c.talents_on.contains(&i));
            !t.unhandled.is_empty() && if during_skill { during } else { outside }
        })
    };
    const TALENT_NOTE: &str = "a counted talent isn't fully modeled";

    let n = &setup.normal;
    println!(
        "Normal attack      {:>7.0} DPS   ({:.0} per hit, every {:.2}s)",
        n.dps(enemy),
        n.hit_damage(enemy),
        n.attack_interval()
    );
    if talent_gap(false) {
        println!("      ~ approximate: {TALENT_NOTE}");
    }

    for (i, skill) in op.skills.iter().enumerate() {
        let marker = if c.skill == Some(i) { ">" } else { " " };
        if c.elite < skill.unlock_elite {
            println!("{marker}S{} {:<22} locked until E{}", i + 1, skill.name, skill.unlock_elite);
            continue;
        }
        let level = if c.skill == Some(i) { c.skill_level } else { c.skill_level.min(skill.levels.len() as u8) };
        let this = BuildChoice { skill: Some(i), skill_level: level, ..c.clone() };
        let (s, l) = match (op.setup(&this), op.chosen_skill(&this)) {
            (Ok(s), Ok(Some((_, l)))) => (s, l),
            (Err(e), _) | (_, Err(e)) => {
                println!("{marker}S{} {:<22} {e}", i + 1, skill.name);
                continue;
            }
            _ => continue,
        };
        let summary = match l.kind {
            SkillKind::Timed => format!("{:>7.0} DPS while active ({}s)", s.skill_dps(enemy), l.duration),
            SkillKind::Ammo => format!(
                "{:>7.0} DPS while active ({} ammo)",
                s.skill_dps(enemy),
                l.ammo.map_or("?".into(), |a| a.to_string())
            ),
            SkillKind::Passive if l.duration > 0.0 => {
                format!("{:>7.0} DPS for {}s after placing", s.skill_dps(enemy), l.duration)
            }
            SkillKind::Passive => "      - always on, not counted live".to_string(),
            SkillKind::Proc | SkillKind::Burst => format!("{:>7.0} damage per use", s.burst_damage(enemy).unwrap_or(0.0)),
            SkillKind::Utility => "      - no damage change".to_string(),
        };
        let charge = if l.sp_cost > 0.0 {
            format!(", {} SP {}{}", l.sp_cost, sp_name(l.sp_recovery), if l.auto_trigger { ", auto" } else { "" })
        } else {
            String::new()
        };
        println!(
            "{marker}S{} {:<22} {summary}   [{} {}{charge}]",
            i + 1,
            truncate(&skill.name, 22),
            kind_name(l.kind),
            skill_level_name(level)
        );
        let mut notes = Vec::new();
        if !l.unhandled.is_empty() {
            notes.push(format!("not modeled: {}", l.unhandled.join(", ")));
        } else if l.kind == SkillKind::Passive {
            notes.push("passive effects depend on conditions the data doesn't spell out".into());
        }
        // Next-attack skills are averaged into normal attacks.
        if l.kind != SkillKind::Utility && talent_gap(l.kind != SkillKind::Proc) {
            notes.push(TALENT_NOTE.into());
        }
        if !notes.is_empty() {
            println!("      ~ approximate: {}", notes.join("; "));
        }
    }

    if !op.talents.is_empty() {
        println!("\nTalents");
        for (i, talent) in op.talents.iter().enumerate() {
            let unlocked = talent.upgrade_for(c.elite, c.level, c.potential);
            let Some(shown) = unlocked.or(talent.upgrades.first()) else { continue };
            let status = match unlocked.map(|u| u.when) {
                None => format!("locked until {}", unlock_text(shown)),
                Some(TalentWhen::OthersOnly) => "buffs teammates only, not counted".into(),
                // Nothing in it is modeled, so turning it on would change nothing.
                Some(_) if shown.effects.is_none() => "not counted yet".into(),
                Some(TalentWhen::Always) => "always on".into(),
                Some(TalentWhen::DuringSkill) => "during skills".into(),
                Some(TalentWhen::OutsideSkill) => "outside skills".into(),
                Some(TalentWhen::Situational) if c.talents_on.contains(&i) => "situational: on".into(),
                Some(TalentWhen::Situational) => format!("situational: off (count it with --talents {})", i + 1),
            };
            println!(" {:>2} {:<24} {status}", i + 1, truncate(&talent.name, 24));
            for line in wrap(&shown.description, 72) {
                println!("      {line}");
            }
            if unlocked.is_some() && !shown.unhandled.is_empty() {
                println!("      ~ approximate: not modeled: {}", shown.unhandled.join(", "));
            }
        }
    }

    if !op.modules.is_empty() {
        let names: Vec<String> =
            op.modules.iter().enumerate().map(|(i, m)| format!("{}: {} {}", i + 1, m.type_name, m.name)).collect();
        println!("\nModules  {}", names.join("  |  "));
    }
    println!("\nNot included yet: trait effects, module trait/talent upgrades, team buffs.");
    Ok(())
}

/// What unlocks a talent version, e.g. "E1 Lv30" or "E2, potential 5".
fn unlock_text(u: &TalentUpgrade) -> String {
    let mut text = format!("E{}", u.unlock_elite);
    if u.unlock_level > 1 {
        text.push_str(&format!(" Lv{}", u.unlock_level));
    }
    if u.potential > 1 {
        text.push_str(&format!(", potential {}", u.potential));
    }
    text
}

/// Splits `text` into lines of at most `width` characters, keeping its own line breaks.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(max - 1).collect();
        format!("{cut}~")
    }
}
