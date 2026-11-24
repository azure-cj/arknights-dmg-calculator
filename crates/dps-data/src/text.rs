//! Reading the game's descriptions where a parameter's name alone doesn't say
//! what it does:
//!
//! - whether a talent's damage effect depends on the situation, only applies
//!   during (or outside) the skill, or only reaches other operators;
//! - whether a talent's `atk_scale` multiplies the operator's attacks or is a
//!   separate hit ("deals an additional 20% ATK as Arts damage");
//! - what a skill's `{placeholder}` stands for ("Can store {ct} charges",
//!   "{prob:0%} Physical Dodge"), so values that don't change damage aren't
//!   flagged as unmodeled.
//!
//! The rules are written against the English text and were checked against
//! every operator in the game's tables.

use crate::model::{Effects, TalentWhen};

/// Lowercase, without the game's formatting tags, with spaces collapsed.
/// Line breaks are kept, since they separate sentences.
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    let mut space = false;
    for ch in text.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            '\n' => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                space = false;
            }
            c if c.is_whitespace() => space = !out.is_empty() && !out.ends_with('\n'),
            c => {
                if space {
                    out.push(' ');
                    space = false;
                }
                out.extend(c.to_lowercase());
            }
        }
    }
    out.trim_end().to_owned()
}

/// `word` appears in `text` as a whole word (or phrase).
pub fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        boundary(text[..i].chars().next_back()) && boundary(text[i + word.len()..].chars().next())
    })
}

/// The operator a talent belongs to, for deciding whom it buffs.
pub struct Owner<'a> {
    pub name: &'a str,
    /// Class as shown in game, e.g. "Caster".
    pub class: &'a str,
    pub rarity: u8,
}

/// When a talent's `effects` apply to its own operator, read from its text.
pub fn talent_when(description: &str, owner: &Owner, effects: &Effects) -> TalentWhen {
    let text = normalize(description);
    if event_only(&text) {
        return TalentWhen::Situational;
    }
    let name = owner.name.to_lowercase();
    let clauses = effect_clauses(&text);
    // Judge by the clauses that describe this talent's effects, so "Fever +3
    // whenever dealing damage; allies have ASPD +16" isn't taken as a self-buff.
    let mut relevant: Vec<&Clause> = clauses.iter().filter(|c| describes(&c.body, effects)).collect();
    if relevant.is_empty() {
        relevant = clauses.iter().collect();
    }
    let whole = Clause { lead: String::new(), body: text.clone(), sentence: text.clone() };
    if relevant.is_empty() {
        relevant.push(&whole);
    }

    let (mut mine, mut situational, mut during, mut outside) = (false, false, false, false);
    for c in relevant {
        if !includes_owner(c, &name, owner) {
            continue;
        }
        mine = true;
        let (rest, timing) = strip_skill_timing(&format!("{}{}", c.lead, c.body));
        match timing {
            Some(Timing::During) => during = true,
            Some(Timing::Outside) => outside = true,
            None => {}
        }
        if has_condition(&strip_benign(&rest, &name)) {
            situational = true;
        }
    }
    match (mine, situational, during, outside) {
        (false, ..) => TalentWhen::OthersOnly,
        (_, true, ..) => TalentWhen::Situational,
        (_, _, true, _) => TalentWhen::DuringSkill,
        (_, _, _, true) => TalentWhen::OutsideSkill,
        _ => TalentWhen::Always,
    }
}

/// A clause that describes a damage effect, the clauses before it in the same
/// sentence ("When X, ATK +10%"), and the whole sentence.
struct Clause {
    lead: String,
    body: String,
    sentence: String,
}

/// Talents that only work in one event or Integrated Strategies mode start
/// with "In [Mode name], ..." or "During [Mode name], ...".
fn event_only(text: &str) -> bool {
    ["in [", "during ["].iter().any(|start| {
        text.starts_with(start) || [". ", "; ", ", ", "\n"].iter().any(|sep| text.contains(&format!("{sep}{start}")))
    })
}

fn effect_clauses(text: &str) -> Vec<Clause> {
    let mut out: Vec<Clause> = Vec::new();
    for sentence in sentences(text) {
        // Everything before a clause in its sentence can set its condition:
        // "Whenever this unit deals damage, ASPD +3".
        let mut lead = String::new();
        for clause in sentence.split(", ").map(str::trim).filter(|c| !c.is_empty()) {
            if mentions_damage(clause) && (out.is_empty() || !modifies_earlier(clause)) {
                out.push(Clause { lead: lead.clone(), body: clause.to_owned(), sentence: sentence.to_owned() });
            }
            lead.push_str(clause);
            lead.push_str(", ");
        }
    }
    out
}

/// "ATK +10%. If the tiles are ground tiles, ATK +18% instead": a later clause
/// that changes an earlier effect in some situation doesn't decide when the
/// talent as a whole applies.
fn modifies_earlier(clause: &str) -> bool {
    ["additional", "instead", "becomes", "doubles", "doubled"].iter().any(|w| has_word(clause, w))
}

/// Splits at "; ", ". " and line breaks, but not inside numbers like "0.5".
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        let next = bytes.get(i + 1).copied();
        let split = match b {
            b';' | b'\n' => true,
            b'.' => next.is_none_or(|n| n == b' ' || n == b'\n'),
            _ => false,
        };
        if split {
            out.push(&text[start..i]);
            start = i + 1;
        }
    }
    out.push(&text[start..]);
    out.into_iter().map(str::trim).filter(|s| !s.is_empty()).collect()
}

/// True when a clause talks about dealing damage: ATK, ASPD, attack interval,
/// ignoring or lowering DEF/RES, Fragile, or damage dealt rather than taken.
fn mentions_damage(clause: &str) -> bool {
    let at_enemies = clause.contains("enem") || has_word(clause, "target") || has_word(clause, "targets");
    // ATK here is often the scale of a heal or a shield.
    let healing = ["heal", "restor", "barrier", "shield", "recover", "sanctuary"].iter().any(|w| clause.contains(w));
    let defensive = healing
        || (clause.contains("less") && clause.contains("damage"))
        || [
            "damage taken",
            "damage received",
            "damage is received",
            "damage is taken",
            "receives damage",
            "receive damage",
            "takes damage",
            "take damage",
            "taking damage",
            "lethal damage",
            "damage reduction",
            "damage is reduced",
            "dodge",
            "resist",
        ]
        .iter()
        .any(|p| clause.contains(p));
    let lowers_def_or_res = (has_word(clause, "def") || has_word(clause, "res") || clause.contains("resistance"))
        && (clause.contains("reduc") || clause.contains("lower") || clause.contains('-'))
        && at_enemies;
    (has_word(clause, "atk") && !healing)
        || has_word(clause, "aspd")
        || clause.contains("attack interval")
        || clause.contains("attack speed")
        || clause.contains("ignore")
        || clause.contains("fragil")
        || lowers_def_or_res
        || (has_word(clause, "damage") && (at_enemies || !defensive))
}

/// True when a description has some part about dealing damage, so
/// parameters it doesn't explain may change the operator's damage.
pub fn about_damage(description: &str) -> bool {
    let text = normalize(description);
    sentences(&text).into_iter().flat_map(|s| s.split(", ")).any(mentions_damage)
}

/// True when `clause` mentions a stat that `effects` changes.
fn describes(clause: &str, e: &Effects) -> bool {
    let atk = has_word(clause, "atk") || has_word(clause, "damage");
    let def = has_word(clause, "def") || clause.contains("ignore");
    let res = has_word(clause, "res") || clause.contains("resistance") || clause.contains("ignore");
    ((e.atk_pct != 0.0 || e.atk_flat != 0.0 || e.atk_scale != 1.0 || e.crit_chance > 0.0) && atk)
        || (e.aspd != 0.0 && (has_word(clause, "aspd") || clause.contains("attack speed")))
        || (e.interval_delta != 0.0 && clause.contains("interval"))
        || ((e.def_ignore_pct != 0.0 || e.def_ignore_flat != 0.0) && def)
        || ((e.res_ignore_pct != 0.0 || e.res_ignore_flat != 0.0) && res)
        || (e.damage_mult != 1.0 && (atk || clause.contains("fragil")))
}

/// Whether the effect a clause describes reaches the talent's own operator.
fn includes_owner(c: &Clause, name: &str, owner: &Owner) -> bool {
    // Who's buffed comes before any condition: in "ATK +13% when there are no
    // allies nearby", the allies are part of the condition.
    let body = before_condition(&c.body);
    // "this unit and its drones", "Click and her Drones", "The same buff is
    // given to a random ally".
    let self_too = ["this unit and", "to this unit", "self and", "same buff", "same effect"];
    if self_too.iter().any(|p| body.contains(p)) || (!name.is_empty() && body.contains(&format!("{name} and"))) {
        return true;
    }
    if let Some(class) = class_audience(body) {
        return class.eq_ignore_ascii_case(owner.class);
    }
    if let Some(stars) = rarity_audience(body) {
        return stars == owner.rarity;
    }
    // "[Abyssal Hunter] Operators", "'Minoan' Operators", "Ave Mujica members":
    // groups the talent's owner belongs to.
    if body.contains("] operator") || body.contains("' operator") || body.contains(" members") {
        return true;
    }
    if ["all allies", "all allied", "all operators"].iter().any(|p| body.contains(p)) {
        return true;
    }
    // Summons: "Raidian's summons gain ...", or a sentence about a summon
    // that doesn't name the operator ("upgrades a Servant (increases ATK)").
    if has_word(body, "summons") || has_word(body, "summon") {
        return false;
    }
    let names_owner = (!name.is_empty() && c.sentence.contains(name))
        || c.sentence.contains("this unit")
        || ["self", "herself", "himself"].iter().any(|w| has_word(&c.sentence, w));
    if !names_owner && (c.sentence.contains("summon") || c.sentence.contains("servant")) {
        return false;
    }
    let others = [
        "allies",
        "allied",
        "ally",
        "operators",
        "operator",
        "other units",
        "friendly units",
        "equipped units",
        "deployed units",
    ];
    !others.iter().any(|w| has_word(body, w))
}

fn before_condition(body: &str) -> &str {
    [" when ", " while ", " if ", " whenever ", " unless "]
        .iter()
        .filter_map(|w| body.find(w))
        .min()
        .map_or(body, |i| &body[..i])
}

const CLASSES: [&str; 8] = ["vanguard", "guard", "defender", "sniper", "caster", "medic", "supporter", "specialist"];

/// "all [Caster] Operators", "Defender Operators gain": the class named.
fn class_audience(body: &str) -> Option<&'static str> {
    let words: Vec<&str> = body.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| !w.is_empty()).collect();
    words.windows(2).find_map(|pair| {
        let word = pair[0].strip_suffix('s').filter(|c| CLASSES.contains(c)).unwrap_or(pair[0]);
        let class = CLASSES.iter().find(|c| **c == word)?;
        (pair[1] == "operators" || pair[1] == "operator").then_some(*class)
    })
}

/// "all three-star Operators": the rarity named.
fn rarity_audience(body: &str) -> Option<u8> {
    const NUMBERS: [&str; 6] = ["one", "two", "three", "four", "five", "six"];
    let star = body.find("-star operator")?;
    let word = body[..star].rsplit(|c: char| !c.is_alphanumeric()).next()?;
    NUMBERS.iter().position(|n| *n == word).map(|i| i as u8 + 1).or_else(|| word.parse().ok())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Timing {
    During,
    Outside,
}

/// Finds "while the skill is active" / "while this unit has no skill active"
/// and similar, and returns the text without it.
fn strip_skill_timing(text: &str) -> (String, Option<Timing>) {
    const OUTSIDE: [&str; 6] = [
        "no skill active",
        "skill is not active",
        "skill is not activated",
        "skill is inactive",
        "skill is not in effect",
        "not using a skill",
    ];
    const DURING: [&str; 7] = [
        "skill is active",
        "skill is activated",
        "skill activation",
        "skill is in effect",
        "skill duration",
        "during the skill",
        "during skill",
    ];
    for (phrases, timing) in [(&OUTSIDE[..], Timing::Outside), (&DURING[..], Timing::During)] {
        if let Some((start, end)) = phrases.iter().find_map(|p| text.find(p).map(|i| (i, i + p.len()))) {
            // Also drop the "when/while/after ..." that introduces it.
            let intro = ["when ", "while ", "after ", "during ", "upon ", "on "]
                .iter()
                .filter_map(|w| text[..start].rfind(w))
                .max()
                .filter(|i| start - i < 30)
                .unwrap_or(start);
            let mut rest = format!("{} {}", &text[..intro], &text[end..]);
            if timing == Timing::During {
                // "while skill is active and for 10 seconds after skill ends"
                for tail in ["after skill ends", "after the skill ends"] {
                    if let Some(i) = rest.find(tail) {
                        let from = rest[..i].rfind(" and ").unwrap_or(i);
                        rest.replace_range(from..i + tail.len(), "");
                    }
                }
            }
            return (rest, Some(timing));
        }
    }
    (text.to_owned(), None)
}

/// Removes phrases that look like conditions but always hold while the
/// operator is fighting: "When deployed, ...", "... when attacking", "does not
/// stack".
fn strip_benign(text: &str, name: &str) -> String {
    let mut out = text.to_owned();
    let mut anywhere: Vec<String> =
        ["does not stack", "do not stack", "doesn't stack", "cannot stack"].map(String::from).to_vec();
    // "Testy and her Drones gain ASPD": the drones are who's buffed, not a target.
    for pronoun in ["her", "his", "its", "their"] {
        for summons in ["drones", "drone", "summons", "summon"] {
            anywhere.push(format!("and {pronoun} {summons}"));
        }
    }
    for phrase in &anywhere {
        out = out.replace(phrase.as_str(), " ");
    }

    // These only count as benign where a clause ends: "When deployed, ATK
    // +10%" is always on, "When deployed on a tile next to ..." isn't.
    let mut at_end: Vec<String> = Vec::new();
    for who in ["this unit", name] {
        if who.is_empty() {
            continue;
        }
        for state in ["deployed", "on the field", "on the battlefield", "in the squad", "in your squad"] {
            for verb in ["when", "while", "if"] {
                at_end.push(format!("{verb} {who} is {state}"));
            }
        }
    }
    at_end.extend(["when deployed", "while deployed", "upon deployment"].map(String::from));
    if !(out.contains("seconds after deployment") || out.contains("s after deployment")) {
        at_end.push("after deployment".into());
    }
    at_end.extend(
        [
            "when attacking an enemy",
            "when attacking a target",
            "when attacking",
            "whenever dealing damage",
            "when dealing damage",
            "when using normal attacks and skills",
            "when using normal attacks",
        ]
        .map(String::from),
    );
    for phrase in &at_end {
        let mut from = 0;
        while let Some(i) = out[from..].find(phrase.as_str()).map(|i| i + from) {
            let end = i + phrase.len();
            let rest = out[end..].trim_start();
            if rest.is_empty() || rest.starts_with([',', ';', '.', '(', ')', '\n']) {
                out.replace_range(i..end, " ");
                from = i + 1;
            } else {
                from = end;
            }
        }
    }
    out
}

/// True when text still names a condition after the benign ones are removed.
/// Durations ("Stun for 2 seconds") aren't conditions; timed starts are caught
/// by "after" ("after being deployed for 10 seconds").
fn has_condition(text: &str) -> bool {
    const WORDS: [&str; 41] = [
        "when",
        "while",
        "if",
        "after",
        "against",
        "whenever",
        "until",
        "before",
        "below",
        "above",
        "blocked",
        "blocking",
        "aerial",
        "drone",
        "drones",
        "invisible",
        "elite",
        "elites",
        "leader",
        "leaders",
        "boss",
        "defeat",
        "defeating",
        "defeated",
        "stack",
        "stacks",
        "stacking",
        "stored",
        "consecutive",
        "continuous",
        "machine",
        "slowed",
        "stunned",
        "bound",
        "frozen",
        "feared",
        "sleeping",
        "levitated",
        "cold",
        "silenced",
        "splash",
    ];
    const PHRASES: [&str; 16] = [
        "each time",
        "every time",
        "for every",
        "for each",
        "less than",
        "more than",
        "at least",
        "hp is",
        "not yet",
        "this area",
        "] enem",
        "] target",
        "first attack",
        "first hit",
        "first time",
        "without",
    ];
    WORDS.iter().any(|w| has_word(text, w)) || PHRASES.iter().any(|p| text.contains(p))
}

/// True when a talent's negative ATK, ASPD, DEF or RES value is aimed at
/// enemies ("reduce the DEF of the target hit", "inflict Cinder: ATK -10%")
/// rather than being a drawback on the operator.
pub fn aims_at_enemies(description: &str) -> bool {
    let text = normalize(description);
    text.contains("enem") || has_word(&text, "target") || has_word(&text, "targets") || text.contains("inflict")
}

/// True when a talent's chance raises the damage of the hit it lands on:
/// "20% chance to increase ATK to 160%", "20% chance for attacks to deal 165%
/// damage", "30% chance to inflict ... Fragility".
pub fn chance_to_boost(description: &str) -> bool {
    let text = normalize(description);
    text.match_indices("chance").any(|(i, _)| {
        let after: String = text[i..].chars().take(45).collect();
        ["increas", "deal", "raise", "inflict", "apply"].iter().any(|v| after.contains(v))
    })
}

/// True when a talent picks one of several effects at random ("Each attack
/// will randomly trigger one of the following effects").
pub fn is_random_effect(description: &str) -> bool {
    let text = normalize(description);
    text.contains("one of the following") || text.contains("randomly trigger") || text.contains("random effect")
}

/// Cues that a talent's damage comes from a separate source: a summon, an
/// explosion, damage over time, a counterattack.
const SEPARATE_HIT: [&str; 18] = [
    "explo",
    "bombard",
    "struck by",
    "sends out",
    "lightning",
    "detonat",
    "of its atk",
    "at least",
    "per second",
    "every second",
    "reflect",
    "as elemental",
    "as burn",
    "as necrosis",
    "as nervous",
    "bleed",
    "'s atk as",
    "of atk as",
];

/// True when a talent's `damage_scale` belongs to a separate source of damage
/// rather than multiplying the operator's own hits.
pub fn is_separate_hit(description: &str) -> bool {
    let text = normalize(description);
    SEPARATE_HIT.iter().any(|c| text.contains(c))
}

/// True when a talent's `atk_scale` is a separate hit ("deals an additional
/// 20% ATK as Arts damage", "Enemies take 130% of ATK as Elemental damage")
/// rather than a multiplier on the operator's attacks.
pub fn is_extra_hit(description: &str) -> bool {
    let text = normalize(description);
    if SEPARATE_HIT.iter().any(|c| text.contains(c)) || text.contains("take ") || text.contains("receive") {
        return true;
    }
    // "an additional 20% ATK", "an additional attack of 43% ATK", but not
    // "recover 2 additional SP".
    let words: Vec<&str> =
        text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    words.iter().enumerate().any(|(i, w)| {
        (*w == "additional" || *w == "extra")
            && words[i + 1..]
                .iter()
                .take(6)
                .any(|n| ["atk", "attack", "attacks", "damage", "hit", "hits", "strike"].contains(n))
    })
}

/// What a skill's `{key}` placeholder stands for, when it's something that
/// doesn't change the operator's damage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    /// "Can store {ct} charges".
    Charges,
    /// "{prob:0%} Physical Dodge".
    Dodge,
    /// "{prob:0%} chance to Stun".
    StatusChance,
    /// "generates {value} DP".
    Dp,
}

/// Reads the text right after `{key}` (or `{key:format}`, `{-key...}`) in a
/// skill description. `template` should already be [`normalize`]d.
pub fn placeholder(template: &str, key: &str) -> Option<Placeholder> {
    let key = key.to_lowercase();
    let mut search = 0;
    while let Some(found) = template[search..].find('{') {
        let open = search + found;
        let close = open + template[open..].find('}')?;
        let inner = template[open + 1..close].trim_start_matches('-');
        let name = inner.split(':').next().unwrap_or(inner);
        search = close + 1;
        if name != key {
            continue;
        }
        let after = template[close + 1..].trim_start();
        let after = after.strip_prefix("(s)").or_else(|| after.strip_prefix('s')).unwrap_or(after).trim_start();
        if after.starts_with("charge") {
            return Some(Placeholder::Charges);
        }
        if after.starts_with("dp") && after[2..].chars().next().is_none_or(|c| !c.is_alphanumeric()) {
            return Some(Placeholder::Dp);
        }
        let dodge = ["chance to dodge", "physical dodge", "arts dodge", "physical and arts dodge", "dodge"];
        if dodge.iter().any(|d| after.starts_with(d)) {
            return Some(Placeholder::Dodge);
        }
        if let Some(rest) = after.strip_prefix("chance to ") {
            let rest = rest.strip_prefix("be ").unwrap_or(rest);
            let rest = rest.strip_prefix("inflict ").unwrap_or(rest);
            const STATUS: [&str; 10] =
                ["stun", "bind", "levitat", "slow", "sleep", "freez", "silenc", "cold", "fear", "frighten"];
            if STATUS.iter().any(|s| rest.starts_with(s)) {
                return Some(Placeholder::StatusChance);
            }
        }
    }
    None
}

/// True when `{key}` sits in a sentence about dealing damage that names no
/// condition: "the Arts damage dealt by every attack is only
/// {damage_scale:0%} of ATK", but not "damage dealt to enemies with less than
/// 50% HP increases to {damage_scale:0%}".
pub fn placeholder_is_plain_damage(template: &str, key: &str) -> bool {
    let key = key.to_lowercase();
    // `{damage_scale}` or `{damage_scale:0%}`, not `{damage_scale_display}`.
    let forms = ["{", "{-"].map(|open| [format!("{open}{key}}}"), format!("{open}{key}:")]);
    sentences(template)
        .into_iter()
        .find(|s| forms.iter().flatten().any(|f| s.contains(f.as_str())))
        .is_some_and(|s| mentions_damage(s) && !has_condition(&strip_benign(&strip_skill_timing(s).0, "")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn when_with(text: &str, class: &str, effects: &Effects) -> TalentWhen {
        talent_when(text, &Owner { name: "Testy", class, rarity: 6 }, effects)
    }

    fn when(text: &str, class: &str) -> TalentWhen {
        when_with(text, class, &Effects::default())
    }

    #[test]
    fn normalize_strips_tags_and_case() {
        assert_eq!(normalize("ATK <@ba.kw>+8%</>  (+2%)\nDone "), "atk +8% (+2%)\ndone");
    }

    #[test]
    fn plain_buffs_always_apply() {
        for text in [
            "ATK +8%",
            "ASPD +8; Attacks ranged enemies first",
            "Max HP +8% (+2%); ATK +8% (+2%)",
            "Attacks ignore 175 (+15) DEF",
            "ATK +8% (+2%); Max HP +13% (+3%); The same buff is given to a random ally when Testy is deployed",
            "ATK +12% (+2%), all allied units' Redeployment Time -12% (+2%) when this unit is in the squad.",
            "DEF -35%; ASPD +21 (+3)",
            "RES of enemies within range -44% (+4%)",
            "Gains +10 ASPD and reduces all damage taken by 30%",
            "ATK and DEF +13% (+2%) when this unit is deployed",
        ] {
            assert_eq!(when(text, "Sniper"), TalentWhen::Always, "{text}");
        }
    }

    #[test]
    fn crit_talents_always_apply() {
        for text in [
            "When attacking, has a 20% chance to increase the current damage of that attack to 160% (+10%)",
            "When attacking, 25% chance to increase that attack's ATK to 160% (+10%)",
            "ASPD +6, 15% chance to increase ATK to 150% when attacking",
            "When dealing damage, there is a 10% chance to increase ATK to 165% (+5%) and Frighten the target for 5s",
            "20% chance for attacks to deal 165% (+5%) damage and reduce the target's ATK by 15% for 3 seconds (Does not stack)",
            "Has a 30% chance to increase the ATK of the current attack by 60% when using Normal Attacks and skills",
        ] {
            assert_eq!(when(text, "Sniper"), TalentWhen::Always, "{text}");
        }
    }

    #[test]
    fn class_and_group_buffs_include_their_owner_if_they_belong() {
        let text = "All [Caster] Operators' ATK +16% (+2%) when Testy is deployed";
        assert_eq!(when(text, "Caster"), TalentWhen::Always);
        assert_eq!(when(text, "Sniper"), TalentWhen::OthersOnly);
        assert_eq!(when("When deployed, all Supporter Operators gain +11% (+2%)ATK", "Supporter"), TalentWhen::Always);
        assert_eq!(when("When deployed, all three-star Operators gain +11% (+1%) ATK", "Guard"), TalentWhen::OthersOnly);
        for text in [
            "When this unit is in the squad, all [Abyssal Hunter] Operators gain +16% (+2%) ATK",
            "When Testy is in the squad, DP lower limit reduced by 4 (+1), and [Rhodes Island] Operator ATK +4%",
            "Testy and her Drones gain +12 ASPD",
            "All allies' ASPD +8 (+1)",
            "When deployed, grants +8% ATK to this unit and a random deployed Caster Operator",
        ] {
            assert_eq!(when(text, "Guard"), TalentWhen::Always, "{text}");
        }
        assert_eq!(
            when("ATK of Melee allies in the 8 surrounding tiles +12% (+2%) when Testy is deployed", "Guard"),
            TalentWhen::OthersOnly
        );
    }

    #[test]
    fn allies_in_a_condition_dont_make_a_buff_others_only() {
        let text = "ATK and DEF +13% (+2%) when there are no allies in the four adjacent tiles";
        assert_eq!(when(text, "Vanguard"), TalentWhen::Situational);
    }

    #[test]
    fn summon_buffs_are_for_others() {
        assert_eq!(
            when("Testy's summons gain Inspiration equal to 15% (+3%) of her ATK, DEF, and HP", "Supporter"),
            TalentWhen::OthersOnly
        );
        let text = "When an enemy is defeated within Attack Range, summons a Servant (max 3); if no more Servants can \
                    be summoned, upgrades a Servant instead (increases Block, and increases HP, ATK, and DEF by more)";
        assert_eq!(when(text, "Caster"), TalentWhen::OthersOnly);
        let text = "When Testy or her summons attack enemies with less than 60% HP, increases ATK to 145%";
        assert_eq!(when(text, "Caster"), TalentWhen::Situational);
    }

    #[test]
    fn the_clause_with_the_effect_decides() {
        let aspd = Effects { aspd: 16.0, ..Effects::default() };
        let text = "Fever +3 whenever dealing damage to enemies; Operators within her Attack Range have ASPD +16 (+4)";
        assert_eq!(when_with(text, "Guard", &aspd), TalentWhen::OthersOnly);
    }

    #[test]
    fn situational_talents_are_found() {
        for text in [
            "ATK +50% when attacking aerial targets",
            "When there are no enemies in the surrounding 4 tiles, ATK +10% (+2%)",
            "When there is at least 1 other Operator within range, +17% (+2%) ATK",
            "ASPD +14 (+2) when not blocking an enemy, ATK +14% (+2%) when blocking an enemy",
            "Increases damage dealt to enemies below 40% HP by 30% (+6%)",
            "Deals 45% (+5%) more damage to enemies that are not blocked by this unit",
            "When attacking the same target, each attack increases ATK by 9% (+1%), stacking up to 3 times",
            "Each consecutive attack on the same target increases ATK by 6% (+1%), stacking up to 5 times.",
            "In [Phantom & Crimson Solitaire], ATK +15% and ASPD +30",
            "During [Expeditioner's Joklumarkar], attacks deal an additional 30% of ATK as Necrosis",
            "Max HP +5%, gain Vigor effect of +22% (+2%)ATK when HP is above 50%",
            "ATK +30% for 15 seconds after deployment",
            "For 40s after deployment, attacks also deal 60 Necrosis, and inflict 10% [Arts Fragility]",
            "Stays Invisible normally. The first attack made gains +54% (+4%) ATK and removes Invisibility.",
            "Instead of retreating when defeated, recover HP to max and gain -50% Max HP, +21(+3) ASPD",
            "the Mirage will not attack, but when attacked, inflicts 22% (+2%) Fragile to the attacker",
            "Deals 22% (+2) more Physical damage to ground enemies that have not yet dealt damage to her",
            "When deployed on a tile adjacent to previous deployment point, +15% ATK for 30s",
            "When deployed, Ave Mujica members deal 15% (+5%) more damage to Slowed or Feared enemies",
            "Stored attacks deal 134% (+4%) damage",
            "Clockwork Fowlbeasts and Testy deal 20% more damage to Machine enemies",
        ] {
            assert_eq!(when(text, "Guard"), TalentWhen::Situational, "{text}");
        }
    }

    #[test]
    fn modifiers_of_an_earlier_effect_dont_decide() {
        for text in [
            "ASPD +21(+3). Effect doubles when there are [Sea Monster] enemies on the battlefield.",
            "ASPD +10 (+2); gain an additional ASPD +6 if there is high ground in the 4 adjacent tiles.",
            "ATK +10% (+2%). If the four adjacent tiles are ground tiles, ATK +18% (+2%) instead",
            "ATK +13% (+3%), which becomes ATK +18% (+3%) after defeating an enemy",
        ] {
            assert_eq!(when(text, "Guard"), TalentWhen::Always, "{text}");
        }
    }

    #[test]
    fn skill_timing_is_found() {
        assert_eq!(
            when("When skill is active, ATK +18% (+3%), Block becomes 0 and Testy gains Camouflage", "Guard"),
            TalentWhen::DuringSkill
        );
        assert_eq!(
            when("While skill is active and for 10 seconds after skill ends, ATK +16% (+3%)", "Guard"),
            TalentWhen::DuringSkill
        );
        assert_eq!(when("While this unit has no skill active, ASPD +30 (+3)", "Caster"), TalentWhen::OutsideSkill);
    }

    #[test]
    fn damage_mentions() {
        assert!(about_damage("Attacks inflict RES -10 and Arts damage taken +165 (+15) on targets for 5s."));
        assert!(!about_damage("Gains status resistance and -50% (+10%) damage taken from environmental effects"));
        assert!(!about_damage("Healing grants the target Operator a Barrier equal to 22% (+2%) of Testy's ATK"));
        assert!(!about_damage("Has a 23% (+3%) chance to resist Physical and Arts damage"));
        assert!(!about_damage("Can summon 4 Tentacles to help in combat"));
    }

    #[test]
    fn extra_hits_and_crits() {
        assert!(is_extra_hit("Attacks deal an additional 20% ATK as Arts Damage"));
        assert!(is_extra_hit("When Trait ATK increase reaches its maximum, each attack is followed by an additional attack of 43% ATK"));
        assert!(is_extra_hit("Enemies take 145% (+10%) of Testy's ATK as Elemental Damage when they trigger Paralysis"));
        assert!(is_extra_hit("On skill activation, sends out Rift Cloudbeast to attack, dealing 185% (+5%) ATK as Physical damage"));
        assert!(!is_extra_hit("ATK increased to 125% (+5%) and recover 2 additional SP when hitting an enemy with full HP"));
        assert!(!is_extra_hit("If no attack is made for 2 seconds, the next attack deals 133% (+3%) ATK as Physical damage"));
        assert!(chance_to_boost("20% chance for attacks to deal 165% (+5%) damage"));
        assert!(chance_to_boost("Has 30% chance of increasing ATK to 150% when attacking"));
        assert!(!chance_to_boost("there is a 25% chance to bombard the enemies within that Operator's Attack Range, dealing 165%"));
        assert!(is_random_effect("Each attack will randomly trigger one of the following effects: ..."));
    }

    #[test]
    fn sentences_split_but_not_inside_numbers() {
        assert_eq!(sentences("a 0.5 b. c; d\ne"), ["a 0.5 b", "c", "d", "e"]);
    }

    #[test]
    fn placeholders_that_dont_change_damage() {
        let t = normalize("Deals {atk_scale:0%} ATK damage. Can store {ct} charge(s)");
        assert_eq!(placeholder(&t, "ct"), Some(Placeholder::Charges));
        assert_eq!(placeholder(&t, "atk_scale"), None);
        let t = normalize("Gain {prob:0%} Physical Dodge and obtain {cost} DP; recovers {value} DP over time");
        assert_eq!(placeholder(&t, "prob"), Some(Placeholder::Dodge));
        assert_eq!(placeholder(&t, "value"), Some(Placeholder::Dp));
        let t = normalize("each hit has a {attack@prob:0%} chance to Levitate the target");
        assert_eq!(placeholder(&t, "attack@prob"), Some(Placeholder::StatusChance));
        let t = normalize("Can store {cnt} charges");
        assert_eq!(placeholder(&t, "cnt"), Some(Placeholder::Charges));
    }

    #[test]
    fn damage_placeholders() {
        let t = normalize("ATK +{atk:0%}. Increase Arts damage dealt to enemies with less than 50% HP to {damage_scale:0%}");
        assert!(!placeholder_is_plain_damage(&t, "damage_scale"));
        let t = normalize("Attack Interval reduces dramatically, but the Arts damage dealt by every attack is only {damage_scale:0%} of ATK");
        assert!(placeholder_is_plain_damage(&t, "damage_scale"));
        let t = normalize("Reduces Arts damage taken by {damage_scale:0%}");
        assert!(!placeholder_is_plain_damage(&t, "damage_scale"));
        assert!(!placeholder_is_plain_damage(&t, "atk"));
        let t = normalize("attacks deal {bird_atk_scale:0%} ATK as Physical damage and inflict {damage_scale_display:0%} Fragile");
        assert!(!placeholder_is_plain_damage(&t, "damage_scale"));
    }
}
