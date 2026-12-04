use super::{maybe_apply_trauma, resolve_counter_attack, weapon_trauma};
use crate::core::rules::DamageExprCache;
use crate::core::sim::test_support::resolve_basic_attack;
use crate::core::sim::{AssassinationEffect, BleedOut, Combatant, SimConfig, SimState, WeaponSlot};
use crate::core::types::TalentSelection;
use crate::{data, game_logic};
use rand::{SeedableRng, rngs::StdRng};
use std::sync::Arc;

fn victim() -> Combatant {
    let mut target = Combatant::default();
    target.sheet.vitals.threshold_of_pain = 14;
    target.sheet.vitals.max_hp = 100;
    // A one-sided save and CON 1 deterministically fail without forcing a natural 20.
    target.sheet.vitals.constitution = 1;
    target.sheet.vitals.trauma_die_sides = 1;
    target.sheet.vitals.trauma_die_penetrating = false;
    target.sheet.defense.defense_mod = -1000;
    target.sheet.defense.ranged_defense_mod = -1000;
    target.sheet.defense.armor_dr = 0;
    target.sheet.defense.natural_dr = 0;
    target.reset_state();
    target
}

#[test]
fn all_positive_wounds_check_at_top_and_zero_damage_never_checks() {
    let mut targets = [victim()];
    let mut rng = StdRng::seed_from_u64(5);
    assert_eq!(maybe_apply_trauma(&mut targets, 0, 13, &mut rng), None);
    assert_eq!(maybe_apply_trauma(&mut targets, 0, 14, &mut rng), Some(5));
    targets[0].sheet.vitals.threshold_of_pain = 0;
    assert_eq!(maybe_apply_trauma(&mut targets, 0, 0, &mut rng), None);
}

#[test]
fn assassination_margins_use_adjusted_top_and_require_a_failed_save() {
    let mut rng = StdRng::seed_from_u64(7);
    for damage in [9, 10, 14, 15, 19, 20, 24, 25, 26] {
        for save_succeeds in [false, true] {
            let mut target = victim();
            if save_succeeds {
                target.sheet.vitals.constitution = 2;
            }
            target.state.hp -= damage;
            let (trauma, effect) = weapon_trauma(&mut target, damage, 4, false, &mut rng);
            assert_eq!(trauma.is_some(), damage >= 10 && !save_succeeds);
            assert_eq!(target.sheet.vitals.threshold_of_pain, 14);
            match (damage, save_succeeds) {
                (_, true) | (..=14, _) => assert_eq!(effect, None),
                (15..=19, _) => {
                    assert_eq!(effect, Some(AssassinationEffect::Silenced(5)));
                    assert!(!target.can_speak());
                }
                (20..=24, _) => {
                    let Some(AssassinationEffect::Unconscious(seconds)) = effect else {
                        panic!("expected unconsciousness")
                    };
                    assert!(seconds >= 60 && seconds % 60 == 0);
                    assert_eq!(target.state.assassination.unconscious_seconds, seconds);
                    assert_eq!(target.state.trauma_remaining_seconds, seconds);
                }
                _ => {
                    assert_eq!(effect, Some(AssassinationEffect::BleedingOut));
                    assert_eq!(
                        target.state.assassination.bleed_out,
                        BleedOut::Bleeding {
                            seconds_until_check: 10
                        }
                    );
                    assert_eq!(target.state.hp, 0);
                }
            }
        }
    }
}

fn rogue(level: u8, weapon_name: &str) -> Combatant {
    let (weapons, armor, shields) = data::load_catalogs().unwrap();
    let talents = data::load_talents(data::TALENTS_PATH).unwrap();
    let index = weapons
        .entries()
        .iter()
        .position(|w| w.name == weapon_name)
        .unwrap();
    let id = weapons.id_from_index(index).unwrap();
    let mut p = game_logic::PlayerConfig::new("Rogue", id);
    p.level = level;
    p.dex_base = 14;
    p.intelligence = 12;
    p.proficiencies.push("Dagger".into());
    p.talents.push(TalentSelection {
        ignore_level_requirement: false,
        id: "assassination".into(),
        rank: 1,
        weapon: None,
    });
    let mut actor = game_logic::build_combatant(
        &p,
        &weapons,
        &armor,
        &shields,
        &game_logic::NpcPresetCatalog::new(vec![]),
        &talents,
    );
    actor.sheet.offense.attack_bonus = 100;
    actor.sheet.offense.strength_damage = 0;
    let weapon = Arc::make_mut(&mut actor.sheet.offense.weapon);
    weapon.crit_min_roll = 21;
    weapon.damage_expr = "15".into();
    weapon.damage_expr_cache = DamageExprCache::new("15");
    actor
}

#[test]
fn assassination_resolves_from_the_catalog_and_uses_actual_attack_range_and_anatomy() {
    assert_eq!(rogue(5, "Dagger").assassination_reduction, 0);
    assert_eq!(rogue(6, "Dagger").assassination_reduction, 3);
    let attacker = rogue(7, "Dagger");
    let thrower = rogue(7, "Javelin");
    assert_eq!(attacker.assassination_reduction, 4);
    for (ranged, feet, biped, applies) in [
        (false, 25.0, true, true),
        (true, 20.0, true, true),
        (true, 20.01, true, false),
        (false, 1.0, false, false),
    ] {
        let mut target = victim();
        target.nearhuman_biped = biped;
        target.sheet.defense.is_medium_sized = false;
        let mut actors = [
            if ranged {
                thrower.clone()
            } else {
                attacker.clone()
            },
            target,
        ];
        let event = resolve_basic_attack(
            &mut actors,
            0,
            1,
            0,
            ranged,
            feet,
            1.0,
            &mut StdRng::seed_from_u64(9),
        );
        assert!(event.hit);
        assert_eq!(event.damage, 15);
        assert_eq!(
            event.assassination.is_some(),
            applies,
            "ranged={ranged}, feet={feet}, biped={biped}"
        );
    }
    let mut armored = victim();
    armored.sheet.defense.armor_dr = 6;
    let mut actors = [attacker.clone(), armored];
    let event = resolve_basic_attack(
        &mut actors,
        0,
        1,
        0,
        false,
        1.0,
        1.0,
        &mut StdRng::seed_from_u64(9),
    );
    assert_eq!(event.damage, 9);
    assert!(!event.trauma_applied);
    assert_eq!(event.assassination, None);

    let mut actors = [attacker, victim()];
    let counter = resolve_counter_attack(
        &mut actors,
        0,
        1,
        1.0,
        WeaponSlot::Primary,
        true,
        false,
        false,
        false,
        false,
        1,
        &mut StdRng::seed_from_u64(9),
    );
    assert_eq!(
        counter.assassination,
        Some(AssassinationEffect::Silenced(5))
    );
}

#[test]
fn bleeding_critical_failure_costs_two_hp_and_success_by_ten_stabilizes() {
    let mut actor = victim();
    let mut one = rand::rngs::mock::StepRng::new(0, 0);
    actor.sheet.vitals.constitution = 3;
    actor.apply_assassination(15, 5, &mut one);
    for _ in 0..10 {
        actor.tick_assassination(&mut one);
    }
    assert_eq!(actor.state.hp, -2);
    assert_eq!(actor.state.assassination.bleed_out, BleedOut::Dead);

    let mut actor = victim();
    actor.sheet.vitals.constitution = 50;
    let mut rng = StdRng::seed_from_u64(42);
    actor.apply_assassination(15, 5, &mut rng);
    for _ in 0..10 {
        actor.tick_assassination(&mut rng);
    }
    assert_eq!(actor.state.assassination.bleed_out, BleedOut::Stable);
    for _ in 0..20 {
        actor.tick_assassination(&mut rng);
    }
    assert_eq!(actor.state.hp, 0);
}

#[test]
fn silence_expires_and_bleed_checks_continue_after_combat_and_reset() {
    let mut actor = victim();
    let mut rng = StdRng::seed_from_u64(4);
    actor.apply_assassination(5, 3, &mut rng);
    for _ in 0..2 {
        actor.tick_assassination(&mut rng);
    }
    assert!(!actor.can_speak());
    actor.tick_assassination(&mut rng);
    assert!(actor.can_speak());
    actor.magic.loadout.silenced = true;
    assert!(!actor.can_speak());

    actor.apply_assassination(15, 5, &mut rng);
    for _ in 0..9 {
        actor.tick_assassination(&mut rng);
    }
    assert_eq!(actor.state.hp, 0);
    assert_eq!(
        actor.state.assassination.bleed_out,
        BleedOut::Bleeding {
            seconds_until_check: 1
        }
    );
    let mut sim = SimState::with_rng(
        SimConfig::new(5.0, 0.0),
        crate::core::rng::SimRng::from_seed(3),
    );
    sim.combatants = vec![actor];
    sim.done = true;
    for _ in 0..100 {
        sim.advance_postcombat_bleeding();
        if !matches!(
            sim.combatants[0].state.assassination.bleed_out,
            BleedOut::Bleeding { .. }
        ) {
            break;
        }
    }
    assert!(matches!(
        sim.combatants[0].state.assassination.bleed_out,
        BleedOut::Stable | BleedOut::Dead
    ));
    assert_eq!(sim.elapsed_seconds, 0);
    sim.combatants[0].reset_state();
    assert_eq!(
        sim.combatants[0].state.assassination.bleed_out,
        BleedOut::None
    );
    assert_eq!(sim.combatants[0].state.hp, 100);
}
