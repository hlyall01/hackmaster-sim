//! Improvements belong to individual items. Catalog entries stay reusable by both fighters.
use super::{Armor, ArmorType, ShieldPreset, WeaponPreset, WeaponSize};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct GearMasterwork {
    pub weapons: BTreeMap<String, WeaponMasterwork>,
    pub offhand: BTreeMap<String, WeaponMasterwork>,
    pub shields: BTreeMap<String, ShieldMasterwork>,
    pub armor: BTreeMap<String, ArmorMasterwork>,
}

impl GearMasterwork {
    pub fn is_empty(&self) -> bool {
        self.weapons.is_empty()
            && self.offhand.is_empty()
            && self.shields.is_empty()
            && self.armor.is_empty()
    }

    pub fn weapon(&self, name: &str, offhand: bool) -> WeaponMasterwork {
        let items = if offhand {
            &self.offhand
        } else {
            &self.weapons
        };
        items.get(name).copied().unwrap_or_default()
    }

    pub fn armor_for(&self, label: &str) -> ArmorMasterwork {
        self.armor.get(label).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponMasterwork {
    #[default]
    None,
    Reach,
    AttackPenetration,
    DefensePenetration,
    Lightweight,
    DrPenetration,
    Critical3,
    Critical6,
    Larger,
    Customized(WeaponTrade),
    FumbleChoice,
    Ornate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeStat {
    Reach,
    Speed,
    Damage,
    DrPenetration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct WeaponTrade {
    pub improve: TradeStat,
    pub sacrifice: TradeStat,
    pub amount: u8,
}

impl WeaponTrade {
    pub fn max_amount(self, w: &WeaponPreset) -> u8 {
        let mut limit = u8::MAX;
        if self.sacrifice == TradeStat::Reach {
            limit = (w.reach_ft - 0.5).floor() as u8;
        }
        if self.sacrifice == TradeStat::DrPenetration {
            limit = w.armor_pen.clamp(0, 255) as u8;
        }
        if self.improve == TradeStat::Speed {
            let speed = w.speed.min(w.jab_speed.unwrap_or(w.speed));
            limit = limit.min((speed - w.size.min_speed()).floor() as u8);
        }
        if self.improve == self.sacrifice {
            0
        } else {
            limit
        }
    }

    fn apply(self, w: &mut WeaponPreset) {
        let amount = i32::from(self.amount.min(self.max_amount(w)));
        let delta =
            |stat| amount * (i32::from(self.improve == stat) - i32::from(self.sacrifice == stat));
        w.reach_ft += delta(TradeStat::Reach) as f32;
        w.speed -= delta(TradeStat::Speed) as f32;
        if let Some(jab) = &mut w.jab_speed {
            *jab -= delta(TradeStat::Speed) as f32;
        }
        w.armor_pen += delta(TradeStat::DrPenetration);
        let damage = delta(TradeStat::Damage);
        if damage != 0 {
            let adjust = |expr: &str| map_damage_pools(expr, |pool| format!("{pool}{damage:+}"));
            w.damage_expr = adjust(&w.damage_expr);
            w.shield_damage_expr = w.shield_damage_expr.as_deref().map(adjust);
            w.jab_special_expr = w.jab_special_expr.as_deref().map(adjust);
        }
    }
}

impl WeaponMasterwork {
    pub fn critical_bonus(self) -> i32 {
        match self {
            Self::Critical3 => 3,
            Self::Critical6 => 6,
            _ => 0,
        }
    }
    pub fn apply(self, base: &WeaponPreset) -> Cow<'_, WeaponPreset> {
        if !matches!(
            self,
            Self::Reach
                | Self::Customized(_)
                | Self::Larger
                | Self::Lightweight
                | Self::DrPenetration
        ) {
            return Cow::Borrowed(base);
        }
        let mut w = base.clone();
        if self == Self::Reach {
            w.reach_ft = (w.reach_ft * 1.1 * 2.0).round() / 2.0;
        }
        if let Self::Customized(trade) = self {
            trade.apply(&mut w);
        }
        if self == Self::Larger {
            w.size = match w.size {
                WeaponSize::Small => WeaponSize::Medium,
                WeaponSize::Medium => WeaponSize::Large,
                WeaponSize::Large | WeaponSize::Huge => WeaponSize::Huge,
            };
            w.damage_expr = enlarge_damage(&w.damage_expr);
            w.shield_damage_expr = w.shield_damage_expr.as_deref().map(enlarge_damage);
            w.jab_special_expr = w.jab_special_expr.as_deref().map(enlarge_damage);
        }
        if self == Self::Lightweight {
            w.weight_lbs *= 0.75;
        }
        w.armor_pen += i32::from(self == Self::DrPenetration);
        Cow::Owned(w)
    }
}

// Apply changes to each head while keeping its catalog annotation and lower-of rule.
fn map_damage_pools(expr: &str, transform: impl Fn(&str) -> String) -> String {
    expr.split(" and ")
        .map(|head| {
            let (pool, annotation) = head.split_at(head.find('^').unwrap_or(head.len()));
            if pool.trim() == "-" || pool.is_empty() {
                return head.to_owned();
            }
            transform(pool) + annotation
        })
        .collect::<Vec<_>>()
        .join(" and ")
}

// Every three matching dice gain another die. For the remainder use the
// nearest die to one third of the combined sides, preserving penetration.
fn enlarge_damage(expr: &str) -> String {
    map_damage_pools(expr, |pool| {
        let bytes = pool.as_bytes();
        let mut result = String::new();
        let mut copied = 0;
        let mut i = 0;
        let mut remainder = [0u64; 2];
        let mut total_dice = 0;
        let mut small_die = None;
        while i < bytes.len() {
            if !matches!(bytes[i], b'd' | b'D') || !bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
            {
                i += 1;
                continue;
            }
            let mut start = i;
            while start > 0 && bytes[start - 1].is_ascii_digit() {
                start -= 1;
            }
            let count: u64 = pool[start..i].parse().unwrap_or(1);
            if count >= 3 {
                result.push_str(&pool[copied..start]);
                result.push_str(&(count + count / 3).to_string());
                copied = i;
            }
            i += 1;
            let faces = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let sides: u64 = pool[faces..i].parse().unwrap_or(0);
            total_dice += count;
            small_die = match sides {
                3 => Some((faces..i, "4")),
                4 => Some((faces..i, "6")),
                6 => Some((faces..i, "8")),
                _ => None,
            };
            let penetrating = matches!(bytes.get(i), Some(b'p' | b'P'));
            remainder[usize::from(penetrating)] += (count % 3) * sides;
        }
        result.push_str(&pool[copied..]);
        // For a lone small die, stepping up its faces is closer than adding a die.
        if total_dice == 1 {
            if let Some((range, faces)) = small_die {
                result.replace_range(range, faces);
                return result;
            }
        }
        for (p, sum) in remainder.into_iter().enumerate().filter(|(_, n)| *n > 0) {
            let faces = [2u64, 3, 4, 6, 8, 10, 12, 20]
                .into_iter()
                .filter(|sides| p == 0 || *sides >= 3)
                .min_by_key(|sides| (sides * 3).abs_diff(sum))
                .unwrap();
            result.push_str(&format!("+d{faces}{}", if p == 1 { "p" } else { "" }));
        }
        result
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShieldMasterwork {
    #[default]
    None,
    DefensePenetration,
    MetalBreakage,
    ExtraDr,
    Lightweight,
    Ornate,
}

impl ShieldMasterwork {
    pub fn apply(self, shield: &mut ShieldPreset) {
        if self == Self::MetalBreakage && shield.name.to_ascii_lowercase().contains("wooden") {
            for (threshold, bonus) in shield.breakage_thresholds.iter_mut().zip([4, 6, 8, 10]) {
                *threshold += bonus;
            }
        }
        shield.dr += i32::from(self == Self::ExtraDr);
        if self == Self::Lightweight {
            shield.weight_lbs *= 0.75;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmorMasterwork {
    #[default]
    None,
    Critical5,
    Critical10,
    Skills15,
    Skills30,
    Initiative(u8),
    Speed(u8),
    Lightweight,
    Ornate,
}

impl ArmorMasterwork {
    pub fn critical_reduction(self) -> i32 {
        match self {
            Self::Critical5 => 5,
            Self::Critical10 => 10,
            _ => 0,
        }
    }

    pub fn apply(self, armor: &mut Armor) {
        match self {
            Self::Initiative(pieces) if armor.initiative_mod > 0 => {
                armor.initiative_mod = (armor.initiative_mod - i32::from(pieces)).max(0)
            }
            Self::Speed(pieces) if armor.speed_mod > 0 => {
                armor.speed_mod = (armor.speed_mod - i32::from(pieces)).max(0)
            }
            Self::Lightweight => {
                armor.weight_lbs *= 0.75;
                armor.armor_type = match armor.armor_type {
                    ArmorType::Heavy => ArmorType::Medium,
                    ArmorType::Medium => ArmorType::Light,
                    other => other,
                };
            }
            _ => {}
        }
    }
    pub fn skill_penalty(self, penalty: i32, armor_type: ArmorType) -> i32 {
        let reduction = match self {
            Self::Skills15 => 15,
            Self::Skills30 => 30,
            _ => 0,
        };
        if matches!(armor_type, ArmorType::Medium | ArmorType::Heavy) {
            (penalty * (100 - reduction) + 50) / 100
        } else {
            penalty
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        rng::SimRng, rules::DamageExprCache, sim::test_support::resolve_basic_attack,
    };
    use crate::{character_document::CharacterDocument, data, game_logic::*};

    #[test]
    fn increased_size_preserves_catalog_expressions_and_rounding() {
        assert_eq!(enlarge_damage("6d3p"), "8d3p");
        assert_eq!(enlarge_damage("d20p"), "d20p+d6p");
        assert_eq!(enlarge_damage("d6p+3"), "d8p+3");
        assert_eq!(enlarge_damage("6d3p+3^2 and 3d4"), "8d3p+3^2 and 4d4");
        let (weapons, _, _) = data::load_catalogs().unwrap();
        for weapon in weapons.entries() {
            let larger = WeaponMasterwork::Larger.apply(weapon);
            for expr in [
                Some(&larger.damage_expr),
                larger.shield_damage_expr.as_ref(),
                larger.jab_special_expr.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                DamageExprCache::try_new(expr)
                    .unwrap_or_else(|err| panic!("{}: {expr}: {err}", weapon.name));
            }
        }
        let pole = weapons
            .entries()
            .iter()
            .find(|w| w.name == "Polehammer")
            .unwrap();
        let longer = WeaponMasterwork::Reach.apply(pole);
        assert_eq!(longer.reach_ft, (pole.reach_ft * 1.1 * 2.).round() / 2.);
        let tuned = WeaponMasterwork::Customized(WeaponTrade {
            improve: TradeStat::Speed,
            sacrifice: TradeStat::Reach,
            amount: 1,
        })
        .apply(pole);
        assert_eq!(
            (tuned.reach_ft, tuned.speed),
            (pole.reach_ft - 1., pole.speed - 1.)
        );
        assert_eq!(tuned.jab_speed, pole.jab_speed.map(|s| s - 1.));
        assert_eq!(
            WeaponMasterwork::Lightweight.apply(pole).weight_lbs,
            pole.weight_lbs * 0.75
        );
        assert_eq!(
            WeaponMasterwork::DrPenetration.apply(pole).armor_pen,
            pole.armor_pen + 1
        );
    }

    #[test]
    fn armor_and_shield_options_reach_character_and_combat_profiles() {
        let (w, a, s) = data::load_catalogs().unwrap();
        let mut p = PlayerConfig::new(
            "Knight",
            WeaponId::new(
                w.entries()
                    .iter()
                    .position(|w| w.name == "Longsword")
                    .unwrap(),
            ),
        );
        let armor = a
            .entries()
            .iter()
            .position(|a| a.armor.as_ref().is_some_and(|a| a.name == "Platemail"))
            .unwrap();
        let shield = s
            .entries()
            .iter()
            .position(|s| {
                s.shield
                    .as_ref()
                    .is_some_and(|s| s.name == "Medium wooden shield")
            })
            .unwrap();
        p.armor_id = ArmorId::new(armor);
        p.shield_id = ShieldId::new(shield);
        p.shield_material_tier = 2;
        let armor_key = a.entries()[armor].label.clone();
        let shield_key = s.entries()[shield].shield.as_ref().unwrap().name.clone();
        let talents = TalentCatalog::new(vec![]);
        let npc = NpcPresetCatalog::new(vec![]);
        let character = |p: &PlayerConfig| build_character(p, &w, &a, &s, &talents);
        let profile = |p: &PlayerConfig| build_combatant(p, &w, &a, &s, &npc, &talents);
        let normal = character(&p);
        let base = normal.equipment.armor.as_ref().unwrap();
        p.masterwork
            .armor
            .insert(armor_key.clone(), ArmorMasterwork::Lightweight);
        let lighter = character(&p);
        assert_eq!(
            lighter.equipment.armor.as_ref().unwrap().armor_type,
            ArmorType::Medium
        );
        assert_eq!(
            normal.total_gear_weight().unwrap() - lighter.total_gear_weight().unwrap(),
            base.weight_lbs * 0.25
        );
        assert!(!profile(&p).sheet.defense.armor_is_heavy);
        p.masterwork
            .armor
            .insert(armor_key.clone(), ArmorMasterwork::Speed(20));
        let armor = character(&p).equipment.armor.unwrap();
        assert_eq!(
            (armor.speed_mod, armor.initiative_mod),
            (0, base.initiative_mod)
        );
        p.masterwork
            .armor
            .insert(armor_key.clone(), ArmorMasterwork::Initiative(1));
        assert_eq!(
            character(&p).equipment.armor.unwrap().initiative_mod,
            base.initiative_mod - 1
        );
        for (option, expected) in [
            (ArmorMasterwork::Skills15, 17),
            (ArmorMasterwork::Skills30, 14),
        ] {
            p.masterwork.armor.insert(armor_key.clone(), option);
            assert_eq!(
                profile(&p).sheet.defense.armor_feat_of_agility_penalty,
                expected
            );
            assert_eq!(option.skill_penalty(10, ArmorType::Light), 10);
        }
        for (option, reduction) in [
            (ArmorMasterwork::Critical5, 5),
            (ArmorMasterwork::Critical10, 10),
        ] {
            p.masterwork.armor.insert(armor_key.clone(), option);
            assert_eq!(profile(&p).sheet.defense.covered_crit_reduction, reduction);
        }
        p.masterwork
            .shields
            .insert(shield_key.clone(), ShieldMasterwork::MetalBreakage);
        assert_eq!(
            character(&p).equipment.shield.unwrap().breakage_thresholds,
            [16, 24, 32, 40]
        );
        p.masterwork
            .shields
            .insert(shield_key.clone(), ShieldMasterwork::ExtraDr);
        assert_eq!(
            profile(&p).sheet.defense.shield_dr,
            normal.equipment.shield.as_ref().unwrap().dr + 1
        );
        p.masterwork
            .shields
            .insert(shield_key, ShieldMasterwork::Lightweight);
        assert_eq!(
            character(&p).equipment.shield.unwrap().weight_lbs,
            normal.equipment.shield.unwrap().weight_lbs * 0.75
        );
    }

    #[test]
    fn saved_items_remain_independent_across_hands_and_setups() {
        let (w, a, s) = data::load_catalogs().unwrap();
        let npc = NpcPresetCatalog::new(vec![]);
        let t = TalentCatalog::new(vec![]);
        let id = WeaponId::new(
            w.entries()
                .iter()
                .position(|w| w.name == "Longsword")
                .unwrap(),
        );
        let mut p = PlayerConfig::new("Duellist", id);
        assert!(
            serde_json::to_value(&p)
                .unwrap()
                .get("masterwork")
                .is_none()
        );
        p.offhand_weapon_id = Some(id);
        p.offensive_dualwielding = true;
        p.masterwork
            .weapons
            .insert("Longsword".into(), WeaponMasterwork::Critical6);
        p.masterwork
            .offhand
            .insert("Longsword".into(), WeaponMasterwork::Critical3);
        p.masterwork
            .weapons
            .insert("Longbow".into(), WeaponMasterwork::AttackPenetration);
        p.ranged_weapon_setup =
            Some(serde_json::from_value(serde_json::json!({"weapon":"Longbow"})).unwrap());
        let saved = CharacterDocument::capture(&p, &w, &a, &s, &npc).unwrap();
        let p = saved.restore(&w, &a, &s, &npc).unwrap();
        let profile = build_combatant(&p, &w, &a, &s, &npc, &t);
        let setups = profile.weapon_setups.unwrap();
        assert_eq!(setups.melee.sheet.offense.weapon.crit_severity_bonus, 6);
        assert_eq!(
            setups
                .melee
                .sheet
                .offense
                .offhand
                .as_ref()
                .unwrap()
                .weapon
                .crit_severity_bonus,
            3
        );
        assert!(setups.ranged.sheet.offense.weapon.attack_penetrates_early);
        assert!(!setups.melee.sheet.offense.weapon.attack_penetrates_early);
        assert_eq!(setups.drawing.sheet.offense.weapon.crit_severity_bonus, 0);
    }

    #[test]
    fn rolls_use_the_correct_die_shield_and_covered_location() {
        use crate::game_logic::roll_macros::{DefenceMode, MacroState};
        use std::sync::Arc;
        let mut actor = Combatant::default();
        let target = Combatant::default();
        let weapon = Arc::make_mut(&mut actor.sheet.offense.weapon);
        weapon.attack_penetrates_early = true;
        actor.sheet.defense.shield_penetrates_early = true;
        actor.state.shield_intact = true;
        let mut state = MacroState::default();
        let preview = state.preview(&actor, &target).unwrap();
        assert!(preview.attack.starts_with("[[1d20!p>19"));
        assert!(preview.defence.starts_with("[[1d20!p>19"));
        state.shield_available = false;
        actor.sheet.maneuvers.offensive_dualwielding_defense_penalty = true;
        assert!(
            state
                .preview(&actor, &target)
                .unwrap()
                .defence
                .starts_with("[[1d10!p+")
        );
        actor.sheet.defense.weapon_penetrates_early = true;
        assert!(
            state
                .preview(&actor, &target)
                .unwrap()
                .defence
                .starts_with("[[1d10!p>9")
        );
        state.defence_mode = DefenceMode::RangedStationary;
        assert!(
            state
                .preview(&actor, &target)
                .unwrap()
                .defence
                .starts_with("[[1d12!p+")
        );

        actor.sheet.offense.attack_bonus = 40;
        actor.state.shield_intact = false;
        let weapon = Arc::make_mut(&mut actor.sheet.offense.weapon);
        weapon.crit_min_roll = 1;
        weapon.choose_fumble = true;
        let strike = |actor: &Combatant, covered_reduction, seed| {
            let mut pair = [actor.clone(), target.clone()];
            pair[1].sheet.defense.covered_crit_reduction = covered_reduction;
            resolve_basic_attack(
                &mut pair,
                0,
                1,
                0,
                false,
                1.0,
                0.0,
                &mut SimRng::from_seed(seed),
            )
        };
        let severity =
            |actor: &Combatant, reduction| strike(actor, reduction, 7).critical.unwrap().severity;
        assert_eq!(severity(&actor, 0) - severity(&actor, 10), 10);
        Arc::make_mut(&mut actor.sheet.offense.weapon).ignore_all_dr = true;
        assert_eq!(severity(&actor, 0), severity(&actor, 10));
        let mut found = false;
        for seed in 0..256 {
            let roll = strike(&actor, 0, seed).roll;
            if let Some([kept, other]) = roll.fumble_rolls {
                assert_eq!(roll.attack_die, 1);
                assert!((1..=1000).contains(&kept) && kept <= other && other <= 1000);
                found = true;
            } else {
                assert_ne!(roll.attack_die, 1);
            }
        }
        assert!(found);
    }
}
