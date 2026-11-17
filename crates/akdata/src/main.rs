//! `akdata`: download Arknights game data, export the bundle the apps load,
//! and print an operator's stats and DPS.

use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dps_core::Enemy;
use dps_data::{
    convert, load_bundle, table_url, BuildChoice, GameData, ModuleChoice, OperatorData, SkillKind, SkillLevel,
    SpRecovery, Tables, SERVERS, TABLES,
};

const BUNDLE: &str = "operators.json";

const USAGE: &str = "\
akdata - Arknights game data for the live DPS overlay

USAGE:
  akdata fetch  [--server en] [--dir data]
  akdata export [--server en] [--dir data]
  akdata show <operator> [options]

  fetch   download the game tables into <dir>/<server>/
  export  convert them into <dir>/<server>/operators.json, the bundle the apps load
  show    print an operator's stats and DPS (reads the bundle, or the tables if
          there's no bundle yet)

SHOW OPTIONS (default: fully upgraded, potential 1, 100% trust, last skill at max level)
  --elite N  --level N  --potential N  --trust N
  --skill N          skill number 1-3, or 0 for none
  --skill-level N    1-10, or M1/M2/M3
  --module N:L       module number and level, e.g. 1:3
  --targets N        enemies a multi-target skill hits (default 1)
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
    let dir = PathBuf::from(args.take("dir").unwrap_or_else(|| "data".into())).join(&server);
    match command.as_str() {
        "fetch" => {
            args.finish()?;
            fetch(&server, &dir)
        }
        "export" => {
            args.finish()?;
            export(&server, &dir)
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
    println!(
        "  skills fully modeled: {exact} of {} ({:.0}%); the rest are approximate",
        skills.len(),
        100.0 * exact as f64 / skills.len().max(1) as f64
    );
    let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{} {n}", kind_name(*k))).collect();
    println!("  skill kinds: {}", kinds.join(", "));
    Ok(())
}

fn load_data(server: &str, dir: &Path) -> Result<GameData, String> {
    let bundle = dir.join(BUNDLE);
    if bundle.exists() {
        load_bundle(&bundle).map_err(|e| e.to_string())
    } else {
        load_tables(server, dir)
    }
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

    let n = &setup.normal;
    println!(
        "Normal attack      {:>7.0} DPS   ({:.0} per hit, every {:.2}s)",
        n.dps(enemy),
        n.hit_damage(enemy),
        n.attack_interval()
    );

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
            SkillKind::Passive => format!("{:>7.0} DPS with effect on", s.skill_dps(enemy)),
            SkillKind::Proc => format!("{:>7.0} DPS averaged into normal attacks", s.normal_dps(enemy)),
            SkillKind::Burst => format!("{:>7.0} damage per use", s.burst_damage(enemy).unwrap_or(0.0)),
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
        if !l.unhandled.is_empty() {
            println!("      ~ approximate: not modeled: {}", l.unhandled.join(", "));
        } else if l.kind == SkillKind::Passive {
            println!("      ~ approximate: passive effects depend on conditions the data doesn't spell out");
        }
    }

    if !op.modules.is_empty() {
        let names: Vec<String> =
            op.modules.iter().enumerate().map(|(i, m)| format!("{}: {} {}", i + 1, m.type_name, m.name)).collect();
        println!("\nModules  {}", names.join("  |  "));
    }
    println!("\nNot included yet: talents, trait effects, module trait/talent upgrades, team buffs.");
    Ok(())
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let cut: String = s.chars().take(max - 1).collect();
        format!("{cut}~")
    }
}
