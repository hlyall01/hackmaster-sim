use super::combat::{AttackMode, resolve_attack, resolve_style_strike};
use super::*;
use crate::core::rules::DamageExprCache;
use crate::core::types::TalentSelection;
use crate::{data, game_logic as logic};
use rand::{SeedableRng, rngs::StdRng};
use std::sync::Arc;

fn fixture(
    style: &str,
    primary: &str,
    secondary: Option<&str>,
    configure: impl FnOnce(&mut logic::PlayerConfig),
) -> Combatant {
    let weapons = data::load_weapon_catalog("data/sim/weapons.json").unwrap();
    let armor = data::load_armor_catalog("data/sim/armor.json").unwrap();
    let shields = data::load_shield_catalog("data/sim/weapons.json").unwrap();
    let talents = data::load_talents(data::TALENTS_PATH).unwrap();
    let weapon_id = |name: &str| {
        weapons
            .id_from_index(
                weapons
                    .entries()
                    .iter()
                    .position(|w| w.name == name)
                    .unwrap(),
            )
            .unwrap()
    };
    let mut player = logic::PlayerConfig::new("Style test", weapon_id(primary));
    player.weapon_id = weapon_id(primary);
    player.offhand_weapon_id = secondary.map(weapon_id);
    player.proficiencies = std::iter::once(primary)
        .chain(secondary)
        .map(str::to_string)
        .collect();
    player.talents.push(TalentSelection {
        ignore_level_requirement: false,
        id: style.into(),
        rank: 1,
        weapon: None,
    });
    player.default_weapon_style_ids = Some(vec![style.into()]);
    configure(&mut player);
    logic::build_combatant(
        &player,
        &weapons,
        &armor,
        &shields,
        &logic::NpcPresetCatalog::new(vec![]),
        &talents,
    )
}

fn target() -> Combatant {
    let mut actor = Combatant::default();
    actor.sheet.vitals.max_hp = 1000;
    actor.sheet.vitals.threshold_of_pain = 1000;
    actor.sheet.defense.defense_mod = 0;
    actor.sheet.defense.knockback_step = 10000;
    actor.sheet.defense.shield_name = None;
    actor.reset_state();
    actor
}

#[test]
fn quiet_river_shield_hits_halve_damage_and_bypass_shield_armor_and_natural_dr() {
    let attacker = fixture("quiet_river", "Fist", None, |p| {
        p.strength_base = 16;
        p.mastery_mut(crate::character::WeaponGroup::Unarmed).damage = 4;
    });
    assert_eq!(attacker.sheet.offense.weapon.shield_damage_expr.as_deref(), Some("max(1,d4p-2)"));
    for counter in [false, true] {
        for ignore_dr in [false, true] {
            let mut checked = 0;
            for seed in 0..200 {
                let mut striker = attacker.clone();
                Arc::make_mut(&mut striker.sheet.offense.weapon).ignore_all_dr = ignore_dr;
                let mut defender = target();
                defender.sheet.defense.shield_name = Some("Test shield".into());
                defender.sheet.defense.shield_defense_bonus = 3;
                defender.sheet.defense.shield_dr = 100;
                defender.sheet.defense.armor_dr = 50;
                defender.sheet.defense.natural_dr = 30;
                defender.reset_state();
                let mut actors = vec![striker, defender];
                let mut rng = StdRng::seed_from_u64(seed);
                let (damage, shield_damage, roll) = if counter {
                    let outcome = resolve_style_strike(&mut actors, 0, 1,
                        WeaponSlot::Primary, 1.0, 0.0, &mut rng).unwrap();
                    (outcome.damage, outcome.shield_damage_breakdown, outcome.roll)
                } else {
                    let outcome = resolve_attack(&mut actors, 0, 1, 0, false, 1.0,
                        AttackMode::Normal, WeaponSlot::Primary, 0.0, None, &mut rng);
                    (outcome.damage, outcome.shield_damage_breakdown, outcome.roll)
                };
                let Some(shield) = shield_damage else { continue; };
                assert_eq!(roll.shield_defense_bonus, 7, "Shield still contributes to defense");
                assert_eq!(shield.raw_damage,
                    ((shield.rolled_damage + shield.strength_damage) / 2).max(0));
                assert!(shield.raw_damage > 0, "Normal modifiers apply to the shield pool");
                if ignore_dr {
                    assert_eq!(shield.shield_dr, 0);
                    assert_eq!(shield.armor_dr, 0);
                    assert_eq!(shield.effective_armor_dr, 0);
                    assert_eq!(damage, shield.raw_damage);
                    assert_eq!(actors[1].state.hp, 1000 - damage);
                } else {
                    assert_eq!(shield.shield_dr, 100);
                    assert_eq!(shield.effective_armor_dr, 50);
                    assert_eq!(damage, 0);
                }
                checked += 1;
            }
            assert!(checked >= 10, "Exercise shield hits on attacks and counters");
        }
    }
}

#[test]
fn quiet_river_fist_minimums_apply_before_modifiers_and_style_halving() {
    let mut attacker = fixture("quiet_river", "Fist", None, |_| {});
    attacker.sheet.offense.attack_bonus = 100;
    attacker.sheet.offense.strength_damage = 4;
    let mut actors = vec![attacker.clone(), target()];
    let event = resolve_attack(&mut actors, 0, 1, 0, false, 1.0, AttackMode::Normal,
        WeaponSlot::Primary, 0.0, None, &mut rand::rngs::mock::StepRng::new(0, 0));
    let hit = event.damage_breakdown.unwrap();
    assert_eq!(hit.rolled_damage, 2, "Each 1d4p-2 roll contributes at least one");
    assert_eq!(event.damage, 3, "Add +4, then halve (2+4)/2");

    attacker.sheet.offense.attack_bonus = 0;
    let mut defender = target();
    defender.sheet.defense.shield_name = Some("Shield".into());
    defender.sheet.defense.shield_dr = 100;
    defender.reset_state();
    let mut actors = vec![attacker, defender];
    let event = resolve_attack(&mut actors, 0, 1, 0, false, 1.0, AttackMode::Normal,
        WeaponSlot::Primary, 0.0, None, &mut rand::rngs::mock::StepRng::new(0, 0));
    let hit = event.shield_damage_breakdown.unwrap();
    assert_eq!(hit.rolled_damage, 1);
    assert_eq!(event.damage, 2, "Shield pool is floor((1+4)/2), ignoring DR");
}

#[test]
fn quiet_river_near_perfect_defense_punches_keep_damage_and_dr_rules() {
    for superior in [false, true] {
        let mut quiet = fixture("quiet_river", "Fist", None, |p| {
            p.strength_base = 16;
            p.mastery_mut(crate::character::WeaponGroup::Unarmed).damage = 4;
        });
        quiet.sheet.defense.defense_mod = 100;
        if superior {
            quiet.sheet.modifiers.add_i32(StatIdI32::FlagSuperiorDefense, ModifierOpI32::Set(1));
        }
        let mut direct_hits = 0;
        let mut shield_hits = 0;
        for seed in 0..2000 {
            let mut opponent = target();
            opponent.sheet.defense.shield_name = Some("Test shield".into());
            opponent.sheet.defense.shield_dr = 100;
            opponent.sheet.defense.armor_dr = 50;
            opponent.sheet.defense.natural_dr = 30;
            opponent.reset_state();
            let mut actors = vec![opponent, quiet.clone()];
            let event = resolve_attack(&mut actors, 0, 1, 0, false, 1.0,
                AttackMode::Normal, WeaponSlot::Primary, 0.0, None,
                &mut StdRng::seed_from_u64(seed));
            if event.roll.defense_die != 19 { continue; }
            let Some(counter) = event.counter_attack else { continue; };
            if let Some(hit) = counter.damage_breakdown {
                assert_eq!(hit.effective_armor_dr, 0);
                assert_eq!(counter.damage, ((hit.rolled_damage + hit.strength_damage) / 2).max(0));
                direct_hits += 1;
            }
            if let Some(hit) = counter.shield_damage_breakdown {
                assert_eq!(hit.shield_dr, 0);
                assert_eq!(hit.effective_armor_dr, 0);
                assert_eq!(counter.damage, ((hit.rolled_damage + hit.strength_damage) / 2).max(0));
                assert!(counter.damage > 0);
                shield_hits += 1;
            }
        }
        assert!(direct_hits > 0 && shield_hits > 0);
    }
}

#[test]
fn new_styles_are_trained_and_have_catalog_effects() {
    let talents = data::load_talents(data::TALENTS_PATH).unwrap();
    for id in [
        "left_hand_of_evonia",
        "one_path",
        "pilgrims_path",
        "twin_vigil",
        "reaper_of_termon",
    ] {
        let style = talents.entries().iter().find(|s| s.id == id).unwrap();
        assert_eq!(style.category, "Weapon Styles");
        assert_eq!(style.cost_bp, None);
        assert!(logic::talent_is_implemented(style));
    }
}

#[test]
fn one_path_requires_both_damage_types_and_a_two_handed_grip() {
    let crushing = fixture("one_path", "Longsword", None, |p| p.two_hand_grip = true);
    assert_eq!(crushing.sheet.offense.weapon.damage_expr, "2d6p");
    assert_eq!(crushing.sheet.offense.weapon.reach_ft, 2.0);
    assert_eq!(crushing.sheet.offense.weapon.armor_penetration, 5);
    assert!(!crushing.sheet.offense.weapon.hacking_or_piercing);
    let one_hand = fixture("one_path", "Longsword", None, |_| {});
    assert_eq!(one_hand.sheet.offense.weapon.damage_expr, "2d8p");
    let piercing_only = fixture("one_path", "Thrusting sword", None, |_| {});
    assert_eq!(piercing_only.sheet.offense.weapon.armor_penetration, 0);
    let untrained = fixture("one_path", "Longsword", None, |p| {
        p.two_hand_grip = true;
        p.proficiencies.clear();
    });
    assert_eq!(untrained.sheet.offense.weapon.damage_expr, "2d8p");
}

#[test]
fn one_path_crushing_bypasses_five_total_dr_only_for_heavy_armor_or_monsters() {
    let attacker = fixture("one_path", "Greatsword", None, |_| {});
    for counter in [false, true] {
        for (dr, heavy, monster, expected) in [
            (4, false, false, 4),
            (4, true, false, 0),
            (8, false, true, 3),
            (5, false, false, 5),
            (4, false, true, 4),
        ] {
            let mut verified = false;
            for seed in 0..200 {
                let mut defender = target();
                defender.sheet.defense.armor_dr = dr;
                defender.sheet.defense.armor_is_heavy = heavy;
                if monster {
                    defender
                        .sheet
                        .modifiers
                        .add_i32(StatIdI32::FlagNpcCombatant, ModifierOpI32::Set(1));
                }
                let mut actors = vec![attacker.clone(), defender];
                let mut rng = StdRng::seed_from_u64(seed);
                let damage = if counter {
                    resolve_style_strike(&mut actors, 0, 1, WeaponSlot::Primary, 1.0, 0.0, &mut rng)
                        .unwrap()
                        .damage_breakdown
                } else {
                    resolve_attack(
                        &mut actors,
                        0,
                        1,
                        0,
                        false,
                        1.0,
                        AttackMode::Normal,
                        WeaponSlot::Primary,
                        0.0,
                        None,
                        &mut rng,
                    )
                    .damage_breakdown
                };
                if let Some(damage) = damage {
                    assert_eq!(damage.effective_armor_dr, expected);
                    verified = true;
                    break;
                }
            }
            assert!(verified);
        }
    }
}

#[test]
fn one_path_precise_piercing_called_shots_get_full_critical_dice() {
    let mut attacker = fixture("one_path", "Longsword", None, |p| {
        p.two_hand_grip = true;
        p.one_path_piercing = true;
        p.called_shot = true;
    });
    Arc::make_mut(&mut attacker.sheet.offense.weapon).crit_min_roll = 100;
    let mut saw_precise = false;
    let mut saw_glance = false;
    for seed in 0..1000 {
        let mut defender = target();
        defender.sheet.defense.armor_dr = 8;
        let mut actors = vec![attacker.clone(), defender];
        let event = resolve_attack(
            &mut actors,
            0,
            1,
            0,
            false,
            1.0,
            AttackMode::Normal,
            WeaponSlot::Primary,
            0.0,
            None,
            &mut StdRng::seed_from_u64(seed),
        );
        if let Some(damage) = event.damage_breakdown {
            if damage.effective_armor_dr == 0 {
                let critical = event
                    .critical
                    .expect("precise piercing hit must be critical");
                if !critical.instant_kill {
                    assert!(critical.extra_dice > 0);
                }
                saw_precise = true;
            } else {
                assert!(event.critical.is_none());
                saw_glance = true;
            }
        }
        if saw_precise && saw_glance {
            break;
        }
    }
    assert!(saw_precise && saw_glance);
}

#[test]
fn rose_of_arach_uses_the_hit_margin_and_caps_only_style_criticals() {
    let attacker = fixture("rose_of_arach", "Hand axe", None, |p| {
        p.talents.push(TalentSelection {
            id: "improved_critical".into(), weapon: Some("Axes".into()), rank: 1,
            ignore_level_requirement: false,
        });
    });
    assert_eq!(attacker.sheet.offense.weapon.crit_min_roll, 19);

    for counter in [false, true] {
        let strike = |attacker, rng: &mut dyn rand::RngCore| {
            let mut actors = [attacker, target()];
            let mut rng = rng;
            if counter {
                let hit = resolve_style_strike(&mut actors, 0, 1, WeaponSlot::Primary, 1.0, 0.0, &mut rng).unwrap();
                (hit.roll, hit.critical, actors[1].state.hp)
            } else {
                let hit = resolve_attack(&mut actors, 0, 1, 0, false, 1.0, AttackMode::Normal,
                    WeaponSlot::Primary, 0.0, None, &mut rng);
                (hit.roll, hit.critical, actors[1].state.hp)
            }
        };
        // Fixed rolls of 1 give exactly the specified margin and one point of weapon damage.
        for (margin, strength, expected) in [(19, 30, None), (20, 5, Some(26)), (20, 20, Some(40))] {
            let mut attacker = attacker.clone();
            attacker.sheet.offense.attack_bonus = margin;
            attacker.sheet.offense.strength_damage = strength;
            let weapon = Arc::make_mut(&mut attacker.sheet.offense.weapon);
            weapon.damage_expr = "d4".into();
            weapon.damage_expr_cache = DamageExprCache::new("d4");
            let (roll, crit, hp) = strike(attacker, &mut rand::rngs::mock::StepRng::new(0, 0));
            assert_eq!(roll.attack_total - roll.defense_total, margin);
            assert_eq!(crit.as_ref().map(|c| c.severity), expected);
            if let Some(crit) = crit {
                assert_eq!(crit.extra_dice, if crit.severity == 40 { 4 } else { 3 });
                assert_eq!(crit.trauma_seconds.is_some(), crit.severity == 40);
                assert!(!crit.instant_kill && hp > 0);
            }
        }

        // Both a natural 20 and a natural 19 from Improved Critical keep full severity.
        let mut seen = [false; 2];
        for seed in 0..1000 {
            let mut attacker = attacker.clone();
            attacker.sheet.offense.attack_bonus = 100;
            let (roll, crit, hp) = strike(attacker, &mut StdRng::seed_from_u64(seed));
            if roll.attack_total - roll.defense_total < 20 || roll.attack_die < 19 { continue; }
            let crit = crit.unwrap();
            assert!(crit.severity >= 41 && crit.instant_kill);
            assert_eq!(hp, 0);
            seen[usize::from(roll.attack_die >= 20)] = true;
            if seen == [true, true] { break; }
        }
        assert_eq!(seen, [true, true]);
    }
}

#[test]
fn rose_of_arach_checks_the_striking_weapon_and_attack_mode() {
    let mixed = fixture("rose_of_arach", "Military pick", Some("Sickle"), |p| {
        p.offensive_dualwielding = true;
    });
    let thrown = fixture("rose_of_arach", "Throwing axe", None, |_| {});
    let inactive = fixture("rose_of_arach", "Hand axe", None, |p| {
        p.active_weapon_style_ids = Some(Vec::new());
    });
    for (mut actor, slot, ranged, expected) in [
        (mixed.clone(), WeaponSlot::Primary, false, false),
        (mixed, WeaponSlot::Secondary, false, true),
        (thrown.clone(), WeaponSlot::Primary, false, true),
        (thrown, WeaponSlot::Primary, true, false),
        (inactive, WeaponSlot::Primary, false, false),
    ] {
        actor.sheet.offense.attack_bonus = 100;
        if let Some(offhand) = &mut actor.sheet.offense.offhand {
            offhand.attack_bonus = 100;
        }
        let hit = resolve_attack(&mut [actor, target()], 0, 1, 0, ranged, 1.0,
            AttackMode::Normal, slot, 0.0, None, &mut rand::rngs::mock::StepRng::new(0, 0));
        assert!(hit.hit && hit.roll.attack_total - hit.roll.defense_total >= 20);
        assert_eq!(hit.critical.is_some(), expected);
    }
}

#[test]
fn reaper_critical_thresholds_require_the_matching_critical_talents() {
    for (talent, expected) in [
        (None, 20),
        (Some("improved_critical"), 18),
        (Some("critical_mastery"), 17),
    ] {
        let actor = fixture("reaper_of_termon", "Scythe", None, |p| {
            p.level = 15;
            p.strength_base = 14;
            p.dex_base = 14;
            if let Some(id) = talent {
                p.talents.push(TalentSelection {
                    ignore_level_requirement: false,
                    id: "improved_critical".into(),
                    rank: 1,
                    weapon: Some("Axes".into()),
                });
                if id == "critical_mastery" {
                    p.talents.push(TalentSelection {
                        ignore_level_requirement: false,
                        id: id.into(),
                        rank: 1,
                        weapon: Some("Axes".into()),
                    });
                }
            }
        });
        assert_eq!(actor.sheet.offense.weapon.crit_min_roll, expected);
    }
}

#[test]
fn reaper_doubles_extra_dice_without_changing_severity_on_attacks_and_counters() {
    let mut reaper = fixture("reaper_of_termon", "Sickle", None, |_| {});
    let weapon = Arc::make_mut(&mut reaper.sheet.offense.weapon);
    weapon.damage_expr = "d4p".into();
    weapon.damage_expr_cache = DamageExprCache::new("d4p");
    let mut ordinary = reaper.clone();
    ordinary.sheet.modifiers = ModifierStack::default();
    for counter in [false, true] {
        let mut checked = false;
        for seed in 0..1000 {
            let run = |attacker: Combatant| {
                let mut actors = vec![attacker, target()];
                let mut rng = StdRng::seed_from_u64(seed);
                if counter {
                    resolve_style_strike(&mut actors, 0, 1, WeaponSlot::Primary, 1.0, 0.0, &mut rng)
                        .unwrap()
                        .critical
                } else {
                    resolve_attack(
                        &mut actors,
                        0,
                        1,
                        0,
                        false,
                        1.0,
                        AttackMode::Normal,
                        WeaponSlot::Primary,
                        0.0,
                        None,
                        &mut rng,
                    )
                    .critical
                }
            };
            if let (Some(base), Some(extra)) = (run(ordinary.clone()), run(reaper.clone())) {
                if base.instant_kill {
                    continue;
                }
                assert_eq!(extra.severity, base.severity);
                assert_eq!(extra.extra_dice, base.extra_dice * 2);
                checked = true;
                break;
            }
        }
        assert!(checked);
    }
}

#[test]
fn evonia_keeps_two_handed_defense_and_adds_offhand_mastery_without_offensive_timers() {
    let actor = fixture(
        "left_hand_of_evonia",
        "Greatsword",
        Some("Short sword"),
        |p| {
            p.mastery_mut(crate::character::WeaponGroup::SmallSwords)
                .defense = 3
        },
    );
    let neutral = fixture(
        "left_hand_of_evonia",
        "Greatsword",
        Some("Short sword"),
        |p| {
            p.mastery_mut(crate::character::WeaponGroup::SmallSwords)
                .defense = 3;
            p.default_weapon_style_ids = Some(vec![]);
        },
    );
    assert!(actor.sheet.offense.weapon.two_hand_grip);
    assert!(actor.sheet.offense.offhand.is_some());
    assert!(!actor.sheet.maneuvers.offensive_dualwielding);
    assert_eq!(
        actor.sheet.defense.defense_mod - neutral.sheet.defense.defense_mod,
        3
    );
    assert!(neutral.sheet.offense.offhand.is_none());
}

#[test]
fn evonia_counters_melee_misses_in_sword_reach_and_stacks_with_normal_counters() {
    let mut defender = fixture(
        "left_hand_of_evonia",
        "Greatsword",
        Some("Short sword"),
        |_| {},
    );
    defender.sheet.vitals.max_hp = 1000;
    defender.sheet.vitals.threshold_of_pain = 1000;
    defender.sheet.defense.defense_mod = 100;
    defender.reset_state();
    defender.state.next_attack_time_primary = Some(30.0);
    let mut found_plain = false;
    let mut found_stacked = false;
    for seed in 0..1000 {
        let mut actors = vec![target(), defender.clone()];
        let event = resolve_attack(
            &mut actors,
            0,
            1,
            0,
            false,
            1.5,
            AttackMode::Normal,
            WeaponSlot::Primary,
            0.0,
            None,
            &mut StdRng::seed_from_u64(seed),
        );
        if event.hit {
            continue;
        }
        assert_eq!(event.additional_counters.len(), 1);
        assert_eq!(
            event.additional_counters[0].weapon_slot,
            WeaponSlot::Secondary
        );
        assert_eq!(actors[1].state.next_attack_time_primary, Some(30.0));
        found_plain |= event.counter_attack.is_none();
        found_stacked |= event.counter_attack.is_some();
        if found_plain && found_stacked {
            break;
        }
    }
    assert!(found_plain && found_stacked);
    for ranged in [false, true] {
        let mut actors = vec![target(), defender.clone()];
        let event = resolve_attack(
            &mut actors,
            0,
            1,
            0,
            ranged,
            if ranged { 1.5 } else { 4.0 },
            AttackMode::Normal,
            WeaponSlot::Primary,
            0.0,
            None,
            &mut StdRng::seed_from_u64(1),
        );
        assert!(event.additional_counters.is_empty());
    }
}

#[test]
fn twin_vigil_requires_training_and_an_equipped_polearm() {
    let active = |actor: Combatant| actor.combat_flag_active(StatIdI32::FlagTwinVigilStyle);
    assert!(active(fixture("twin_vigil", "Glaive", None, |_| {})));
    assert!(!active(fixture("twin_vigil", "Glaive", None, |p| p.proficiencies.clear())));
    assert!(!active(fixture("twin_vigil", "Staff", None, |p| {
        p.proficiencies.push("Halberd".into());
    })));
    assert!(!active(fixture("twin_vigil", "Halberd", None, |p| {
        p.default_weapon_style_ids = Some(vec![]);
    })));
}

#[test]
fn twin_vigil_keeps_the_better_roll_and_counters_once_even_on_a_perfect_defense() {
    let mut defender = fixture("twin_vigil", "Glaive", None, |p| p.two_hand_grip = true);
    defender.sheet.defense.defense_mod = 3;
    defender.sheet.offense.attack_bonus = -100;
    defender.state.next_attack_time_primary = Some(50.0);
    let mut seen = [false; 3];
    for seed in 0..150 {
        let mut dice = StdRng::seed_from_u64(seed);
        let attack = combat::equipment_roll(20, false, false, &mut dice).0;
        let first = combat::equipment_roll(20, false, false, &mut dice);
        let second = combat::equipment_roll(20, false, false, &mut dice);
        let (high, natural) = first.max(second);
        let low = first.min(second).0;
        if high == low {
            continue;
        }
        // Same +3 base and ready +4 weapon defense on both rolls. Vary
        // the attack total to get a double win, a low tie, and a high tie.
        for total in [low + 6, low + 7, high + 7] {
            let mut attacker = target();
            attacker.sheet.offense.attack_bonus = total - attack;
            let mut actors = [attacker, defender.clone()];
            let event = resolve_attack(
                &mut actors, 0, 1, 0, false, 4.0, AttackMode::Normal,
                WeaponSlot::Primary, 0.0, None, &mut StdRng::seed_from_u64(seed),
            );
            assert_eq!(event.roll.attack_total, total);
            assert_eq!(event.roll.defense_die, high);
            assert_eq!(event.roll.defense_total, high + 7);
            assert_eq!(event.roll.other_defense_total(), Some(low + 7));
            assert_eq!(event.hit, total == high + 7);
            let both = total < low + 7;
            let ordinary = !event.hit && natural >= 19;
            assert_eq!(event.counter_attack.is_some(), both || ordinary);
            assert!(event.additional_counters.is_empty());
            if both {
                let counter = event.counter_attack.unwrap();
                assert_eq!((counter.attacker_idx, counter.defender_idx), (1, 0));
                assert_eq!(counter.weapon_slot, WeaponSlot::Primary);
                assert!(matches!(counter.damage_source.describe(),
                    DamageSource::Weapon { name, .. } if name == "Glaive"));
                seen[match natural { 20 => 2, 19 => 1, _ => 0 }] = true;
            }
            if !event.hit {
                assert_eq!(actors[1].state.next_attack_time_primary, Some(50.0));
            }
            assert_eq!(actors[1].state.weapon_defense_spent, !(both || ordinary));
        }
    }
    assert_eq!(seen, [true; 3], "ordinary, near-perfect and perfect double wins");
}

#[test]
fn twin_vigil_is_melee_only_and_checks_actual_polearm_reach() {
    let mut guard = fixture("twin_vigil", "Halberd", None, |_| {});
    guard.sheet.defense.defense_mod = 100;
    let reach = guard.effective_reach();
    for (ranged, distance) in [(false, reach), (false, reach + 0.1), (true, reach)] {
        let mut actors = [target(), guard.clone()];
        let outcome = resolve_attack(
            &mut actors, 0, 1, 0, ranged, distance, AttackMode::Normal,
            WeaponSlot::Primary, 0.0, None, &mut StdRng::seed_from_u64(1),
        );
        assert_eq!(outcome.roll.other_defense_total().is_some(), !ranged);
        assert_eq!(outcome.counter_attack.is_some(), !ranged && distance <= reach);
        assert!(outcome.additional_counters.is_empty());
    }
}

#[test]
fn twin_vigil_never_initiates_combat_or_counts_skipped_swings() {
    let guard = fixture("twin_vigil", "Halberd", None, |p| p.hold_at_bay = true);
    let mut enemy = target();
    enemy.team_id = 1;
    enemy.sheet.maneuvers.passive = true;
    let config = SimConfig::new(1.0, 1.0);
    let actors = vec![guard, enemy];
    let mut sim = SimState::new(config);
    sim.reset_with_combatants(actors.clone());
    for _ in 0..40 { sim.tick(); }
    assert!(sim.first_attack_time.is_none());
    assert!(!sim.combatants[0].state.has_attacked);
    assert!(!sim.combat_events.iter().any(|e| matches!(e.kind, CombatEventKind::Attack(_))));
    let bulk = bulk_simulate_with_seed(config, actors, 5, 40, 12);
    assert_eq!(bulk.detailed.teams[0].attack_attempts, 0);
}

#[test]
fn twin_vigil_answers_each_melee_attack_immediately_in_live_and_bulk_combat() {
    let mut guard = fixture("twin_vigil", "Halberd", None, |_| {});
    guard.sheet.defense.defense_mod = 100;
    // Isolate the two-second attack cadence from critical wounds and knockback.
    guard.sheet.offense.attack_bonus = -100;
    Arc::make_mut(&mut guard.sheet.offense.weapon).crit_min_roll = 100;
    let mut enemy = target();
    enemy.team_id = 1;
    let weapon = Arc::make_mut(&mut enemy.sheet.offense.weapon);
    weapon.has_weapon = true;
    weapon.speed = 2.0;
    weapon.reach_ft = guard.effective_reach();
    let config = SimConfig::new(2.0, 1.0);
    let actors = vec![guard, enemy];
    let mut sim = SimState::with_rng(config, crate::core::rng::SimRng::from_seed(42));
    sim.reset_with_combatants(actors.clone());
    for _ in 0..6 { sim.tick(); }
    let attacks: Vec<_> = sim.combat_events.iter().filter_map(|event| {
        let CombatEventKind::Attack(attack) = &event.kind else { return None };
        if event.attacker_idx == 1 {
            assert!(attack.roll.both_defenses_win());
            let log = crate::sim::format_combat_event(event, &sim.combatants);
            assert!(log.contains("Twin Vigil") && log.contains("kept") && log.contains("dropped"));
        }
        Some((event.time, event.attacker_idx))
    }).collect();
    assert_eq!(attacks, [(0, 1), (0, 0), (2, 1), (2, 0), (4, 1), (4, 0)], "{:?}", sim.combat_events);
    let bulk = bulk_simulate_with_seed(config, actors, 5, 6, 42);
    assert_eq!(bulk.detailed.teams[0].attack_attempts, 15);
    assert_eq!(bulk.detailed.teams[1].attack_attempts, 15);
}

#[test]
fn twin_vigil_can_answer_an_incoming_style_strike() {
    let mut guard = fixture("twin_vigil", "Halberd", None, |_| {});
    guard.sheet.defense.defense_mod = 100;
    let mut actors = [target(), guard];
    let chain = combat::resolve_style_strike_chain(
        &mut actors, 0, 1, WeaponSlot::Primary, 1.0, 0.0, &mut StdRng::seed_from_u64(8),
    );
    assert_eq!(chain.len(), 2);
    assert!(chain[0].roll.both_defenses_win());
    assert_eq!((chain[1].attacker_idx, chain[1].defender_idx), (1, 0));
}

#[test]
fn twin_vigil_tactics_can_skip_one_attack_then_resume_on_the_next_due_second() {
    use crate::core::tactics::{TacticalAction, TacticalCondition, TacticalRule};
    let guard = fixture("twin_vigil", "Halberd", None, |p| {
        p.default_weapon_style_ids = Some(vec![]);
        p.tactical_policy.enabled = true;
        p.tactical_policy.rules = vec![
            TacticalRule::new(TacticalAction::NeutralWeaponStyle, vec![
                TacticalCondition::MyActiveStyle { style_id: "twin_vigil".into(), negated: false },
            ]),
            TacticalRule::new(TacticalAction::UseWeaponStyle {
                style_ids: vec!["twin_vigil".into()],
            }, vec![TacticalCondition::Always]),
        ];
    });
    let speed = guard.sheet.offense.weapon.speed.ceil() as u32;
    let mut enemy = target();
    enemy.team_id = 1;
    enemy.sheet.maneuvers.passive = true;
    let mut sim = SimState::new(SimConfig::new(1.0, 1.0));
    sim.reset_with_combatants(vec![guard, enemy]);
    for _ in 0..speed { sim.tick(); }
    assert!(sim.combatants[0].combat_flag_active(StatIdI32::FlagTwinVigilStyle));
    assert!(!sim.combatants[0].state.has_attacked);
    sim.tick();
    assert!(!sim.combatants[0].combat_flag_active(StatIdI32::FlagTwinVigilStyle));
    assert_eq!(sim.first_attack_time, Some(speed));
}

#[test]
fn pilgrim_adds_speed_and_defense_against_melee_and_ranged_attacks() {
    let pilgrim = fixture("pilgrims_path", "Staff", None, |_| {});
    let neutral = fixture("pilgrims_path", "Staff", None, |p| {
        p.default_weapon_style_ids = Some(vec![])
    });
    assert_eq!(
        pilgrim.sheet.offense.weapon.speed,
        neutral.sheet.offense.weapon.speed + 2.0
    );
    for ranged in [false, true] {
        let run = |defender| {
            let mut actors = vec![target(), defender];
            resolve_attack(
                &mut actors,
                0,
                1,
                0,
                ranged,
                1.0,
                AttackMode::Normal,
                WeaponSlot::Primary,
                0.0,
                None,
                &mut StdRng::seed_from_u64(20),
            )
            .roll
            .defense_total
        };
        assert_eq!(run(pilgrim.clone()) - run(neutral.clone()), 4);
    }
}

#[test]
fn pilgrim_pursuit_attacks_require_actual_legal_pursuit_and_keep_regular_timer() {
    for (scamper, decline, blocked, faster, expect_attack) in [
        (false, false, false, false, true),
        (true, false, false, false, true),
        (false, true, false, false, false),
        (false, false, true, false, false),
        (false, false, false, true, false),
    ] {
        let mut pursuer = target();
        pursuer.team_id = 0;
        pursuer.sheet.mobility.move_speed = if faster { 6.0 } else { 5.0 };
        if decline {
            pursuer
                .sheet
                .modifiers
                .add_i32(StatIdI32::FlagDeclinePursuit, ModifierOpI32::Set(1));
        }
        let mut pilgrim = fixture("pilgrims_path", "Staff", None, |p| {
            p.give_ground = !scamper;
            p.scamper_back = scamper;
            p.move_speed = 5.0;
        });
        pilgrim.team_id = 1;
        let mut config = SimConfig::new(5.0, 1.0);
        config.tile_size_ft = 5.0;
        let mut sim = SimState::with_rng(config, crate::core::rng::SimRng::from_seed(18));
        sim.reset_with_combatants(vec![pursuer, pilgrim]);
        sim.actors[0].position = GridPos::new(if blocked { 1 } else { 5 }, 5);
        sim.actors[1].position = GridPos::new(if blocked { 1 } else { 6 }, 5);
        sim.combatants[1].state.next_attack_time_primary = Some(50.0);
        let before = sim.actors[1].position;
        sim.apply_incoming_attack_tactics(0, 1, AttackMode::Normal);
        let attacks = sim
            .combat_events
            .iter()
            .filter(|event| {
                event.attacker_idx == 1 && matches!(event.kind, CombatEventKind::Attack(_))
            })
            .count();
        assert_eq!(attacks, usize::from(expect_attack));
        assert_eq!(sim.combatants[1].state.next_attack_time_primary, Some(50.0));
        if expect_attack {
            assert_eq!(
                sim.actors[1].position.manhattan_distance(before),
                if scamper { 2 } else { 1 }
            );
        }
    }
}

#[test]
fn reaper_expanded_critical_range_still_requires_a_hit() {
    let mut attacker = fixture("reaper_of_termon", "Scythe", None, |p| {
        p.level = 15;
        p.strength_base = 14;
        p.dex_base = 14;
        p.talents.push(TalentSelection {
            ignore_level_requirement: false,
            id: "improved_critical".into(),
            rank: 1,
            weapon: Some("Axes".into()),
        });
    });
    attacker.sheet.offense.attack_bonus = -100;
    let mut checked = false;
    for seed in 0..1000 {
        let mut defender = target();
        defender.sheet.defense.defense_mod = 100;
        let mut actors = vec![attacker.clone(), defender];
        let event = resolve_attack(
            &mut actors,
            0,
            1,
            0,
            false,
            1.0,
            AttackMode::Normal,
            WeaponSlot::Primary,
            0.0,
            None,
            &mut StdRng::seed_from_u64(seed),
        );
        if matches!(event.roll.attack_die, 18 | 19) {
            assert!(!event.hit);
            assert!(event.critical.is_none());
            checked = true;
            break;
        }
    }
    assert!(checked);
}

#[test]
fn new_style_switches_remove_and_restore_effects_without_changing_hp_or_timers() {
    for (style, primary, secondary, flag) in [
        ("twin_vigil", "Halberd", None, StatIdI32::FlagTwinVigilStyle),
        (
            "left_hand_of_evonia",
            "Greatsword",
            Some("Short sword"),
            StatIdI32::FlagLeftHandOfEvoniaStyle,
        ),
        (
            "one_path",
            "Greatsword",
            None,
            StatIdI32::FlagOnePathPiercingStyle,
        ),
        (
            "pilgrims_path",
            "Staff",
            None,
            StatIdI32::FlagPilgrimsPathStyle,
        ),
        (
            "reaper_of_termon",
            "Sickle",
            None,
            StatIdI32::FlagReaperOfTermonStyle,
        ),
    ] {
        let mut actor = fixture(style, primary, secondary, |p| {
            p.one_path_piercing = true;
            p.tactical_policy.enabled = true;
        });
        actor.state.hp = 7;
        actor.state.next_attack_time_primary = Some(50.0);
        let original_damage = actor.sheet.offense.weapon.damage_expr.clone();
        assert_eq!(actor.apply_i32(flag, 0), 1);
        assert!(actor.switch_tactical_style(vec![]));
        assert_eq!(actor.apply_i32(flag, 0), 0);
        assert!(actor.switch_tactical_style(vec![style.into()]));
        assert_eq!(actor.apply_i32(flag, 0), 1);
        assert_eq!(actor.sheet.offense.weapon.damage_expr, original_damage);
        assert_eq!(actor.state.hp, 7);
        assert_eq!(actor.state.next_attack_time_primary, Some(50.0));
    }
}

#[test]
fn new_style_options_survive_preset_round_trips_and_default_for_legacy_presets() {
    let mut preset = crate::test_support::fighter("Halberd fixture");
    preset.one_path_piercing = true;
    preset.decline_pursuit = true;
    let mut json = serde_json::to_value(&preset).unwrap();
    let loaded: logic::FighterPreset = serde_json::from_value(json.clone()).unwrap();
    assert!(loaded.one_path_piercing && loaded.decline_pursuit);
    json.as_object_mut().unwrap().remove("one_path_piercing");
    json.as_object_mut().unwrap().remove("decline_pursuit");
    let legacy: logic::FighterPreset = serde_json::from_value(json).unwrap();
    assert!(!legacy.one_path_piercing && !legacy.decline_pursuit);
}

#[test]
fn unarmed_near_perfect_counters_use_unarmed_mastery_instead_of_the_held_sword() {
    use crate::character::WeaponGroup;
    let mut defender = fixture("", "Longsword", None, |p| {
        p.mastery_mut(WeaponGroup::LargeSwords).attack = 6;
        p.mastery_mut(WeaponGroup::LargeSwords).damage = 6;
        p.mastery_mut(WeaponGroup::Unarmed).attack = 2;
        p.mastery_mut(WeaponGroup::Unarmed).damage = 3;
    });
    let mut neutral = fixture("", "Longsword", None, |_| {});
    defender.sheet.defense.defense_mod = 100;
    neutral.sheet.defense.defense_mod = 100;
    for eyesmite in [false, true] {
        defender.sheet.defense.eyesmite = eyesmite;
        neutral.sheet.defense.eyesmite = eyesmite;
        let mut verified = false;
        for seed in 0..1000 {
            let run = |actor| {
                let mut actors = vec![target(), actor];
                resolve_attack(
                    &mut actors,
                    0,
                    1,
                    0,
                    false,
                    1.0,
                    AttackMode::Normal,
                    WeaponSlot::Primary,
                    0.0,
                    None,
                    &mut StdRng::seed_from_u64(seed),
                )
            };
            let original = run(neutral.clone());
            if original.roll.defense_die != 19 {
                continue;
            }
            let Some(base_counter) = original.counter_attack else {
                continue;
            };
            let trained_counter = run(defender.clone()).counter_attack.unwrap();
            assert_eq!(
                trained_counter.roll.attack_bonus - base_counter.roll.attack_bonus,
                2
            );
            if let (Some(trained), Some(base)) = (
                trained_counter.damage_breakdown,
                base_counter.damage_breakdown,
            ) {
                assert_eq!(trained.strength_damage - base.strength_damage, 3);
                verified = true;
                break;
            }
        }
        assert!(
            verified,
            "No shared successful near-perfect counter was exercised (Eyesmite: {eyesmite})"
        );
    }
}

#[test]
fn ranged_styles_require_the_right_proficiency_and_weapon_group() {
    for (style, valid_weapon) in [
        ("whistling_wind", "Shortbow"),
        ("gravesend", "Light crossbow"),
    ] {
        let valid = fixture(style, valid_weapon, None, |_| {});
        let profile = valid.sheet.offense.weapon.ranged_styles;
        assert!(profile.whistling_wind_pace.is_some() || profile.gravesend_aim.is_some());
        let missing = fixture(style, valid_weapon, None, |p| p.proficiencies.clear());
        assert!(missing.active_style_ids.is_empty());
        let melee = fixture(style, "Halberd", None, |p| {
            p.proficiencies.push(valid_weapon.into())
        });
        assert!(
            melee
                .sheet
                .offense
                .weapon
                .ranged_styles
                .whistling_wind_pace
                .is_none()
        );
        assert!(
            melee
                .sheet
                .offense
                .weapon
                .ranged_styles
                .gravesend_aim
                .is_none()
        );
    }
    let crossbow = fixture("whistling_wind", "Light crossbow", None, |p| {
        p.proficiencies.push("Shortbow".into())
    });
    assert!(
        crossbow
            .sheet
            .offense
            .weapon
            .ranged_styles
            .whistling_wind_pace
            .is_none()
    );
}

#[test]
fn gravesend_reverses_all_four_range_bands_without_extending_range() {
    let attacker = fixture("gravesend", "Shortbow", None, |_| {});
    for (distance, normal, inverted) in [
        (50.0, 0, -8),
        (80.0, -4, -6),
        (120.0, -6, -4),
        (150.0, -8, 0),
    ] {
        let mut actors = vec![attacker.clone(), target()];
        let outcome = resolve_attack(
            &mut actors,
            0,
            1,
            normal,
            true,
            distance,
            AttackMode::Normal,
            WeaponSlot::Primary,
            5.0,
            None,
            &mut StdRng::seed_from_u64(42),
        );
        assert_eq!(outcome.roll.range_mod, inverted);
    }
    let weapon = &attacker.sheet.offense.weapon;
    assert_eq!(
        super::movement::range_modifier_for_weapon_with_scale(weapon, 150.1, 1.0),
        None
    );
    assert_eq!(
        super::movement::range_modifier_for_weapon_with_scale(weapon, 75.0, 2.0),
        Some(-8)
    );
}

#[test]
fn gravesend_second_tier_adds_two_attack_and_preserves_natural_and_shield_dr() {
    let attacker = fixture("gravesend", "Shortbow", None, |p| {
        p.ranged_styles.gravesend_aim = GravesendAim::PierceArmor
    });
    let mut body_hits = 0;
    let mut covered_misses = 0;
    for seed in 0..500 {
        let mut defender = target();
        defender.sheet.defense.armor_dr = 103;
        defender.sheet.defense.natural_dr = 3;
        defender.sheet.defense.shield_name = Some("Shield".into());
        defender.sheet.defense.shield_defense_bonus = 4;
        defender.sheet.defense.shield_dr = 5;
        if seed % 2 == 0 {
            defender.sheet.defense.shield_cover_value = Some(6);
        }
        defender.reset_state();
        let mut actors = vec![attacker.clone(), defender];
        let outcome = resolve_attack(
            &mut actors,
            0,
            1,
            -8,
            true,
            140.0,
            AttackMode::Normal,
            WeaponSlot::Primary,
            10.0,
            None,
            &mut StdRng::seed_from_u64(seed),
        );
        assert_eq!(
            outcome.roll.attack_bonus,
            attacker.sheet.offense.attack_bonus + 2
        );
        if let Some(damage) = outcome.damage_breakdown {
            assert_eq!(damage.effective_armor_dr, 3);
            body_hits += 1;
        }
        // Ranged shields provide cover rather than the melee shield-hit window.
        assert!(outcome.shield_damage_breakdown.is_none());
        assert_eq!(actors[1].sheet.defense.shield_dr, 5);
        if seed % 2 == 0 {
            assert!(outcome.roll.attack_total <= 6);
            covered_misses += usize::from(!outcome.hit);
        }
    }
    assert!(
        body_hits > 20 && covered_misses > 20,
        "exercise hits and shield cover: {body_hits}/{covered_misses}"
    );
}

#[test]
fn gravesend_forces_failure_when_positive_damage_meets_pain_threshold() {
    for aim in [
        GravesendAim::InvertRange,
        GravesendAim::PierceArmor,
        GravesendAim::ForceTrauma,
    ] {
        for threshold in [19, 20, 21] {
            let mut attacker = fixture("gravesend", "Shortbow", None, |p| {
                p.ranged_styles.gravesend_aim = aim
            });
            let weapon = Arc::make_mut(&mut attacker.sheet.offense.weapon);
            weapon.damage_expr = "20".into();
            weapon.damage_expr_cache = DamageExprCache::new("20");
            weapon.crit_min_roll = 21;
            let mut defender = target();
            defender.sheet.defense.ranged_defense_mod = -1000;
            defender.sheet.vitals.threshold_of_pain = threshold;
            defender.sheet.vitals.constitution = 40;
            defender.sheet.vitals.trauma_die_sides = 1;
            defender.sheet.vitals.trauma_die_penetrating = false;
            defender.reset_state();
            let mut actors = vec![attacker, defender];
            let outcome = resolve_attack(
                &mut actors,
                0,
                1,
                -8,
                true,
                140.0,
                AttackMode::Normal,
                WeaponSlot::Primary,
                20.0,
                None,
                &mut StdRng::seed_from_u64(9),
            );
            assert_eq!(outcome.damage, 20);
            assert_eq!(
                outcome.trauma_applied,
                aim == GravesendAim::ForceTrauma && threshold <= 20
            );
        }
    }
}

#[test]
fn gravesend_charges_total_aim_time_on_first_and_every_subsequent_shot() {
    for aim in [
        GravesendAim::InvertRange,
        GravesendAim::PierceArmor,
        GravesendAim::ForceTrauma,
    ] {
        let mut attacker = fixture("gravesend", "Shortbow", None, |p| {
            p.ranged_styles.gravesend_aim = aim;
            p.move_speed = 0.0;
        });
        attacker.team_id = 0;
        let speed = attacker.sheet.offense.weapon.speed;
        let mut defender = target();
        defender.team_id = 1;
        defender.sheet.maneuvers.passive = true;
        defender.sheet.offense.weapon = Arc::new(WeaponProfile {
            has_weapon: true,
            ..WeaponProfile::default()
        });
        let mut sim = SimState::with_rng(
            SimConfig::new(100.0, 1.0),
            crate::core::rng::SimRng::from_seed(52),
        );
        sim.log_events = true;
        sim.reset_with_combatants(vec![attacker, defender]);
        for _ in 0..90 {
            sim.tick();
        }
        let times: Vec<_> = sim
            .combat_events
            .iter()
            .filter_map(|e| match &e.kind {
                CombatEventKind::Attack(a) if e.attacker_idx == 0 && a.is_ranged => Some(e.time),
                _ => None,
            })
            .collect();
        assert!(times.len() >= 2, "{aim:?}: {times:?}");
        assert_eq!(times[0], aim.seconds() as u32);
        assert_eq!(times[1] - times[0], (speed + aim.seconds()).ceil() as u32);
    }
}

#[test]
fn whistling_wind_allows_jogging_then_running_with_a_lingering_next_attack_penalty() {
    use super::ranged_styles::shooting_move_speed;
    let mut jogger = fixture("whistling_wind", "Shortbow", None, |p| p.move_speed = 20.0);
    assert_eq!(shooting_move_speed(&jogger, 20.0), 10.0);
    assert_eq!(
        super::combat::preview_attack_bonus(&jogger, WeaponSlot::Primary),
        jogger.sheet.offense.attack_bonus
    );
    let mut runner = fixture("whistling_wind", "Shortbow", None, |p| {
        p.move_speed = 20.0;
        p.ranged_styles.whistling_wind_pace = BowPace::Run;
    });
    assert_eq!(shooting_move_speed(&runner, 20.0), 10.0, "start at a jog");
    runner.state.moved_last_tick = true;
    assert_eq!(shooting_move_speed(&runner, 20.0), 15.0);
    runner.state.whistling_wind_running = true;
    runner.state.whistling_wind_next_attack_penalty = true;
    let mut actors = vec![runner, target()];
    for shot in 0..3 {
        if shot == 1 {
            actors[0].state.whistling_wind_running = false;
            actors[0].state.whistling_wind_next_attack_penalty = true;
        }
        let expected = actors[0].sheet.offense.attack_bonus - if shot < 2 { 4 } else { 0 };
        let outcome = resolve_attack(
            &mut actors,
            0,
            1,
            0,
            true,
            50.0,
            AttackMode::Normal,
            WeaponSlot::Primary,
            shot as f32,
            None,
            &mut StdRng::seed_from_u64(101),
        );
        assert_eq!(outcome.roll.attack_bonus, expected);
    }
    Arc::make_mut(&mut jogger.sheet.offense.weapon).ranged_styles = RangedStyleProfile::default();
    assert_eq!(shooting_move_speed(&jogger, 20.0), 5.0);
    assert_eq!(
        shooting_move_speed(&jogger, 2.5),
        2.5,
        "slowing magic is not applied twice"
    );
}

#[test]
fn whistling_wind_real_movement_accelerates_and_does_not_penalize_a_blocked_retreat() {
    for blocked in [false, true] {
        let mut attacker = fixture("whistling_wind", "Shortbow", None, |p| {
            p.move_speed = 20.0;
            p.ranged_styles.whistling_wind_pace = BowPace::Run;
        });
        attacker.team_id = 0;
        let mut defender = target();
        defender.team_id = 1;
        defender.sheet.maneuvers.passive = true;
        let mut config = SimConfig::new(100.0, 1.0);
        config.tile_size_ft = 5.0;
        if blocked {
            attacker.sheet.mobility.move_speed = 0.0;
        }
        let mut sim = SimState::with_rng(config, crate::core::rng::SimRng::from_seed(42));
        sim.reset_with_combatants(vec![attacker, defender]);
        sim.actors[0].position = GridPos::new(0, 0);
        sim.actors[1].position = GridPos::new(20, 0);
        sim.tick();
        assert_eq!(sim.actors[0].position.x, if blocked { 0 } else { -2 });
        assert!(!sim.combatants[0].state.whistling_wind_running);
        sim.tick();
        assert_eq!(sim.actors[0].position.x, if blocked { 0 } else { -5 });
        assert_eq!(sim.combatants[0].state.whistling_wind_running, !blocked);
        assert_eq!(
            sim.combatants[0].state.whistling_wind_next_attack_penalty,
            !blocked
        );
    }
}

#[test]
fn gravesend_tactical_activation_pays_the_full_aim_delay() {
    use crate::core::tactics::{TacticalAction, TacticalCondition, TacticalRule};
    let mut attacker = fixture("gravesend", "Shortbow", None, |p| {
        p.move_speed = 0.0;
        p.ranged_styles.gravesend_aim = GravesendAim::ForceTrauma;
        p.default_weapon_style_ids = Some(vec![]);
        p.tactical_policy.enabled = true;
        p.tactical_policy.rules = vec![TacticalRule::new(
            TacticalAction::UseWeaponStyle {
                style_ids: vec!["gravesend".into()],
            },
            vec![TacticalCondition::Always],
        )];
    });
    attacker.team_id = 0;
    let speed = attacker.sheet.offense.weapon.speed;
    let mut defender = target();
    defender.team_id = 1;
    defender.sheet.maneuvers.passive = true;
    let mut sim = SimState::with_rng(
        SimConfig::new(100.0, 1.0),
        crate::core::rng::SimRng::from_seed(43),
    );
    sim.log_events = true;
    sim.reset_with_combatants(vec![attacker, defender]);
    sim.tick();
    assert!(!sim.combatants[0].state.has_attacked);
    assert_eq!(sim.combatants[0].state.next_attack_time_primary, Some(20.0));
    for _ in 0..80 {
        sim.tick();
    }
    let times: Vec<_> = sim
        .combat_events
        .iter()
        .filter_map(|e| match &e.kind {
            CombatEventKind::Attack(a) if e.attacker_idx == 0 && a.is_ranged => Some(e.time),
            _ => None,
        })
        .collect();
    assert!(times.len() >= 2);
    assert_eq!(times[0], 20);
    assert_eq!(times[1] - times[0], (speed + 20.0).ceil() as u32);
}

#[test]
fn a_static_whistling_wind_style_is_recorded_without_enabling_tactics() {
    let actor = fixture("whistling_wind", "Longbow", None, |_| {});
    assert!(!actor.tactical_policy.enabled);
    assert_eq!(actor.active_style_ids, vec!["whistling_wind"]);
    assert_eq!(actor.state.activated_style_ids, actor.active_style_ids);
    assert_eq!(actor.sheet.offense.weapon.ranged_styles.whistling_wind_pace, Some(BowPace::Jog));
}
