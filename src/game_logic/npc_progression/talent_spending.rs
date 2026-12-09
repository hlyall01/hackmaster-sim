use super::{AbilityQuality, NpcMode};
use crate::game_logic::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpendingHistory {
    level: u8,
    purchases: Vec<Purchase>,
    qualities: Option<(AbilityQuality, AbilityQuality)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Purchase {
    level: u8,
    id: String,
    weapon: Option<String>,
    rank: u8,
}

impl SpendingHistory {
    pub(super) fn is_empty(&self) -> bool {
        self.level == 0 && self.purchases.is_empty()
    }

    pub(super) fn trim_to_level(&mut self, level: u8, talents: &mut Vec<TalentSelection>) {
        self.level = self.level.min(level);
        while self.purchases.last().is_some_and(|p| p.level > level) {
            let p = self.purchases.pop().unwrap();
            if let Some(i) = talents
                .iter()
                .position(|t| matches_purchase(t, &p.id, p.weapon.as_deref()) && t.rank >= p.rank)
            {
                if talents[i].rank == 1 {
                    talents.remove(i);
                } else {
                    talents[i].rank -= 1;
                }
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcTalentRules {
    bp_grants: Vec<Grant>,
    profiles: Vec<Profile>,
    priority: Vec<Stage>,
    groups: BTreeMap<String, Vec<Rule>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    from_level: u8,
    common: u32,
    normal: u32,
    elite: u32,
    heroic: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    group: String,
    #[serde(default)]
    first_match: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    name: String,
    #[serde(flatten)]
    conditions: Conditions,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    talent: String,
    #[serde(default)]
    profiles: Vec<String>,
    rank: Option<u8>,
    improves: Option<Benefit>,
    #[serde(flatten)]
    conditions: Conditions,
}

#[derive(Deserialize)]
struct Conditions {
    #[serde(default)]
    min: BTreeMap<Fact, i32>,
    #[serde(default)]
    max: BTreeMap<Fact, i32>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Fact {
    Level,
    Strength,
    Dexterity,
    Intelligence,
    Wisdom,
    Constitution,
    Looks,
    Charisma,
    Ranged,
    DoubleWeapon,
    OffensiveDualWield,
    Shield,
    LightArmor,
    MediumArmor,
    HeavyArmor,
    ArmorDr,
    PowerAttackWeapon,
    PowerAttackDamage,
    PowerAttackAccuracyLost,
    StatAttackBonus,
    PowerAttackSelected,
    ArmorSpeedPenalty,
    ArmorInitiativePenalty,
    CalledShotsPlanned,
    DefensivePenalty,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Benefit {
    WeaponSpeed,
    InitiativeDie,
    TraumaThreshold,
}

impl Conditions {
    fn matches(&self, facts: &BTreeMap<Fact, i32>) -> bool {
        self.min.iter().all(|(key, min)| facts[key] >= *min)
            && self.max.iter().all(|(key, max)| facts[key] <= *max)
    }
}

struct Catalogs<'a> {
    weapons: &'a WeaponCatalog,
    armor: &'a ArmorCatalog,
    shields: &'a ShieldCatalog,
    talents: &'a TalentCatalog,
    race: Option<&'a RaceSpec>,
}

impl Catalogs<'_> {
    fn combat(&self, p: &PlayerConfig) -> ResolvedPlayerStats {
        build_combatant_profile(
            p,
            self.weapons,
            self.armor,
            self.shields,
            &NpcPresetCatalog::new(vec![]),
            self.talents,
        )
    }

    fn facts(&self, p: &PlayerConfig) -> (BTreeMap<Fact, i32>, &WeaponPreset) {
        use Fact::*;
        let modifiers = resolve_talent_modifiers(p, self.talents, self.weapons);
        let weapon = weapon_for_player_with_modifiers(p, self.weapons, &modifiers);
        let ch = build_character_with_modifiers(
            p,
            self.weapons,
            self.armor,
            self.shields,
            self.talents,
            &modifiers,
        );
        let armor = ch.equipment.armor.as_ref();
        let armor_type = armor.map_or(ArmorType::None, |a| a.armor_type);
        let mut called_shots = p.called_shot;
        let mut defensive_penalty = if p.fight_defensively {
            normalize_fight_defensively_penalty(p.fight_defensively_penalty)
        } else {
            0
        };
        if p.tactical_policy.enabled {
            use crate::core::tactics::TacticalAction;
            for rule in p.tactical_policy.rules.iter().filter(|rule| {
                rule.enabled
                    && rule.decision == rule.action.decision_point()
                    && rule.conditions.len() <= crate::core::tactics::MAX_TACTICAL_CONDITIONS
            }) {
                match rule.action {
                    TacticalAction::CalledShot => called_shots = true,
                    TacticalAction::FightDefensively { penalty } => {
                        defensive_penalty =
                            defensive_penalty.max(normalize_fight_defensively_penalty(penalty));
                    }
                    _ => {}
                }
            }
        }
        let facts = BTreeMap::from([
            (Level, p.level.into()),
            (Strength, p.strength_base.into()),
            (Dexterity, p.dex_base.into()),
            (Intelligence, p.intelligence.into()),
            (Wisdom, p.wisdom.into()),
            (Constitution, p.constitution.into()),
            (Looks, p.looks.into()),
            (Charisma, p.charisma.into()),
            (Ranged, i32::from(is_ranged_weapon(weapon))),
            (DoubleWeapon, i32::from(weapon.group == WeaponGroup::Double)),
            (
                OffensiveDualWield,
                i32::from(
                    offensive_dualwielding_active(p, weapon)
                        && p.offhand_weapon_id
                            .and_then(|id| self.weapons.get(id))
                            .is_some_and(|w| w.handedness == WeaponHandedness::OneHanded),
                ),
            ),
            (Shield, i32::from(ch.equipment.shield.is_some())),
            (LightArmor, i32::from(armor_type == ArmorType::Light)),
            (MediumArmor, i32::from(armor_type == ArmorType::Medium)),
            (HeavyArmor, i32::from(armor_type == ArmorType::Heavy)),
            (
                ArmorDr,
                armor.map_or(0, |a| a.damage_reduction + modifiers.armor_dr_bonus_armored),
            ),
            (
                PowerAttackWeapon,
                i32::from(power_attack_weapon_eligible(weapon)),
            ),
            (
                PowerAttackDamage,
                strength_damage_for_weapon(weapon, ch.ability_mods.strength.damage),
            ),
            (PowerAttackAccuracyLost, positive_int_dex_attack_bonus(&ch)),
            (
                StatAttackBonus,
                ch.ability_mods.intelligence.attack + ch.ability_mods.dexterity.attack,
            ),
            (PowerAttackSelected, i32::from(p.power_attack)),
            (CalledShotsPlanned, i32::from(called_shots)),
            (DefensivePenalty, defensive_penalty),
            (ArmorSpeedPenalty, armor.map_or(0, |a| a.speed_mod)),
            (
                ArmorInitiativePenalty,
                armor.map_or(0, |a| a.initiative_mod),
            ),
        ]);
        (facts, weapon)
    }
}

impl NpcTalentRules {
    pub(crate) fn parse(json: &str, talents: &TalentCatalog) -> Result<Self, String> {
        let rules: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if rules.bp_grants.first().map(|g| g.from_level) != Some(1)
            || rules
                .bp_grants
                .windows(2)
                .any(|w| w[0].from_level >= w[1].from_level)
        {
            return Err("BP grants must start at level 1 and increase in level order".into());
        }
        for stage in &rules.priority {
            if !rules.groups.contains_key(&stage.group) {
                return Err(format!("Unknown priority group '{}'", stage.group));
            }
        }
        for rule in rules.groups.values().flatten() {
            let spec = find_talent(talents, &rule.talent)
                .ok_or_else(|| format!("Unknown talent '{}'", rule.talent))?;
            if bp_price(spec).is_none() || rule.rank == Some(0) {
                return Err(format!("Invalid BP purchase '{}'", rule.talent));
            }
            for profile in &rule.profiles {
                if !rules.profiles.iter().any(|p| p.name == *profile) {
                    return Err(format!("Unknown profile '{profile}'"));
                }
            }
        }
        Ok(rules)
    }

    fn budget(&self, level: u8, qualities: (AbilityQuality, AbilityQuality)) -> u64 {
        (1..=level)
            .map(|l| {
                let g = self
                    .bp_grants
                    .iter()
                    .rev()
                    .find(|g| g.from_level <= l)
                    .unwrap();
                u64::from(match if l == 1 { qualities.0 } else { qualities.1 } {
                    AbilityQuality::Common => g.common,
                    AbilityQuality::Normal => g.normal,
                    AbilityQuality::Elite => g.elite,
                    AbilityQuality::Heroic => g.heroic,
                })
            })
            .sum()
    }

    fn next_purchase<'a>(
        &self,
        p: &PlayerConfig,
        catalogs: &Catalogs<'a>,
    ) -> Option<(&'a TalentSpec, TalentSelection)> {
        let (facts, weapon) = catalogs.facts(p);
        let profile = self
            .profiles
            .iter()
            .find(|r| r.conditions.matches(&facts))
            .map(|r| r.name.as_str());
        let stats = ability_set_from_player(p);
        let context = TalentContext {
            level: p.level,
            stats: &stats,
            talents: &p.talents,
            proficiencies: &p.proficiencies,
            weapon_catalog: Some(catalogs.weapons),
            age_years: p.racial_talents.age_years,
            average_artistry_painting: p.racial_talents.average_artistry_painting,
        };
        let baseline = std::cell::OnceCell::new();
        for stage in &self.priority {
            for rule in &self.groups[&stage.group] {
                if !rule.conditions.matches(&facts)
                    || !(rule.profiles.is_empty()
                        || rule.profiles.iter().any(|s| Some(s.as_str()) == profile))
                {
                    continue;
                }
                let spec = find_talent(catalogs.talents, &rule.talent)?;
                if !talent_matches_race(spec, catalogs.race) {
                    continue;
                }
                let target = if talent_requires_weapon_group(spec) {
                    Some(weapon_group_label(weapon.group).to_owned())
                } else if talent_requires_weapon(spec) {
                    Some(weapon.name.clone())
                } else {
                    None
                };
                let rank = p
                    .talents
                    .iter()
                    .find(|t| matches_purchase(t, &spec.id, target.as_deref()))
                    .map_or(0, |t| t.rank.max(1));
                let selection = TalentSelection {
                    id: spec.id.clone(),
                    rank: rank.saturating_add(1),
                    weapon: target,
                    ignore_level_requirement: false,
                };
                if !evaluate_selection_requirements(spec, Some(&selection), &context).is_empty() {
                    continue;
                }
                if rank >= rule.rank.unwrap_or(1).min(spec.max_rank) {
                    if stage.first_match {
                        break;
                    }
                    continue;
                }
                if let Some(benefit) = rule.improves {
                    let before = baseline.get_or_init(|| catalogs.combat(p));
                    let mut preview = p.clone();
                    set_rank(&mut preview.talents, selection.clone());
                    let after = catalogs.combat(&preview);
                    let improved = match benefit {
                        Benefit::WeaponSpeed => {
                            after.combatant.sheet.offense.weapon.speed
                                < before.combatant.sheet.offense.weapon.speed
                        }
                        Benefit::TraumaThreshold => {
                            after.combatant.sheet.vitals.threshold_of_pain
                                > before.combatant.sheet.vitals.threshold_of_pain
                        }
                        Benefit::InitiativeDie => {
                            after.summary.derived.initiative_die
                                != before.summary.derived.initiative_die
                        }
                    };
                    if !improved {
                        continue;
                    }
                }
                return Some((spec, selection));
            }
        }
        None
    }

    pub fn spend(
        &self,
        player: &mut PlayerConfig,
        weapons: &WeaponCatalog,
        armor: &ArmorCatalog,
        shields: &ShieldCatalog,
        races: &[RaceSpec],
        talents: &TalentCatalog,
    ) -> Result<String, String> {
        let mode = player
            .npc_mode
            .as_ref()
            .ok_or("Enable NPC Mode to spend talent points")?;
        if weapons.is_empty() {
            return Err("Weapon catalog is empty".into());
        }
        let target = player.level;
        let qualities = mode.bp_qualities();
        let mut history = mode.spending.clone();
        let mut selections = player.talents.clone();
        if history.qualities != Some(qualities) {
            history.trim_to_level(0, &mut selections);
            history.qualities = Some(qualities);
        }
        history.trim_to_level(target, &mut selections);
        let mut paid: u64 = selections
            .iter()
            .filter_map(|t| {
                let price = bp_price(find_talent(talents, &t.id)?)?;
                Some(u64::from(price) * u64::from(t.rank.max(1)))
            })
            .sum();
        let catalogs = Catalogs {
            weapons,
            armor,
            shields,
            talents,
            race: races
                .iter()
                .find(|r| Some(&r.id) == player.race_id.as_ref()),
        };
        let mut bought: Vec<(&TalentSpec, Option<String>, u8)> = Vec::new();
        let mut saving_for = None;
        // Use the starting loadout throughout the simulated advancement. Respect edits
        // to the actual sheet at the target level, including fractional ability scores.
        let mut template = if player
            .ranged_weapon_setup
            .as_ref()
            .is_some_and(|s| s.start_with == sim::WeaponSetup::Ranged)
        {
            player_for_ranged_setup(player, weapons, shields)?
        } else {
            player.clone()
        };
        template.ranged_weapon_setup = None;
        for level in history.level.saturating_add(1).min(target)..=target {
            let mut sheet = template.clone();
            if level != target {
                sheet.level = level;
                sheet.apply_npc_progression(races);
            }
            sheet.talents = selections;
            let budget = self.budget(level, qualities);
            saving_for = None;
            while let Some((spec, selection)) = self.next_purchase(&sheet, &catalogs) {
                let price = u64::from(spec.cost_bp.expect("validated purchase"));
                if paid + price > budget {
                    saving_for = Some(format!(
                        "{} needs {} more BP",
                        spec.name,
                        paid + price - budget
                    ));
                    break;
                }
                paid += price;
                history.purchases.push(Purchase {
                    level,
                    id: selection.id.clone(),
                    rank: selection.rank,
                    weapon: selection.weapon.clone(),
                });
                if let Some((_, _, count)) = bought
                    .iter_mut()
                    .find(|(old, target, _)| old.id == spec.id && *target == selection.weapon)
                {
                    *count += 1;
                } else {
                    bought.push((spec, selection.weapon.clone(), 1));
                }
                set_rank(&mut sheet.talents, selection);
            }
            selections = sheet.talents;
        }
        history.level = target;
        player.npc_mode.as_mut().unwrap().spending = history;
        player.talents = selections;
        let budget = self.budget(target, qualities);
        let mut result = format!("{} of {budget} BP banked.", budget.saturating_sub(paid));
        if paid > budget {
            result.push_str(&format!(
                " Existing selections exceed this budget by {} BP.",
                paid - budget
            ));
        }
        if !bought.is_empty() {
            let items: Vec<_> = bought
                .into_iter()
                .map(|(spec, target, count)| {
                    let weapon = target.map(|w| format!(" · {w}")).unwrap_or_default();
                    let ranks = if count > 1 {
                        format!(" ×{count}")
                    } else {
                        String::new()
                    };
                    let cost =
                        u64::from(spec.cost_bp.expect("validated purchase")) * u64::from(count);
                    format!("{}{weapon}{ranks} ({cost} BP)", spec.name)
                })
                .collect();
            result.push_str(&format!(" Bought {}.", items.join(", ")));
        }
        if let Some(next) = saving_for {
            result.push_str(&format!(" {next}."));
        }
        Ok(result)
    }
}

impl NpcMode {
    fn bp_qualities(&self) -> (AbilityQuality, AbilityQuality) {
        (
            self.starting.quality,
            self.separate_progression
                .as_ref()
                .unwrap_or(&self.starting)
                .quality,
        )
    }
}

fn bp_price(spec: &TalentSpec) -> Option<u32> {
    spec.cost_bp
        .filter(|&cost| cost > 0 && !is_weapon_style_category(&spec.category))
}

fn matches_purchase(talent: &TalentSelection, id: &str, weapon: Option<&str>) -> bool {
    talent.id == id
        && match (talent.weapon.as_deref(), weapon) {
            (Some(existing), Some(target)) => existing.eq_ignore_ascii_case(target),
            (None, None) => true,
            _ => false,
        }
}

fn set_rank(talents: &mut Vec<TalentSelection>, selection: TalentSelection) {
    if let Some(existing) = talents
        .iter_mut()
        .find(|t| matches_purchase(t, &selection.id, selection.weapon.as_deref()))
    {
        existing.rank = selection.rank;
    } else {
        talents.push(selection);
    }
}

#[cfg(test)]
#[path = "talent_spending_tests.rs"]
mod tests;
