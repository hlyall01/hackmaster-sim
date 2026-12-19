pub use crate::core::sim::*;

pub fn format_combat_event(event: &CombatEvent, combatants: &[Combatant]) -> String {
    let attacker_name = combatants
        .get(event.attacker_idx)
        .map(|combatant| combatant.sheet.name.as_str())
        .unwrap_or("Attacker");
    let defender_name = combatants
        .get(event.defender_idx)
        .map(|combatant| combatant.sheet.name.as_str())
        .unwrap_or("Defender");

    match &event.kind {
        CombatEventKind::Spell(spell) => format!("{attacker_name}: {}", spell.message),
        CombatEventKind::Attack(attack) => {
            let attacker_name = if attack.is_aggressive {
                format!("{attacker_name} (Aggressive Attack)")
            } else { attacker_name.to_string() };
            if attack.source == AttackSource::EchoStrike {
                let defense = format_defense_totals(&attack.roll);
                return format!(
                    "{attacker_name} Echo Strike vs {defender_name}: {} (attack {}, defense {defense}, wound {})",
                    if attack.hit { "hit" } else { "miss" },
                    attack.roll.attack_total,
                    attack.damage
                );
            }
            let weapon_name = match &attack.damage_source {
                DamageSource::Weapon { name, .. } | DamageSource::Unarmed { name }
                | DamageSource::Spell { name } | DamageSource::Ability { name } => name.as_str(),
            };
            let base = if attack.hit {
                if attack.hold_at_bay {
                    if attack.damage > 0 {
                        format!(
                            "{attacker_name} holds {defender_name} at bay with {weapon_name} for {} dmg",
                            attack.damage
                        )
                    } else {
                        format!(
                            "{attacker_name} holds {defender_name} at bay with {weapon_name} (no damage)"
                        )
                    }
                } else {
                    let verb = if attack.is_charge { "charges" } else { "hits" };
                    format!(
                        "{attacker_name} {verb} {defender_name} with {weapon_name} for {} dmg",
                        attack.damage
                    )
                }
            } else if attack.shield_block {
                if attack.is_charge {
                    format!(
                        "{defender_name} blocks {attacker_name}'s charge with shield for {} shield dmg",
                        attack.shield_damage
                    )
                } else {
                    format!(
                        "{defender_name} blocks {attacker_name} with shield for {} shield dmg",
                        attack.shield_damage
                    )
                }
            } else if attack.hold_at_bay {
                format!("{attacker_name} fails to hold {defender_name} at bay with {weapon_name}")
            } else {
                if attack.is_charge {
                    format!("{attacker_name} charges {defender_name} with {weapon_name} but misses")
                } else {
                    format!("{attacker_name} misses {defender_name} with {weapon_name}")
                }
            };

            let mut details = Vec::new();
            details.push(format_attack_roll(&attack.roll));
            if let Some([kept, other]) = attack.roll.fumble_rolls {
                details.push(format!("fumble {kept} or {other}, kept {kept}"));
            }
            if let Some(breakdown) = attack.damage_breakdown.as_ref() {
                details.push(format_damage_breakdown(breakdown));
            }
            if let Some(breakdown) = attack.shield_damage_breakdown.as_ref() {
                details.push(format_shield_damage_breakdown(breakdown));
            }
            details.push(format!("hp {}", attack.defender_hp_after.max(0)));
            if attack.called_shot {
                details.push("called shot".to_string());
            }
            if attack.is_ranged {
                details.push("ranged".to_string());
            }
            if attack.is_charge {
                details.push("charge".to_string());
            }
            if attack.use_jab {
                details.push("jab".to_string());
            }
            if attack.knockback_ft > 0.0 {
                details.push(format!("knockback {:.0}ft", attack.knockback_ft));
            }
            if let Some(seconds) = attack.trauma_seconds {
                details.push(format!("trauma {}s", seconds));
            }
            if let Some(effect) = attack.assassination {
                details.push(match effect {
                    AssassinationEffect::Silenced(s) => format!("Assassination: silenced {s}s"),
                    AssassinationEffect::Unconscious(s) => format!("Assassination: unconscious {s}s"),
                    AssassinationEffect::BleedingOut => "Assassination: bleeding out".into(),
                });
            }
            if let Some(crit) = attack.critical.as_ref() {
                let mut crit_parts = vec![format!("sev {}", crit.severity)];
                if crit.instant_kill {
                    crit_parts.push("kill".to_string());
                } else {
                    if crit.extra_dice > 0 {
                        crit_parts.push(format!("+{} dice", crit.extra_dice));
                    }
                    if crit.extra_damage > 0 {
                        crit_parts.push(format!("+{} dmg", crit.extra_damage));
                    }
                    if crit.speed_reset {
                        crit_parts.push("speed reset".to_string());
                    }
                    if let Some(seconds) = crit.trauma_seconds {
                        crit_parts.push(format!("ToP {}s", seconds));
                    }
                }
                details.push(format!("crit {}", crit_parts.join(", ")));
            }

            if details.is_empty() {
                base
            } else {
                format!("{base} [{}]", details.join(" | "))
            }
        }
        CombatEventKind::KnockAside(knock) => {
            let base = if knock.success {
                format!("{attacker_name} knocks aside {defender_name}'s weapon")
            } else {
                format!("{attacker_name} fails to knock aside {defender_name}'s weapon")
            };
            let details = format_knock_aside_roll(&knock.roll);
            format!("{base} [{details}]")
        }
        CombatEventKind::Tactical(tactical) => tactical.message.clone(),
    }
}

pub fn format_combat_event_line(event: &CombatEvent, combatants: &[Combatant]) -> String {
    format!(
        "t={}s | {}",
        event.time,
        format_combat_event(event, combatants)
    )
}

fn format_defense_totals(roll: &AttackRollBreakdown) -> String {
    match roll.other_defense_total() {
        Some(other) => format!("{} kept, {other} dropped (Twin Vigil)", roll.defense_total),
        None => roll.defense_total.to_string(),
    }
}

fn format_attack_roll(roll: &AttackRollBreakdown) -> String {
    let mut atk_parts = vec![
        format!("d20 {}", roll.attack_die),
        format!("bonus {}", roll.attack_bonus),
    ];
    if roll.range_mod != 0 {
        atk_parts.push(format!("range {}", roll.range_mod));
    }
    let atk = format!("atk {} ({})", roll.attack_total, atk_parts.join(" + "));

    let mut def_parts = vec![
        format!("d20 {}", roll.defense_die),
        format!("base {}", roll.defense_base),
    ];
    if roll.weapon_defense_bonus != 0 {
        def_parts.push(format!("weapon {}", roll.weapon_defense_bonus));
    }
    if roll.shield_defense_bonus != 0 {
        def_parts.push(format!("shield {}", roll.shield_defense_bonus));
    }
    let def = format!("def {} ({})", format_defense_totals(roll), def_parts.join(" + "));

    format!("{atk} vs {def}")
}

fn format_knock_aside_roll(roll: &KnockAsideRollBreakdown) -> String {
    let atk_parts = vec![
        format!("d20 {}", roll.attack_die),
        format!("bonus {}", roll.attack_bonus),
    ];
    let atk = format!("atk {} ({})", roll.attack_total, atk_parts.join(" + "));

    let mut def_parts = vec![
        format!("d20 {}", roll.defense_die),
        format!("base {}", roll.defense_base),
    ];
    if roll.weapon_defense_bonus != 0 {
        def_parts.push(format!("weapon {}", roll.weapon_defense_bonus));
    }
    let def = format!("def {} ({})", roll.defense_total, def_parts.join(" + "));

    format!("{atk} vs {def}")
}

fn format_damage_breakdown(breakdown: &DamageBreakdown) -> String {
    format!(
        "raw {} (roll {} + str {}) - dr {} = {}",
        breakdown.raw_damage,
        breakdown.rolled_damage,
        breakdown.strength_damage,
        breakdown.effective_armor_dr,
        breakdown.final_damage
    )
}

fn format_shield_damage_breakdown(breakdown: &ShieldDamageBreakdown) -> String {
    let mut text = format!(
        "shield raw {} (roll {} + str {}) - sdr {} - dr {} = hp {}",
        breakdown.raw_damage,
        breakdown.rolled_damage,
        breakdown.strength_damage,
        breakdown.shield_dr,
        breakdown.effective_armor_dr,
        breakdown.hp_damage
    );
    if breakdown.shield_broken {
        text.push_str(" (shield broken)");
    }
    text
}

#[cfg(test)]
mod historical_weapon_tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn offhand_events_keep_their_weapon_after_it_is_unequipped() {
        let mut attacker = Combatant::default();
        attacker.sheet.vitals.max_hp = 10000;
        attacker.sheet.offense.attack_bonus = -1000;
        attacker.sheet.maneuvers.offensive_dualwielding = true;
        let primary = Arc::make_mut(&mut attacker.sheet.offense.weapon);
        primary.name = "Longsword".into(); primary.has_weapon = true; primary.reach_ft = 3.0;
        let mut dagger = WeaponProfile::default();
        dagger.name = "Dagger".into(); dagger.has_weapon = true; dagger.reach_ft = 3.0;
        attacker.sheet.offense.offhand = Some(OffhandProfile { attack_bonus: -1000, strength_damage: 0, weapon: Arc::new(dagger) });
        let mut defender = Combatant::default(); defender.team_id = 1;
        defender.sheet.vitals.max_hp = 10000; defender.sheet.offense.attack_bonus = -1000;
        Arc::make_mut(&mut defender.sheet.offense.weapon).reach_ft = 3.0;
        let mut sim = SimState::new(SimConfig::new(3.0, 1.0));
        sim.reset_with_combatants(vec![attacker, defender]);
        for _ in 0..20 { sim.tick(); }
        let event = sim.combat_events.iter().find(|e| e.attacker_idx == 0 && matches!(&e.kind, CombatEventKind::Attack(a) if a.weapon_slot == WeaponSlot::Secondary)).unwrap();
        let original = format_combat_event_line(event, &sim.combatants);
        assert!(original.contains("with Dagger"));
        sim.combatants[0].sheet.offense.offhand = None;
        Arc::make_mut(&mut sim.combatants[0].sheet.offense.weapon).name = "Longbow".into();
        assert_eq!(format_combat_event_line(event, &sim.combatants), original);
    }
}
