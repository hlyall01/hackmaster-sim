use super::*;
use crate::core::types::AbilityAdjustments;

pub fn talent_matches_race(spec: &TalentSpec, race: Option<&RaceSpec>) -> bool {
    if spec.race_ids.is_empty() && spec.race_categories.is_empty() {
        return !spec.category.eq_ignore_ascii_case("Racials");
    }
    race.is_some_and(|race| {
        spec.race_ids.contains(&race.id)
            || spec
                .race_categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&race.category))
    })
}

/// Change the sheet in one edit and return the names of the purchases it lost.
pub fn change_player_race(
    player: &mut PlayerConfig,
    races: &[RaceSpec],
    next: Option<&RaceSpec>,
    talents: &TalentCatalog,
) -> Vec<String> {
    let next_id = next.map(|race| race.id.as_str());
    if player.npc_preset.is_some()
        || (player.race_id.as_deref() == next_id && (next.is_none() || player.race_applied))
    {
        return Vec::new();
    }
    let before_stats = ability_set_from_player(player);
    let before_talents = player.talents.clone();
    let old = races
        .iter()
        .find(|r| Some(r.id.as_str()) == player.race_id.as_deref())
        .filter(|_| player.race_applied)
        .map(|r| r.ability_adjustments)
        .unwrap_or_default();
    replace_race_adjustments(player, old, next);
    let mut removed = Vec::new();
    loop {
        let stats = ability_set_from_player(player);
        let current = player.talents.clone();
        player.talents.retain(|selection| {
            let Some(spec) = find_talent(talents, &selection.id) else {
                return true;
            };
            // Force-added purchases can already fail unrelated requirements.
            // Only race eligibility and newly lost prerequisites change ownership.
            let lost_requirement = spec.requirements.iter().any(|req| match req {
                TalentRequirement::MinStat {
                    stat,
                    min_base: Some(min),
                    ..
                } => {
                    ability_values(&before_stats, *stat).0 >= *min
                        && ability_values(&stats, *stat).0 < *min
                }
                TalentRequirement::RequiresTalent { id, min_rank } => {
                    let min = min_rank.unwrap_or(1).max(1);
                    prerequisite_rank(spec, Some(selection), id, &before_talents) >= min
                        && prerequisite_rank(spec, Some(selection), id, &current) < min
                }
                _ => false,
            });
            if talent_matches_race(spec, next) && !lost_requirement {
                true
            } else {
                removed.push(spec.name.clone());
                false
            }
        });
        if player.talents.len() == current.len() {
            return removed;
        }
    }
}

/// Apply a race at character creation, to scores that do not include its modifiers.
pub fn apply_race_adjustments(player: &mut PlayerConfig, race: &RaceSpec) {
    replace_race_adjustments(player, AbilityAdjustments::default(), Some(race));
}

fn replace_race_adjustments(
    player: &mut PlayerConfig,
    old: AbilityAdjustments,
    next: Option<&RaceSpec>,
) {
    let new = next.map(|r| r.ability_adjustments).unwrap_or_default();
    replace_ability_adjustments(player, old, new);
    player.base_hp = next.map_or(DEFAULT_BASE_HP, |r| r.base_hp.max(1));
    player.knockback_step = next.map_or(DEFAULT_KNOCKBACK_STEP, knockback_step_for_race);
    player.race_id = next.map(|r| r.id.clone());
    player.race_applied = next.is_some();
}

pub(super) fn replace_ability_adjustments(
    player: &mut PlayerConfig, old: AbilityAdjustments, new: AbilityAdjustments,
) {
    let mut overflow = player.race_score_overflow.unwrap_or_default();
    // Carry only the part clipped at 1 or 25. Undoing the race then recovers
    // the original score, including edits made to the displayed value since.
    let replace = |score: &mut u8, old: i32, new: i32, overflow: &mut i32| {
        let raw = i64::from(*score) + i64::from(*overflow) - i64::from(old) + i64::from(new);
        *score = raw.clamp(1, 25) as u8;
        *overflow = (raw - i64::from(*score)).clamp(i32::MIN.into(), i32::MAX.into()) as i32;
    };
    replace(
        &mut player.strength_base,
        old.strength,
        new.strength,
        &mut overflow.strength,
    );
    replace(
        &mut player.dex_base,
        old.dexterity,
        new.dexterity,
        &mut overflow.dexterity,
    );
    replace(
        &mut player.intelligence,
        old.intelligence,
        new.intelligence,
        &mut overflow.intelligence,
    );
    replace(
        &mut player.wisdom,
        old.wisdom,
        new.wisdom,
        &mut overflow.wisdom,
    );
    replace(
        &mut player.constitution,
        old.constitution,
        new.constitution,
        &mut overflow.constitution,
    );
    replace(&mut player.looks, old.looks, new.looks, &mut overflow.looks);
    replace(
        &mut player.charisma,
        old.charisma,
        new.charisma,
        &mut overflow.charisma,
    );
    player.race_score_overflow = (overflow != AbilityAdjustments::default()).then_some(overflow);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data;

    fn race<'a>(races: &'a [RaceSpec], id: &str) -> &'a RaceSpec {
        races.iter().find(|r| r.id == id).unwrap()
    }

    fn learn(player: &mut PlayerConfig, ids: &[&str]) {
        player.talents.extend(ids.iter().map(|id| TalentSelection {
            ignore_level_requirement: false,
            id: (*id).into(),
            weapon: None,
            rank: 1,
        }));
    }

    #[test]
    fn shared_and_force_added_talents_survive_but_lost_requirements_cascade() {
        let races = data::load_races("data/sim/races.json").unwrap();
        let talents = data::load_talents(data::TALENTS_PATH).unwrap();
        let mut p = PlayerConfig::new("Test", WeaponId::new(0));
        p.strength_base = 12;
        change_player_race(&mut p, &races, Some(race(&races, "armeroci")), &talents);
        learn(
            &mut p,
            &[
                "great_cleave",
                "natural_protection",
                "cleave",
                "adaptation",
                "warrior_woad",
                "dodge",
                "heavy_armor_optimization",
            ],
        );
        change_player_race(&mut p, &races, Some(race(&races, "arborite")), &talents);
        assert_eq!(
            (p.strength_base, p.dex_base, p.base_hp, p.knockback_step),
            (10, 14, 5, 10)
        );
        // The previous sheet already waived Artistry for Woad and STR 15 for heavy armor.
        assert_eq!(
            p.talents.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["warrior_woad", "dodge", "heavy_armor_optimization"]
        );
        change_player_race(&mut p, &races, None, &talents);
        assert_eq!(
            (p.strength_base, p.dex_base, p.base_hp, p.knockback_step),
            (12, 10, 10, DEFAULT_KNOCKBACK_STEP)
        );
        assert_eq!(p.talents.len(), 2);
    }

    #[test]
    fn related_races_keep_their_shared_purchases() {
        let races = data::load_races("data/sim/races.json").unwrap();
        let talents = data::load_talents(data::TALENTS_PATH).unwrap();
        for (old, new, shared, exclusive) in [
            ("midlander", "ithican", "adaptation", "remarkability"),
            ("vorova_female", "vorova_male", "bloodline", "lithe"),
        ] {
            let mut p = PlayerConfig::new("Test", WeaponId::new(0));
            change_player_race(&mut p, &races, Some(race(&races, old)), &talents);
            learn(&mut p, &[shared, exclusive]);
            p.talents[0].rank = 2;
            change_player_race(&mut p, &races, Some(race(&races, new)), &talents);
            assert_eq!(p.talents.len(), 1);
            assert_eq!((p.talents[0].id.as_str(), p.talents[0].rank), (shared, 2));
        }
    }

    #[test]
    fn bounded_scores_round_trip_across_saves_and_repeated_selection() {
        let races = data::load_races("data/sim/races.json").unwrap();
        let talents = TalentCatalog::new(vec![]);
        let arborite = Some(race(&races, "arborite"));
        let mut p = PlayerConfig::new("Test", WeaponId::new(0));
        p.dex_base = 24;
        p.dex_pct = 87;
        p.constitution = 2;
        p.race_id = Some("armeroci".into()); // Old selection whose modifiers were never applied.
        change_player_race(&mut p, &races, arborite, &talents);
        assert_eq!((p.dex_base, p.constitution), (25, 1));
        change_player_race(&mut p, &races, arborite, &talents);
        p = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
        p.charisma += 1;
        change_player_race(&mut p, &races, None, &talents);
        assert_eq!(
            (p.dex_base, p.dex_pct, p.constitution, p.charisma),
            (24, 87, 2, 11)
        );
        assert_eq!(p.race_score_overflow, None);
        assert!(!p.race_applied);
    }
}
