//! Operator base stats from game data.
//!
//! `character_table.json` stores each elite phase as two keyframes (level 1
//! and max level); stats in between are linear. Trust adds a bonus that grows
//! linearly up to 100% trust and stays flat after that.

use serde::{Deserialize, Serialize};

/// Trust stops adding stats at this percentage.
pub const TRUST_CAP: f64 = 100.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attributes {
    pub max_hp: f64,
    pub atk: f64,
    pub def: f64,
    pub res: f64,
    /// Seconds between attacks at 100 ASPD.
    pub base_attack_time: f64,
    /// 100 = normal speed. Bonuses use the same field, so +8 ASPD is `attack_speed: 8.0`.
    pub attack_speed: f64,
}

impl Attributes {
    fn lerp(a: &Self, b: &Self, t: f64) -> Self {
        let f = |x: f64, y: f64| x + (y - x) * t;
        Self {
            max_hp: f(a.max_hp, b.max_hp),
            atk: f(a.atk, b.atk),
            def: f(a.def, b.def),
            res: f(a.res, b.res),
            base_attack_time: f(a.base_attack_time, b.base_attack_time),
            attack_speed: f(a.attack_speed, b.attack_speed),
        }
    }

    fn scaled(&self, t: f64) -> Self {
        Self::lerp(&Self::default(), self, t)
    }
}

impl std::ops::Add for Attributes {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self {
            max_hp: self.max_hp + o.max_hp,
            atk: self.atk + o.atk,
            def: self.def + o.def,
            res: self.res + o.res,
            base_attack_time: self.base_attack_time + o.base_attack_time,
            attack_speed: self.attack_speed + o.attack_speed,
        }
    }
}

/// One elite phase of one operator, straight from game data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhaseStats {
    pub max_level: u32,
    /// Stats at level 1.
    pub min: Attributes,
    /// Stats at `max_level`.
    pub max: Attributes,
    /// Bonus at 100% trust (`favorKeyFrames` in game data).
    pub trust_bonus: Attributes,
}

/// How the player has built the operator.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    pub level: u32,
    /// 0..=200, as shown in game.
    pub trust_pct: f64,
    /// Sum of stat bonuses from potentials reached.
    pub potential: Attributes,
    /// Stat bonus from the equipped module, if any.
    pub module: Attributes,
}

impl PhaseStats {
    /// Stats at `level`, clamped to 1..=max_level.
    pub fn at_level(&self, level: u32) -> Attributes {
        let level = level.clamp(1, self.max_level.max(1));
        let t = if self.max_level <= 1 {
            0.0
        } else {
            f64::from(level - 1) / f64::from(self.max_level - 1)
        };
        Attributes::lerp(&self.min, &self.max, t)
    }

    /// Trust bonus at `trust_pct`, which stops growing at 100%.
    pub fn trust_at(&self, trust_pct: f64) -> Attributes {
        self.trust_bonus.scaled(trust_pct.clamp(0.0, TRUST_CAP) / TRUST_CAP)
    }

    /// Final base stats for a build, before any battle buffs.
    pub fn resolve(&self, build: &Build) -> Attributes {
        self.at_level(build.level) + self.trust_at(build.trust_pct) + build.potential + build.module
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase() -> PhaseStats {
        PhaseStats {
            max_level: 81,
            min: Attributes { atk: 300.0, max_hp: 1000.0, base_attack_time: 1.0, attack_speed: 100.0, ..Default::default() },
            max: Attributes { atk: 700.0, max_hp: 2000.0, base_attack_time: 1.0, attack_speed: 100.0, ..Default::default() },
            trust_bonus: Attributes { atk: 60.0, ..Default::default() },
        }
    }

    #[test]
    fn level_endpoints_match_keyframes() {
        let p = phase();
        assert_eq!(p.at_level(1).atk, 300.0);
        assert_eq!(p.at_level(81).atk, 700.0);
    }

    #[test]
    fn level_is_linear_between_keyframes() {
        // level 41 is exactly halfway between 1 and 81
        assert_eq!(phase().at_level(41).atk, 500.0);
    }

    #[test]
    fn level_is_clamped() {
        let p = phase();
        assert_eq!(p.at_level(0).atk, 300.0);
        assert_eq!(p.at_level(200).atk, 700.0);
    }

    #[test]
    fn trust_bonus_caps_at_100() {
        let p = phase();
        assert_eq!(p.trust_at(50.0).atk, 30.0);
        assert_eq!(p.trust_at(100.0).atk, 60.0);
        assert_eq!(p.trust_at(200.0).atk, 60.0);
    }

    #[test]
    fn resolve_adds_everything() {
        let build = Build {
            level: 81,
            trust_pct: 200.0,
            potential: Attributes { atk: 25.0, ..Default::default() },
            module: Attributes { atk: 40.0, attack_speed: 3.0, ..Default::default() },
        };
        let s = phase().resolve(&build);
        assert_eq!(s.atk, 700.0 + 60.0 + 25.0 + 40.0);
        assert_eq!(s.attack_speed, 103.0);
        assert_eq!(s.base_attack_time, 1.0);
    }
}
