use super::{Combatant, StatIdI32, WeaponSlot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImpalerDirection {
    #[default]
    Away,
    North,
    East,
    South,
    West,
}

impl ImpalerDirection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Away => "Away from attacker",
            Self::North => "North",
            Self::East => "East",
            Self::South => "South",
            Self::West => "West",
        }
    }

    pub(super) fn grid_step(self) -> Option<(i32, i32)> {
        match self {
            Self::Away => None,
            Self::North => Some((0, -1)),
            Self::East => Some((1, 0)),
            Self::South => Some((0, 1)),
            Self::West => Some((-1, 0)),
        }
    }
}

pub(super) const IMPALER_STEP_FT: i32 = 10;

/// The same impact rule is used by combat resolution and the Derived display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnockbackRule {
    pub base_threshold: i32,
    pub weapon_adjustment: i32,
    pub mounted_adjustment: i32,
    pub damage_per_step: i32,
    pub damage_multiplier: i32,
}

impl KnockbackRule {
    pub fn feet_per_step(self) -> i32 {
        if self.weapon_adjustment < 0 { IMPALER_STEP_FT } else { 5 }
    }

    pub fn distance_ft(self, raw_damage: i32) -> f32 {
        // Multiply damage before dividing into steps; doubling rounded distance
        // would incorrectly discard partial steps on a charge.
        let impact = i64::from(raw_damage.max(0)) * i64::from(self.damage_multiplier);
        (impact / i64::from(self.damage_per_step) * i64::from(self.feet_per_step())) as f32
    }
}

pub fn knockback_rule_for_attack(
    attacker: &Combatant,
    defender: &Combatant,
    weapon_slot: Option<WeaponSlot>,
    is_ranged: bool,
    charging: bool,
) -> KnockbackRule {
    let weapon = match weapon_slot {
        Some(WeaponSlot::Primary) => Some(&attacker.sheet.offense.weapon),
        Some(WeaponSlot::Secondary) => attacker
            .sheet
            .offense
            .offhand
            .as_ref()
            .map(|hand| &hand.weapon),
        None => None,
    };
    let weapon_adjustment = weapon.map_or(0, |weapon| weapon.defender_knockback_step_adjustment());
    let mounted_adjustment = if !is_ranged
        && attacker.sheet.maneuvers.mounted
        && attacker.sheet.maneuvers.mounted_combat.trot_or_faster
    {
        -5
    } else {
        0
    };
    if mounted_adjustment == 0 && defender.state.active_effects.is_empty() {
        if let Some(p) = &defender.state.prepared {
            if p.knockback.weapon_adjustment == weapon_adjustment {
                return KnockbackRule { damage_multiplier: if charging { 2 } else { 1 }, ..p.knockback };
            }
        }
    }
    let base_threshold = defender.apply_i32(
        StatIdI32::KnockbackStep,
        defender.sheet.defense.knockback_step,
    );
    KnockbackRule {
        base_threshold,
        weapon_adjustment,
        mounted_adjustment,
        damage_per_step: base_threshold
            .saturating_add(weapon_adjustment)
            .saturating_add(mounted_adjustment)
            .max(1),
        damage_multiplier: if charging { 2 } else { 1 },
    }
}
