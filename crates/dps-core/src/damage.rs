//! Per-hit damage and DPS formulas.

use serde::{Deserialize, Serialize};

/// Every hit deals at least this fraction of the attacker's hit value
/// (physical and arts).
pub const MIN_DAMAGE_RATIO: f64 = 0.05;
/// Attack speed is clamped to this range (100 = no change).
pub const ASPD_MIN: f64 = 10.0;
pub const ASPD_MAX: f64 = 600.0;
/// RES is a percentage.
pub const RES_MAX: f64 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DamageType {
    Physical,
    Arts,
    True,
}

/// The enemy being hit. Debuffs such as "DEF -30%" should already be applied
/// to these values by whoever builds the enemy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Enemy {
    pub def: f64,
    pub res: f64,
}

/// Everything needed to turn one operator's state (normal attack, or skill
/// active) into damage. The data layer builds one of these per state from game
/// data; the battle tracker only switches between them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AttackProfile {
    pub damage_type: DamageType,
    /// ATK after level, potential, trust and module.
    pub base_atk: f64,
    /// Flat additions to ATK (e.g. inspiration-style buffs).
    pub flat_atk: f64,
    /// Sum of "+X% ATK" buffs; 0.4 means +40%.
    pub atk_pct: f64,
    /// Per-hit multiplier; "deals 150% ATK" means 1.5.
    pub atk_scale: f64,
    /// Seconds between attacks at 100 ASPD, after interval-changing skills.
    pub base_interval: f64,
    /// 100 plus the sum of ASPD buffs.
    pub aspd: f64,
    pub hits_per_attack: f64,
    /// Average number of enemies each attack hits.
    pub targets: f64,
    /// Attacker-side "ignore X% DEF" (0.0..=1.0) and "ignore X DEF".
    pub def_ignore_pct: f64,
    pub def_ignore_flat: f64,
    /// Attacker-side "ignore X% RES" (0.0..=1.0) and "ignore X RES".
    pub res_ignore_pct: f64,
    pub res_ignore_flat: f64,
    /// Product of damage-dealt and damage-taken multipliers (fragile, etc.).
    pub damage_mult: f64,
    /// Chance (0.0..=1.0) that a hit's value is multiplied by `crit_scale`,
    /// as in "20% chance to increase ATK to 160%". Damage is averaged over it.
    pub crit_chance: f64,
    pub crit_scale: f64,
    /// Inspiration from an ally: ATK added after the percentage buffs.
    pub inspire: f64,
}

impl Default for AttackProfile {
    fn default() -> Self {
        Self {
            damage_type: DamageType::Physical,
            base_atk: 0.0,
            flat_atk: 0.0,
            atk_pct: 0.0,
            atk_scale: 1.0,
            base_interval: 1.0,
            aspd: 100.0,
            hits_per_attack: 1.0,
            targets: 1.0,
            def_ignore_pct: 0.0,
            def_ignore_flat: 0.0,
            res_ignore_pct: 0.0,
            res_ignore_flat: 0.0,
            damage_mult: 1.0,
            crit_chance: 0.0,
            crit_scale: 1.0,
            inspire: 0.0,
        }
    }
}

impl AttackProfile {
    /// ATK shown on the operator after buffs, before the skill's hit multiplier.
    pub fn final_atk(&self) -> f64 {
        (self.base_atk + self.flat_atk) * (1.0 + self.atk_pct) + self.inspire
    }

    /// Raw value of one hit before the target's DEF or RES.
    pub fn hit_value(&self) -> f64 {
        self.final_atk() * self.atk_scale
    }

    /// Enemy DEF after this attacker's DEF-ignore effects (percentage first, then flat).
    pub fn effective_def(&self, enemy: &Enemy) -> f64 {
        (enemy.def * (1.0 - self.def_ignore_pct) - self.def_ignore_flat).max(0.0)
    }

    /// Enemy RES after this attacker's RES-ignore effects, clamped to 0..=100.
    pub fn effective_res(&self, enemy: &Enemy) -> f64 {
        (enemy.res * (1.0 - self.res_ignore_pct) - self.res_ignore_flat).clamp(0.0, RES_MAX)
    }

    /// Damage one hit deals to `enemy`, averaged over critical hits.
    pub fn hit_damage(&self, enemy: &Enemy) -> f64 {
        let hit = self.hit_value();
        let normal = self.damage_from(hit, enemy);
        let chance = self.crit_chance.clamp(0.0, 1.0);
        if chance > 0.0 {
            // DEF is subtracted from each hit, so average the two outcomes
            // rather than the hit values.
            (1.0 - chance) * normal + chance * self.damage_from(hit * self.crit_scale, enemy)
        } else {
            normal
        }
    }

    /// Damage dealt to `enemy` by a hit worth `hit` before DEF and RES.
    fn damage_from(&self, hit: f64, enemy: &Enemy) -> f64 {
        let floor = hit * MIN_DAMAGE_RATIO;
        let dealt = match self.damage_type {
            DamageType::Physical => (hit - self.effective_def(enemy)).max(floor),
            DamageType::Arts => (hit * (1.0 - self.effective_res(enemy) / RES_MAX)).max(floor),
            DamageType::True => hit,
        };
        dealt * self.damage_mult
    }

    /// ASPD after clamping to the game's limits.
    pub fn effective_aspd(&self) -> f64 {
        self.aspd.clamp(ASPD_MIN, ASPD_MAX)
    }

    /// Real seconds between attacks at 1x game speed.
    pub fn attack_interval(&self) -> f64 {
        self.base_interval / (self.effective_aspd() / 100.0)
    }

    /// Damage per second of game time against `enemy`, summed over all targets.
    pub fn dps(&self, enemy: &Enemy) -> f64 {
        let interval = self.attack_interval();
        if interval <= 0.0 {
            return 0.0;
        }
        self.hit_damage(enemy) * self.hits_per_attack * self.targets / interval
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn physical(atk: f64) -> AttackProfile {
        AttackProfile { base_atk: atk, ..Default::default() }
    }

    fn arts(atk: f64) -> AttackProfile {
        AttackProfile { base_atk: atk, damage_type: DamageType::Arts, ..Default::default() }
    }

    #[test]
    fn physical_subtracts_def() {
        let e = Enemy { def: 300.0, res: 0.0 };
        assert!(close(physical(1000.0).hit_damage(&e), 700.0));
    }

    #[test]
    fn physical_has_five_percent_floor() {
        let e = Enemy { def: 2000.0, res: 0.0 };
        assert!(close(physical(1000.0).hit_damage(&e), 50.0));
    }

    #[test]
    fn arts_scales_by_res() {
        let e = Enemy { def: 0.0, res: 30.0 };
        assert!(close(arts(1000.0).hit_damage(&e), 700.0));
    }

    #[test]
    fn arts_has_five_percent_floor_and_res_is_capped() {
        let e = Enemy { def: 0.0, res: 150.0 };
        assert!(close(arts(1000.0).hit_damage(&e), 50.0));
    }

    #[test]
    fn true_damage_ignores_def_and_res() {
        let e = Enemy { def: 5000.0, res: 90.0 };
        let p = AttackProfile { base_atk: 400.0, damage_type: DamageType::True, ..Default::default() };
        assert!(close(p.hit_damage(&e), 400.0));
    }

    #[test]
    fn atk_buffs_add_then_skill_scale_multiplies() {
        let p = AttackProfile {
            base_atk: 500.0,
            flat_atk: 100.0,
            atk_pct: 0.5,
            atk_scale: 2.0,
            ..Default::default()
        };
        assert!(close(p.final_atk(), 900.0));
        assert!(close(p.hit_value(), 1800.0));
    }

    #[test]
    fn def_ignore_applies_percentage_then_flat() {
        let e = Enemy { def: 1000.0, res: 0.0 };
        let p = AttackProfile {
            base_atk: 1000.0,
            def_ignore_pct: 0.4,
            def_ignore_flat: 100.0,
            ..Default::default()
        };
        // 1000 * 0.6 - 100 = 500 effective DEF
        assert!(close(p.effective_def(&e), 500.0));
        assert!(close(p.hit_damage(&e), 500.0));
    }

    #[test]
    fn damage_mult_applies_after_floor() {
        let e = Enemy { def: 5000.0, res: 0.0 };
        let p = AttackProfile { base_atk: 1000.0, damage_mult: 1.3, ..Default::default() };
        assert!(close(p.hit_damage(&e), 65.0));
    }

    #[test]
    fn crits_average_the_damage_of_both_outcomes() {
        let e = Enemy { def: 500.0, res: 0.0 };
        let p = AttackProfile { base_atk: 1000.0, crit_chance: 0.2, crit_scale: 1.6, ..Default::default() };
        // 80% of hits deal 1000 - 500, 20% deal 1600 - 500.
        assert!(close(p.hit_damage(&e), 0.8 * 500.0 + 0.2 * 1100.0));
        // Against high DEF, normal hits fall to the 5% floor (50) while crits
        // still deal 400. Averaging ATK first (1120, also floored) would give 56.
        let armored = Enemy { def: 1200.0, res: 0.0 };
        assert!(close(p.hit_damage(&armored), 0.8 * 50.0 + 0.2 * 400.0));
    }

    #[test]
    fn aspd_shortens_interval_and_is_clamped() {
        let mut p = AttackProfile { base_interval: 1.6, aspd: 200.0, ..Default::default() };
        assert!(close(p.attack_interval(), 0.8));
        p.aspd = 5000.0;
        assert!(close(p.attack_interval(), 1.6 / 6.0));
        p.aspd = 1.0;
        assert!(close(p.attack_interval(), 16.0));
    }

    #[test]
    fn dps_counts_hits_and_targets() {
        let e = Enemy { def: 200.0, res: 0.0 };
        let p = AttackProfile {
            base_atk: 700.0,
            base_interval: 1.0,
            hits_per_attack: 2.0,
            targets: 3.0,
            ..Default::default()
        };
        // 500 per hit * 2 hits * 3 targets / 1s
        assert!(close(p.dps(&e), 3000.0));
    }
}
