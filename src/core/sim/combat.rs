use rand::Rng;
use super::AssassinationEffect;
use super::damage_sources::{DamageSource, ImpactSource};

use crate::core::rules::{DamageExprCache, clean_damage_expr, penetrating_roll, roll_damage_expr};

use super::modifiers::{
    ModifierOpI32, StatIdF32, StatIdI32, TemporaryEffect,
};
use super::movement::range_modifier_for_weapon_with_scale;
use super::mounted::MountedDamagePlan;
use super::types::{
    AttackRollBreakdown, Combatant, CombatantState, CriticalHit, DamageBreakdown, DamageDie,
    KnockAsideRollBreakdown, ShieldBreakageStep, ShieldDamageBreakdown, WeaponCache, WeaponSlot,
};
use std::sync::Arc;

const CURSE_OF_AXE_D6_TRIGGERS: &[i32] = &[4, 5, 6];

#[cfg(test)]
#[path = "assassination_tests.rs"]
mod assassination_tests;

#[cfg(test)]
#[path = "mounted_damage_tests.rs"]
mod mounted_damage_tests;

#[cfg(test)]
#[path = "damage_source_tests.rs"]
mod damage_source_tests;

#[cfg(test)]
#[path = "knockback_tests.rs"]
mod knockback_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttackMode {
    Normal,
    HoldAtBay,
    Charge,
}

const CHARGE_ATTACK_BONUS: i32 = 4;
const CHARGE_DEFENSE_PENALTY_SECONDS: i32 = 5;
const CHARGE_DEFENSE_EFFECT_ID: &str = "charge_defense_penalty";
pub(crate) fn aggressive_attack_bonus(combatant: &Combatant) -> i32 {
    5 + i32::from(combatant.combat_flag_active(StatIdI32::FlagProjectConfidence))
}

fn aggressive_attack_available(combatant: &Combatant, mode: AttackMode, ranged: bool) -> bool {
    let m = &combatant.sheet.maneuvers;
    m.aggressive_attack && mode == AttackMode::Normal && !ranged
        && !m.called_shot && !m.power_attack && !m.fight_defensively
        && !m.full_parry && !m.tactical_move && !m.fighting_withdrawal && !m.flee
        && combatant.state.tactical_next_attack_penalty == 0
}

fn aggressive_retreat_halves_damage(attacker: &Combatant, defender: &Combatant) -> bool {
    match defender.state.tactical_retreat {
        Some(true) => true,
        Some(false) => attacker.apply_i32(StatIdI32::FlagProjectConfidence, 0) == 0,
        None => false,
    }
}
const REGENSTAT_STACK_CAP: i32 = 8;
const SIX_PATHS_SHIELD_BLOCK_WINDOW: i32 = 5;
const DEFAULT_SHIELD_BLOCK_WINDOW: i32 = 10;

/// A temporal strike rolls to hit but never repeats weapon damage rolls,
/// critical effects, worn armor reduction, knockback, or on-hit triggers.
/// Natural DR still protects against each echo wound.
pub(crate) fn resolve_echo(
    combatants: &mut [Combatant],
    caster: usize,
    echo: &super::magic::ScheduledEcho<super::magic::EchoRoll>,
    distance_ft: f32,
    now: u32,
    rng: &mut impl Rng,
) -> Option<(super::types::AttackEvent, bool)> {
    use super::magic::SpellEventKind;
    use super::types::{AttackEvent, AttackSource};
    let target = echo.target;
    let attacker = &combatants[caster];
    let weapon = match echo.weapon_slot {
        WeaponSlot::Primary => &attacker.sheet.offense.weapon,
        WeaponSlot::Secondary => attacker
            .sheet
            .offense
            .offhand
            .as_ref()
            .map(|offhand| &offhand.weapon)
            .unwrap_or(&attacker.sheet.offense.weapon),
    };
    let attack_penetrates_early = weapon.attack_penetrates_early;
    let range_mod = if attacker.magic.loadout.echo_requires_weapon_range && echo.is_ranged {
        range_modifier_for_weapon_with_scale(weapon, distance_ft, weapon.range_distance_multiplier)
    } else {
        Some(echo.original_roll.range_mod)
    };
    let out_of_range = attacker.magic.loadout.echo_requires_weapon_range
        && ((!echo.is_ranged && distance_ft > weapon.reach_ft.max(attacker.melee_reach_floor_ft))
            || range_mod.is_none());
    if combatants
        .get(target)
        .is_none_or(|defender| defender.state.hp <= 0)
        || (attacker.magic.loadout.echo_requires_living_caster && attacker.state.hp <= 0)
        || out_of_range
    {
        combatants[caster].state.magic.event(SpellEventKind::EchoSkipped, 0, "Echo Strike dissipated: target unavailable or configured caster/range requirement not met");
        return None;
    }
    let trauma = combatants[target].state.trauma_remaining_seconds;
    let weapon_defense_bonus = take_weapon_defense_bonus(&mut combatants[target], echo.is_ranged, trauma);
    let attacker = &combatants[caster];
    let defender = &combatants[target];
    let echo_rules = StatIdI32::FlagRegenstatStyle.bit() | StatIdI32::FlagFallingSunStyle.bit()
        | StatIdI32::FlagPilgrimsPathStyle.bit() | StatIdI32::FlagTwinVigilStyle.bit();
    let attacker_rules = effective_rules(attacker, echo_rules);
    let defender_rules = effective_rules(defender, echo_rules);
    // Only the current attack bonus transfers to an echo; it never rolls weapon damage.
    let base_attack = match echo.weapon_slot {
        WeaponSlot::Primary => Some(attacker.sheet.offense.attack_bonus),
        WeaponSlot::Secondary => attacker.sheet.offense.offhand.as_ref().map(|w| w.attack_bonus),
    };
    let attack_bonus = base_attack.map(|base| attacker.apply_i32(StatIdI32::AttackBonus, base))
        .unwrap_or(echo.original_roll.attack_bonus)
        + if attacker_rules.has(StatIdI32::FlagRegenstatStyle) {
            regenstat_stack_from_state(&attacker.state)
        } else { 0 }
        - fight_defensively_attack_penalty(attacker);
    let attack_falling_sun = attacker_rules.has(StatIdI32::FlagFallingSunStyle);
    let shield = defender.state.shield_intact;
    let sides = defense_die_sides(
        echo.is_ranged,
        defender.state.moved_last_tick,
        shield,
        defender.state.trauma_remaining_seconds > 0
            || defender
                .state
                .magic
                .restricted_defense(defender.magic.talents),
        defender
            .sheet
            .maneuvers
            .offensive_dualwielding_defense_penalty,
    );
    let (attack_die, _) = equipment_roll(20, attack_falling_sun, attack_penetrates_early, rng);
    let stance = stance_defense_bonus(defender, defender_rules.has(StatIdI32::FlagPilgrimsPathStyle))
        + common_defense_bonus(defender)
        + if defender_rules.has(StatIdI32::FlagRegenstatStyle) {
            regenstat_stack_from_state(&defender.state)
        } else {
            0
        }
        - called_shot_defense_penalty(defender);
    let shield_bonus = if shield {
        defender.apply_i32(
            StatIdI32::ShieldDefenseBonus,
            defender.sheet.defense.shield_defense_bonus,
        ) + if echo.is_ranged { 0 } else { 4 }
    } else {
        0
    };
    let (defense_base, shield_bonus) = if echo.is_ranged {
        let dodge = defender.apply_i32(
            StatIdI32::RangedDefenseMod,
            defender.sheet.defense.ranged_defense_mod,
        );
        if dodge != 0 && dodge >= shield_bonus {
            (dodge + stance, 0)
        } else {
            (stance, shield_bonus)
        }
    } else {
        (
            defender.apply_i32(StatIdI32::DefenseMod, defender.sheet.defense.defense_mod)
                + stance
                + movement_melee_defense_bonus(&defender.state),
            shield_bonus,
        )
    };
    let defense_base = defense_base + echo.ordinal as i32 * crate::core::magic::SpellKind::EchoStrike.catalog_entry().echo_rules.as_ref().expect("validated echo rules").defense_per_echo;
    let (defense_die, _, other_defense_die) = roll_defense(
        sides, defender_rules.has(StatIdI32::FlagFallingSunStyle),
        defense_penetrates_early(defender, echo.is_ranged, shield && (!echo.is_ranged || shield_bonus != 0)),
        !echo.is_ranged && defender_rules.has(StatIdI32::FlagTwinVigilStyle), rng,
    );
    let roll = AttackRollBreakdown {
        fumble_rolls: None,
        attack_die,
        defense_die,
        other_defense_die,
        attack_bonus,
        range_mod: range_mod.unwrap_or(0),
        defense_base,
        weapon_defense_bonus,
        shield_defense_bonus: shield_bonus,
        attack_total: attack_die + attack_bonus + range_mod.unwrap_or(0),
        defense_total: defense_die + defense_base + weapon_defense_bonus + shield_bonus,
    };
    let mut hit = roll.attack_total >= roll.defense_total;
    // Prescience is magical avoidance, so its save still applies.
    if hit && echo.is_ranged && defender.sheet.defense.prescience {
        let passive = penetrating_roll(20, rng)
            + defender.apply_i32(StatIdI32::DefenseMod, defender.sheet.defense.defense_mod)
            + stance;
        hit = !feat_of_agility_succeeds(defender, roll.attack_total - passive, rng);
    }
    let precognition_triggered = hit
        && !echo.is_ranged
        && defender.sheet.defense.precognition
        && defender.state.has_escape_space()
        && feat_of_agility_succeeds(defender, roll.attack_total - roll.defense_total, rng);
    let raw_damage = if !hit {
        0
    } else if precognition_triggered {
        echo.damage / 2
    } else {
        echo.damage
    };
    let natural_dr = defender.spell_damage_reduction(false);
    let effective_dr = combatants[target].dr_for_wound(raw_damage, natural_dr, false, now);
    let damage = (raw_damage - effective_dr).max(0);
    combatants[target].state.aggressive_defense_pending = false;
    if hit {
        if !combatants[target].sheet.vitals.infinite_hp {
            combatants[target].state.hp -= damage;
        }
        combatants[target].interrupt_spell(now);
    }
    let trauma_seconds = if damage > 0 {
        maybe_apply_trauma(combatants, target, damage, rng)
    } else {
        None
    };
    Some((
        AttackEvent {
            source: AttackSource::EchoStrike,
            damage_source: DamageSource::Spell { name: "Echo Strike".into() },
            called_shot: false,
            hit,
            shield_block: false,
            damage,
            shield_damage: 0,
            knockback_ft: 0.0,
            hold_at_bay: false,
            is_charge: false,
            is_aggressive: false,
            weapon_slot: echo.weapon_slot,
            use_jab: false,
            is_ranged: echo.is_ranged,
            assassination: None,
            trauma_applied: trauma_seconds.is_some(),
            trauma_seconds,
            roll,
            damage_breakdown: hit.then_some(DamageBreakdown {
                rolled_damage: 0,
                strength_damage: 0,
                raw_damage,
                armor_dr: natural_dr,
                armor_penetration: 0,
                effective_armor_dr: effective_dr,
                final_damage: damage,
            }),
            shield_damage_breakdown: None,
            defender_hp_after: combatants[target].state.hp,
            critical: None,
        },
        precognition_triggered,
    ))
}
const TWELVE_PATHS_DAMAGE_PENALTY: i32 = 3;

fn reaper_extra_dice_multiplier(
    attacker_rules: CombatFlags,
    weapon: Option<&super::types::WeaponProfile>,
) -> i32 {
    if attacker_rules.has(StatIdI32::FlagReaperOfTermonStyle)
        && weapon.is_some_and(|weapon| {
            matches!(
                weapon.name.to_ascii_lowercase().as_str(),
                "scythe" | "sickle"
            )
        })
    {
        2
    } else {
        1
    }
}

fn impact_armor(defender: &Combatant, penetration: i32, attacker_rules: CombatFlags) -> (i32, i32, bool, i32) {
    (defender.apply_i32(StatIdI32::ArmorDr, defender.sheet.defense.armor_dr),
     defender.apply_i32(StatIdI32::NaturalDr, defender.sheet.defense.natural_dr),
     defender.sheet.defense.armor_is_heavy, style_armor_penetration(attacker_rules, defender, penetration))
}

fn style_armor_penetration(attacker_rules: CombatFlags, defender: &Combatant, base: i32) -> i32 {
    if attacker_rules.has(StatIdI32::FlagOnePathCrushingStyle)
        && !defender.sheet.defense.armor_is_heavy
        && !(defender.combat_flag_active(StatIdI32::FlagNpcCombatant)
            && defender.apply_i32(StatIdI32::ArmorDr, defender.sheet.defense.armor_dr) >= 5)
    {
        return 0;
    }
    base
}

/// An immediate style strike does not reschedule either regular attack clock.
pub(crate) fn resolve_style_strike(
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    slot: WeaponSlot,
    distance_ft: f32,
    now: f32,
    rng: &mut impl Rng,
) -> Option<CounterAttackOutcome> {
    let attacker = &combatants[attacker_idx];
    if !attacker.magic_can_attack(slot, now)
        || attacker.state.hp <= 0
        || attacker.state.trauma_remaining_seconds > 0
        || attacker.sheet.maneuvers.passive
        || combatants[defender_idx].state.hp <= 0
    {
        return None;
    }
    let profile = attack_profile_for_slot(attacker, slot)?;
    let reach = attacker
        .apply_f32(StatIdF32::WeaponReach, profile.weapon.reach_ft)
        .max(attacker.melee_reach_floor_ft.max(0.5));
    if distance_ft > reach {
        return None;
    }
    Some(resolve_counter_attack(
        combatants,
        attacker_idx,
        defender_idx,
        now,
        slot,
        true,
        false,
        true,
        false,
        false,
        1,
        rng,
    ))
}

pub(crate) fn resolve_style_strike_chain(
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    slot: WeaponSlot,
    distance_ft: f32,
    now: f32,
    rng: &mut impl Rng,
) -> Vec<CounterAttackOutcome> {
    let Some(first) = resolve_style_strike(
        combatants,
        attacker_idx,
        defender_idx,
        slot,
        distance_ft,
        now,
        rng,
    ) else {
        return Vec::new();
    };
    let mut extra = resolve_style_replies(
        combatants, None, Some(&first), distance_ft, now, rng,
    );
    let mut results = vec![first];
    results.append(&mut extra);
    results
}

fn style_reply(actors: &[Combatant], strike: &CounterAttackOutcome) -> Option<(usize, usize, WeaponSlot)> {
    if strike.hit || strike.is_ranged {
        return None;
    }
    let parrier = strike.defender_idx;
    let slot = if strike.roll.both_defenses_win() {
        WeaponSlot::Primary
    } else if actors[parrier].combat_flag_active(StatIdI32::FlagLeftHandOfEvoniaStyle) {
        WeaponSlot::Secondary
    } else {
        return None;
    };
    Some((parrier, strike.attacker_idx, slot))
}

fn resolve_style_replies(
    combatants: &mut [Combatant],
    extra_parry: Option<(usize, usize, WeaponSlot)>,
    normal_counter: Option<&CounterAttackOutcome>,
    mut distance_ft: f32,
    now: f32,
    rng: &mut impl Rng,
) -> Vec<CounterAttackOutcome> {
    let mut pending = std::collections::VecDeque::new();
    if let Some(counter) = normal_counter {
        distance_ft += counter.knockback_ft;
        pending.extend(style_reply(combatants, counter));
    }
    pending.extend(extra_parry);
    let mut outcomes = Vec::new();
    while let Some((parrier, opponent, slot)) = pending.pop_front() {
        if let Some(counter) = resolve_style_strike(
            combatants,
            parrier,
            opponent,
            slot,
            distance_ft,
            now,
            rng,
        ) {
            distance_ft += counter.knockback_ft;
            pending.extend(style_reply(combatants, &counter));
            outcomes.push(counter);
            // Bound instantaneous exchanges between two effectively unhittable parriers.
            if outcomes.len() >= 256 { break; }
        }
    }
    outcomes
}

struct AttackProfile {
    weapon: Arc<super::types::WeaponProfile>,
    attack_bonus: i32,
    strength_damage: i32,
    ideal_self_damage: i32,
    armor_penetration: i32,
    use_jab: bool,
    damage_penalty: i32,
}

fn attack_profile_for_slot(attacker: &Combatant, slot: WeaponSlot) -> Option<AttackProfile> {
    if slot == WeaponSlot::Primary && attacker.state.active_effects.is_empty() {
        if let Some(p) = &attacker.state.prepared {
            let weapon = &attacker.sheet.offense.weapon;
            let ideal_self_damage = attacker.ideal_self_bonuses().damage;
            return Some(AttackProfile {
                weapon: weapon.clone(), attack_bonus: p.attack + attacker.intimidation_penalty(),
                ideal_self_damage,
                strength_damage: p.strength + ideal_self_damage + if !attacker.state.shield_intact && p.lost_shield_penalty {
                    TWELVE_PATHS_DAMAGE_PENALTY
                } else { 0 },
                armor_penetration: p.penetration, use_jab: weapon.use_jab,
                damage_penalty: 0,
            });
        }
    }
    match slot {
        WeaponSlot::Primary => Some(AttackProfile {
            ideal_self_damage: attacker.ideal_self_bonuses().damage,
            weapon: attacker.sheet.offense.weapon.clone(),
            attack_bonus: attacker
                .apply_i32(StatIdI32::AttackBonus, attacker.sheet.offense.attack_bonus),
            strength_damage: attacker.strength_damage_for_slot(
                WeaponSlot::Primary,
                attacker.sheet.offense.strength_damage,
            ) + if !attacker.state.shield_intact
                && effective_rules(attacker, StatIdI32::FlagLargeSwordShieldStyle.bit()).has(StatIdI32::FlagLargeSwordShieldStyle)
            {
                TWELVE_PATHS_DAMAGE_PENALTY
            } else {
                0
            },
            armor_penetration: attacker.apply_i32(
                StatIdI32::ArmorPenetration,
                attacker.sheet.offense.weapon.armor_penetration,
            ),
            use_jab: attacker.sheet.offense.weapon.use_jab,
            damage_penalty: 0,
        }),
        WeaponSlot::Secondary => {
            attacker
                .sheet
                .offense
                .offhand
                .as_ref()
                .map(|offhand| AttackProfile {
                    ideal_self_damage: attacker.ideal_self_bonuses().damage,
                    weapon: offhand.weapon.clone(),
                    attack_bonus: attacker.apply_i32(StatIdI32::AttackBonus, offhand.attack_bonus),
                    strength_damage: attacker
                        .strength_damage_for_slot(WeaponSlot::Secondary, offhand.strength_damage),
                    armor_penetration: attacker.apply_i32(
                        StatIdI32::ArmorPenetration,
                        offhand.weapon.armor_penetration,
                    ),
                    use_jab: offhand.weapon.use_jab,
                    damage_penalty: if attacker.combat_flag_active(StatIdI32::FlagLeftHandOfEvoniaStyle)
                    {
                        0
                    } else {
                        attacker.sheet.maneuvers.dualwield_offhand_damage_penalty
                    },
                })
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AttackStateSnapshot {
    pub next_attack_time_primary: Option<f32>,
    pub next_attack_time_secondary: Option<f32>,
    pub trauma_remaining_seconds: i32,
    shield_intact: bool,
    moved_last_tick: bool,
    regenstat_stacks: i32,
    movement_melee_bonus: i32,
    movement_ranged_distance: f32,
    deceptive_defender_seen_attacker: bool,
}
impl AttackStateSnapshot {
    pub fn capture(combatant: &Combatant, opponent_idx: usize) -> Self {
        let state = &combatant.state;
        let (movement_melee_bonus, movement_ranged_distance) = state.movement_spell_defense();
        Self {
            next_attack_time_primary: state.next_attack_time_primary,
            next_attack_time_secondary: state.next_attack_time_secondary,
            trauma_remaining_seconds: state.trauma_remaining_seconds,
            shield_intact: state.shield_intact,
            moved_last_tick: state.moved_last_tick,
            regenstat_stacks: state.regenstat_stacks,
            movement_melee_bonus,
            movement_ranged_distance,
            deceptive_defender_seen_attacker: combatant.sheet.maneuvers.called_shot_deceptive_defender
                && state.has_seen_attacker(opponent_idx),
        }
    }
    fn movement_defense_bonus(&self) -> i32 { self.movement_melee_bonus }

}

/// Read the live spent flag even for simultaneous attacks. Two defense rolls in
/// the same round cannot both spend the same bonus.
fn take_weapon_defense_bonus(defender: &mut Combatant, is_ranged: bool, trauma: i32) -> i32 {
    if is_ranged {
        return 0;
    }
    if defender.sheet.offense.weapon.defense_bonus_always {
        return 4;
    }
    if defender.state.conditional_weapon_defense_ready(&defender.sheet, trauma) {
        defender.state.weapon_defense_spent = true;
        return 4;
    }
    0
}

pub(crate) struct CombatRoundSnapshot([(usize, AttackStateSnapshot); 2]);
impl CombatRoundSnapshot {
    pub fn capture(combatants: &[Combatant], a: usize, b: usize) -> Self {
        Self([
            (a, AttackStateSnapshot::capture(&combatants[a], b)),
            (b, AttackStateSnapshot::capture(&combatants[b], a)),
        ])
    }
    pub fn get(&self, idx: usize) -> Option<&AttackStateSnapshot> {
        self.0
            .iter()
            .find(|(index, _)| *index == idx)
            .map(|(_, state)| state)
    }
}

fn regenstat_stack_from_state(state: &CombatantState) -> i32 {
    state.regenstat_stacks.clamp(0, REGENSTAT_STACK_CAP)
}

fn regenstat_active(combatants: &[Combatant], idx: usize) -> bool {
    combatants[idx].combat_flag_active(StatIdI32::FlagRegenstatStyle)
}

pub(crate) fn preview_attack_bonus(combatant: &Combatant, slot: WeaponSlot) -> i32 {
    attack_profile_for_slot(combatant, slot).map_or(0, |profile|
        standard_attack_bonus(combatant, &profile))
}

fn standard_attack_bonus(combatant: &Combatant, profile: &AttackProfile) -> i32 {
    profile.attack_bonus - fight_defensively_attack_penalty(combatant)
        + profile.weapon.ranged_styles.attack_bonus()
        - if combatant.state.whistling_wind_running || combatant.state.whistling_wind_next_attack_penalty { 4 } else { 0 }
}

fn attack_damage_bonus(profile: &AttackProfile, is_ranged: bool) -> i32 {
    if is_ranged && profile.weapon.uses_projectiles {
        profile.weapon.material_damage_bonus + profile.ideal_self_damage
    } else {
        profile.strength_damage
    }
}

pub(crate) fn preview_damage_bonus(combatant: &Combatant, slot: WeaponSlot, is_ranged: bool) -> i32 {
    attack_profile_for_slot(combatant, slot).map_or(0, |profile| attack_damage_bonus(&profile, is_ranged))
}

pub(crate) fn persistent_defense_bonus(combatant: &Combatant) -> i32 {
    if combatant.combat_flag_active(StatIdI32::FlagPilgrimsPathStyle) { 4 } else { 0 }
}

pub(crate) struct DefensePreview {
    pub melee_bonus: i32,
    pub ranged_bonus: i32,
    pub ranged_uses_shield: bool,
    pub melee_die: i32,
    pub ranged_stationary_die: i32,
    pub ranged_moving_die: i32,
}

fn base_defense_modifier(combatant: &Combatant, ranged: bool) -> i32 {
    let (stat, base) = if ranged {
        (StatIdI32::RangedDefenseMod, combatant.sheet.defense.ranged_defense_mod)
    } else {
        (StatIdI32::DefenseMod, combatant.sheet.defense.defense_mod)
    };
    combatant.apply_i32(stat, base) - called_shot_defense_penalty(combatant)
}

fn ranged_defense_choice(dodge: i32, shield: i32, shield_active: bool, stance: i32) -> (i32, i32, bool) {
    if dodge != 0 && dodge >= shield {
        (dodge + stance, 0, false)
    } else {
        (stance, shield, shield_active)
    }
}

pub(crate) fn preview_defense(combatant: &Combatant) -> DefensePreview {
    let situational = fight_defensively_defense_bonus(combatant) + common_defense_bonus(combatant);
    let dice = |ranged, moved| defense_die_sides(ranged, moved, combatant.state.shield_intact,
        combatant.state.trauma_remaining_seconds > 0 || combatant.state.magic.restricted_defense(combatant.magic.talents),
        combatant.sheet.maneuvers.offensive_dualwielding_defense_penalty);
    let shield = if combatant.state.shield_intact {
        combatant.apply_i32(StatIdI32::ShieldDefenseBonus, combatant.sheet.defense.shield_defense_bonus)
    } else { 0 };
    let (base, shield, ranged_uses_shield) = ranged_defense_choice(base_defense_modifier(combatant, true),
        shield, combatant.state.shield_intact, situational);
    DefensePreview {
        melee_bonus: base_defense_modifier(combatant, false) + situational,
        ranged_bonus: base + shield,
        ranged_uses_shield,
        melee_die: dice(false, false),
        ranged_stationary_die: dice(true, false),
        ranged_moving_die: dice(true, true),
    }
}

pub(crate) fn fight_defensively_attack_penalty(combatant: &Combatant) -> i32 {
    if combatant.sheet.maneuvers.fight_defensively {
        combatant
            .sheet
            .maneuvers
            .fight_defensively_attack_penalty
            .max(0)
    } else {
        0
    }
}

fn common_defense_bonus(combatant: &Combatant) -> i32 {
    combatant.sheet.maneuvers.mounted_combat.defense_bonus(combatant.sheet.maneuvers.mounted)
        + combatant.apply_i32(StatIdI32::AllDefenseBonus, 0)
}

fn fight_defensively_defense_bonus(combatant: &Combatant) -> i32 {
    stance_defense_bonus(combatant, combatant.combat_flag_active(StatIdI32::FlagPilgrimsPathStyle))
}

fn stance_defense_bonus(combatant: &Combatant, pilgrims_path: bool) -> i32 {
    let stance_bonus = if combatant.sheet.maneuvers.fight_defensively {
        combatant
            .sheet
            .maneuvers
            .fight_defensively_defense_bonus
            .max(0)
    } else {
        0
    };
    stance_bonus
        - if combatant.state.aggressive_defense_pending { 2 } else { 0 }
        + combatant
            .state
            .magic
            .defense_penalty(combatant.magic.talents)
        + combatant.state.tactical_give_ground_defense_bonus.max(0)
        + if pilgrims_path { 4 } else { 0 }
}

fn called_shot_active(combatant: &Combatant) -> bool {
    combatant.sheet.maneuvers.called_shot
}

fn called_shot_defense_penalty(combatant: &Combatant) -> i32 {
    if called_shot_active(combatant) {
        combatant.sheet.maneuvers.called_shot_defense_penalty.max(0)
    } else {
        0
    }
}

fn movement_melee_defense_bonus(state: &CombatantState) -> i32 { state.movement_spell_defense().0 }

fn update_regenstat_on_exchange(
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    hit: bool,
) {
    let attacker_active = regenstat_active(combatants, attacker_idx);
    let defender_active = regenstat_active(combatants, defender_idx);
    if attacker_active {
        if hit {
            combatants[attacker_idx].state.regenstat_stacks =
                (combatants[attacker_idx].state.regenstat_stacks + 1).min(REGENSTAT_STACK_CAP);
        } else {
            combatants[attacker_idx].state.regenstat_stacks = 0;
        }
    }
    if defender_active {
        if hit {
            combatants[defender_idx].state.regenstat_stacks = 0;
        } else {
            combatants[defender_idx].state.regenstat_stacks =
                (combatants[defender_idx].state.regenstat_stacks + 1).min(REGENSTAT_STACK_CAP);
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ImpactTotals {
    pub direct: Option<(i32, i32)>,
    pub armor_prevented: u32,
    pub shield_prevented: u32,
    pub shield_broken: bool,
}

impl ImpactTotals {
    fn direct(raw: i32, armor: i32) -> Self {
        Self { direct: Some((raw, (raw - armor).max(0))),
            armor_prevented: raw.max(0).min(armor.max(0)) as u32, ..Self::default() }
    }

    fn shield(raw: i32, armor: i32, shield: i32, broken: bool) -> Self {
        let shield = raw.max(0).min(shield.max(0));
        Self { direct: None, armor_prevented: (raw.max(0) - shield).min(armor.max(0)) as u32,
            shield_prevented: shield as u32, shield_broken: broken }
    }
}

pub(crate) struct AttackOutcome {
    pub(super) impact: ImpactTotals,
    pub is_aggressive: bool,
    pub(super) damage_source: ImpactSource,
    pub(super) attacker_idx: usize,
    pub(super) defender_idx: usize,
    pub(super) knockback_ft: f32,
    pub(super) hit: bool,
    pub(super) shield_block: bool,
    pub(super) damage: i32,
    pub(super) shield_damage: i32,
    pub(super) hold_at_bay: bool,
    pub(super) weapon_slot: WeaponSlot,
    pub(super) use_jab: bool,
    pub(super) is_ranged: bool,
    pub(super) assassination: Option<AssassinationEffect>,
    pub(super) trauma_applied: bool,
    pub(super) trauma_seconds: Option<i32>,
    pub(super) roll: AttackRollBreakdown,
    pub(super) damage_breakdown: Option<DamageBreakdown>,
    pub(super) shield_damage_breakdown: Option<ShieldDamageBreakdown>,
    pub(super) defender_hp_after: i32,
    pub(super) critical: Option<CriticalHit>,
    pub(super) precognition_triggered: bool,
    pub(super) counter_attack: Option<CounterAttackOutcome>,
    pub(super) additional_counters: Vec<CounterAttackOutcome>,
}

pub(crate) struct CounterAttackOutcome {
    pub(super) impact: ImpactTotals,
    pub(super) damage_source: ImpactSource,
    pub(super) attacker_idx: usize,
    pub(super) defender_idx: usize,
    pub(super) knockback_ft: f32,
    pub(super) hit: bool,
    pub(super) shield_block: bool,
    pub(super) damage: i32,
    pub(super) shield_damage: i32,
    pub(super) weapon_slot: WeaponSlot,
    pub(super) use_jab: bool,
    pub(super) is_ranged: bool,
    pub(super) assassination: Option<AssassinationEffect>,
    pub(super) trauma_applied: bool,
    pub(super) trauma_seconds: Option<i32>,
    pub(super) roll: AttackRollBreakdown,
    pub(super) damage_breakdown: Option<DamageBreakdown>,
    pub(super) shield_damage_breakdown: Option<ShieldDamageBreakdown>,
    pub(super) defender_hp_after: i32,
    pub(super) critical: Option<CriticalHit>,
    pub(super) precognition_triggered: bool,
}

pub(crate) struct KnockAsideOutcome {
    pub(super) success: bool,
    pub(super) roll: KnockAsideRollBreakdown,
}

pub(crate) fn defense_die_sides(
    is_ranged: bool,
    defender_moved_last_tick: bool,
    has_shield: bool,
    trauma_incapacitated: bool,
    offensive_dualwielding: bool,
) -> i32 {
    if trauma_incapacitated {
        return 8;
    }
    if !is_ranged && offensive_dualwielding {
        return 10;
    }
    if is_ranged {
        if has_shield {
            20
        } else if defender_moved_last_tick {
            20
        } else {
            12
        }
    } else {
        20
    }
}

static TRAUMA_DICE: std::sync::LazyLock<DamageExprCache> = std::sync::LazyLock::new(|| DamageExprCache::new("5d6p"));
static EYESMITE_DICE: std::sync::LazyLock<DamageExprCache> = std::sync::LazyLock::new(|| DamageExprCache::new("2d4p"));

fn roll_die(sides: i32, rng: &mut impl Rng) -> i32 {
    crate::core::rules::bounded_die(sides, rng)
}

pub(crate) fn penetration_threshold(sides: i32, falling_sun: bool, masterwork: bool) -> i32 {
    (sides - i32::from(falling_sun && sides == 20) - i32::from(masterwork)).max(2)
}

pub(super) fn equipment_roll(sides: i32, falling_sun: bool, masterwork: bool, rng: &mut impl Rng) -> (i32, i32) {
    let threshold = penetration_threshold(sides, falling_sun, masterwork);
    if sides <= 1 { return (sides.max(0), sides.max(0)); }
    let first = roll_die(sides, rng);
    let mut total = first;
    let mut face = first;
    while face >= threshold {
        face = roll_die(sides, rng);
        total += face - 1;
    }
    (total, first)
}

/// Roll the dice only. One-shot bonuses are spent once per incoming attack.
/// Keep the natural face paired with its full penetrating result.
pub(super) fn roll_defense(
    sides: i32,
    falling_sun: bool,
    masterwork: bool,
    twin_vigil: bool,
    rng: &mut impl Rng,
) -> (i32, i32, Option<i32>) {
    let first = equipment_roll(sides, falling_sun, masterwork, rng);
    if !twin_vigil {
        return (first.0, first.1, None);
    }
    let second = equipment_roll(sides, falling_sun, masterwork, rng);
    let (best, other) = if second > first { (second, first) } else { (first, second) };
    (best.0, best.1, Some(other.0))
}

pub(crate) fn defense_penetrates_early(defender: &Combatant, ranged: bool, using_shield: bool) -> bool {
    (!ranged && defender.sheet.defense.weapon_penetrates_early)
        || (using_shield && defender.sheet.defense.shield_penetrates_early)
}

fn fumble_choice(first: i32, enabled: bool, rng: &mut impl Rng) -> Option<[u16; 2]> {
    (first == 1 && enabled).then(|| {
        let a = roll_die(1000, rng) as u16;
        let b = roll_die(1000, rng) as u16;
        [a.min(b), a.max(b)]
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CriticalEffect {
    pub severity: i32,
    pub extra_dice: i32,
    pub speed_reset: bool,
    pub auto_trauma: bool,
    pub instant_kill: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CriticalTrigger {
    None,
    Standard,
    RoseOfArach,
}

impl CriticalTrigger {
    fn for_attack(standard: bool, rose_of_arach: bool, margin: i32) -> Self {
        if standard {
            Self::Standard
        } else if rose_of_arach && margin >= 20 {
            Self::RoseOfArach
        } else {
            Self::None
        }
    }

    fn effect(self, severity: i32) -> CriticalEffect {
        let severity = if self == Self::RoseOfArach { severity.min(40) } else { severity };
        critical_effect_for(severity)
    }
}

pub(crate) fn critical_effect_for(severity: i32) -> CriticalEffect {
    let severity = severity.max(1);
    match severity {
        1..=10 => CriticalEffect {
            severity,
            extra_dice: 1,
            speed_reset: false,
            auto_trauma: false,
            instant_kill: false,
        },
        11..=20 => CriticalEffect {
            severity,
            extra_dice: 2,
            speed_reset: false,
            auto_trauma: false,
            instant_kill: false,
        },
        21..=30 => CriticalEffect {
            severity,
            extra_dice: 3,
            speed_reset: true,
            auto_trauma: false,
            instant_kill: false,
        },
        31..=40 => CriticalEffect {
            severity,
            extra_dice: 4,
            speed_reset: false,
            auto_trauma: true,
            instant_kill: false,
        },
        _ => CriticalEffect {
            severity,
            extra_dice: 0,
            speed_reset: false,
            auto_trauma: false,
            instant_kill: true,
        },
    }
}

fn apply_ancillary_critical_immunity(effect: CriticalEffect, immune: bool) -> CriticalEffect {
    if !immune {
        return effect;
    }
    CriticalEffect {
        speed_reset: false,
        auto_trauma: false,
        ..effect
    }
}

fn parse_damage_dice(
    expr: &str,
    force_nonpenetrating: bool,
    d6_penetration_triggers: Option<&[i32]>,
    penetrate_on_max_minus_one: bool,
) -> Vec<DamageDie> {
    let cleaned = clean_damage_expr(expr).to_ascii_lowercase();
    let chars: Vec<char> = cleaned.chars().collect();
    let mut dice: Vec<DamageDie> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let mut count = 0;
            while i < chars.len() && chars[i].is_ascii_digit() {
                count = count * 10 + chars[i].to_digit(10).unwrap_or(0) as i32;
                i += 1;
            }
            if i < chars.len() && chars[i] == 'd' {
                i += 1;
                let mut sides = 0;
                let mut has_sides = false;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    sides = sides * 10 + chars[i].to_digit(10).unwrap_or(0) as i32;
                    has_sides = true;
                    i += 1;
                }
                if has_sides && sides > 0 {
                    let mut penetrating = i < chars.len() && chars[i] == 'p';
                    let mut die_penetrate_on_max_minus_one =
                        penetrating && penetrate_on_max_minus_one;
                    let mut penetration_triggers = if penetrating
                        && sides == 6
                        && d6_penetration_triggers == Some(CURSE_OF_AXE_D6_TRIGGERS)
                    {
                        Some(CURSE_OF_AXE_D6_TRIGGERS)
                    } else {
                        None
                    };
                    if force_nonpenetrating {
                        penetrating = false;
                        penetration_triggers = None;
                        die_penetrate_on_max_minus_one = false;
                    }
                    for _ in 0..count.max(1) {
                        dice.push(DamageDie {
                            sides,
                            penetrating,
                            penetration_triggers,
                            penetrate_on_max_minus_one: die_penetrate_on_max_minus_one,
                        });
                    }
                }
                if i < chars.len() && chars[i] == 'p' {
                    i += 1;
                }
                continue;
            }
            continue;
        }
        if chars[i] == 'd' {
            i += 1;
            let mut sides = 0;
            let mut has_sides = false;
            while i < chars.len() && chars[i].is_ascii_digit() {
                sides = sides * 10 + chars[i].to_digit(10).unwrap_or(0) as i32;
                has_sides = true;
                i += 1;
            }
            if has_sides && sides > 0 {
                let mut penetrating = i < chars.len() && chars[i] == 'p';
                let mut die_penetrate_on_max_minus_one = penetrating && penetrate_on_max_minus_one;
                let mut penetration_triggers = if penetrating
                    && sides == 6
                    && d6_penetration_triggers == Some(CURSE_OF_AXE_D6_TRIGGERS)
                {
                    Some(CURSE_OF_AXE_D6_TRIGGERS)
                } else {
                    None
                };
                if force_nonpenetrating {
                    penetrating = false;
                    penetration_triggers = None;
                    die_penetrate_on_max_minus_one = false;
                }
                dice.push(DamageDie {
                    sides,
                    penetrating,
                    penetration_triggers,
                    penetrate_on_max_minus_one: die_penetrate_on_max_minus_one,
                });
            }
            if i < chars.len() && chars[i] == 'p' {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    // Stable sorting preserves the original roll order among equally sized dice.
    dice.sort_by_key(|die| die.sides);
    dice
}

pub(crate) fn extra_damage_dice_sequence(
    expr: &str,
    dice: i32,
    force_nonpenetrating: bool,
) -> Vec<DamageDie> {
    if dice <= 0 {
        return Vec::new();
    }
    let pool = parse_damage_dice(expr, force_nonpenetrating, None, false);
    extra_damage_dice_sequence_from_cache(&pool, dice, force_nonpenetrating)
}

fn extra_damage_dice_sequence_from_cache(
    pool: &[DamageDie],
    dice: i32,
    force_nonpenetrating: bool,
) -> Vec<DamageDie> {
    extra_damage_dice_iter(pool, dice, force_nonpenetrating).collect()
}

fn extra_damage_dice_iter(
    pool: &[DamageDie],
    dice: i32,
    force_nonpenetrating: bool,
) -> impl Iterator<Item = DamageDie> + '_ {
    pool.iter().copied().cycle().take(dice.max(0) as usize).map(move |mut die| {
        if force_nonpenetrating {
            die.penetrating = false;
            die.penetration_triggers = None;
            die.penetrate_on_max_minus_one = false;
        }
        die
    })
}

fn average_damage_cache_rounded_down(cache: &DamageExprCache, nonpenetrating: bool) -> i32 {
    cache.expected(nonpenetrating).floor() as i32
}

fn expected_damage_die(die: DamageDie) -> f64 {
    let sides = die.sides.max(0) as f64;
    if sides <= 0.0 {
        return 0.0;
    }
    let standard = (sides + 1.0) / 2.0;
    let trigger_count = if !die.penetrating {
        0
    } else if die.penetrate_on_max_minus_one {
        2
    } else if let Some(triggers) = die.penetration_triggers {
        triggers
            .iter()
            .filter(|roll| (1..=die.sides).contains(roll))
            .count()
    } else {
        1
    };
    if trigger_count == 0 {
        return standard;
    }
    let penetration_chance = (trigger_count as f64).min(sides) / sides;
    if penetration_chance >= 1.0 {
        return standard;
    }
    let continuation_average = ((sides - 1.0) / 2.0) / (1.0 - penetration_chance);
    standard + penetration_chance * continuation_average
}

fn average_extra_damage_rounded_down(sequence: &[DamageDie]) -> i32 {
    sequence
        .iter()
        .copied()
        .map(expected_damage_die)
        .sum::<f64>()
        .floor() as i32
}

fn roll_extra_damage(
    expr: &str,
    dice: i32,
    force_nonpenetrating: bool,
    average: bool,
    rng: &mut impl Rng,
) -> i32 {
    let sequence = extra_damage_dice_sequence(expr, dice, force_nonpenetrating);
    if average {
        return average_extra_damage_rounded_down(&sequence);
    }
    let mut total = 0;
    for die in sequence {
        total += if die.penetrating && die.penetrate_on_max_minus_one {
            crate::core::rules::penetrating_roll_trigger_set(
                die.sides,
                &[(die.sides - 1).max(1), die.sides],
                rng,
            )
        } else if let Some(triggers) = die.penetration_triggers {
            crate::core::rules::penetrating_roll_trigger_set(die.sides, triggers, rng)
        } else if die.penetrating {
            penetrating_roll(die.sides, rng)
        } else {
            roll_die(die.sides, rng)
        };
    }
    total
}

fn mounted_damage_plan(
    attacker: &Combatant,
    defender: &Combatant,
    weapon: &super::WeaponProfile,
    is_ranged: bool,
) -> MountedDamagePlan {
    if !attacker.sheet.maneuvers.mounted || is_ranged || !weapon.has_weapon || weapon.is_unarmed {
        return MountedDamagePlan::default();
    }
    attacker.sheet.maneuvers.mounted_combat.damage_plan(
        &weapon.name, defender.sheet.defense.is_medium_sized,
    )
}

fn mounted_extra_dice(pool: &[DamageDie], plan: MountedDamagePlan) -> Vec<DamageDie> {
    mounted_extra_dice_iter(pool, plan).collect()
}

fn mounted_extra_dice_iter(pool: &[DamageDie], plan: MountedDamagePlan) -> impl Iterator<Item = DamageDie> + '_ {
    pool.iter().copied().take(if plan.double_base_dice { pool.len() } else { 0 })
        .chain(pool.first().copied().into_iter().cycle().take(plan.extra_smallest))
}

fn format_damage_dice(dice: &[DamageDie]) -> String {
    let mut groups: Vec<(i32, bool, usize)> = Vec::new();
    for die in dice {
        if let Some(group) = groups.iter_mut().find(|g| g.0 == die.sides && g.1 == die.penetrating) {
            group.2 += 1;
        } else {
            groups.push((die.sides, die.penetrating, 1));
        }
    }
    groups.into_iter().map(|(sides, penetrating, count)| {
        format!("{count}d{sides}{}", if penetrating { "p" } else { "" })
    }).collect::<Vec<_>>().join(" + ")
}

/// Weapon dice for the current matchup, before Strength and other flat modifiers.
/// Uses the same mounted plan and bonus dice pool as attack resolution.
pub fn weapon_damage_expression(
    attacker: &Combatant,
    defender: &Combatant,
    weapon: &super::WeaponProfile,
    is_ranged: bool,
    shield: bool,
) -> String {
    let (expr, cache) = if shield {
        match (&weapon.shield_damage_expr, &weapon.shield_damage_expr_cache) {
            (Some(expr), Some(cache)) => (expr.as_str(), cache),
            _ => return "-".into(),
        }
    } else {
        (weapon.damage_expr_for_attack(), weapon.damage_expr_cache_for_attack())
    };
    let nonpenetrating = !shield && (weapon.use_jab || weapon.force_nonpenetrating_damage);
    let plan = mounted_damage_plan(attacker, defender, weapon, is_ranged);
    let pool = parse_damage_dice(expr, nonpenetrating, cache.d6_penetration_triggers(),
        cache.penetrate_on_max_minus_one());
    let mut extra = mounted_extra_dice(&pool, plan);
    let iron_multiplier = if shield { 1 } else { defender.iron_dice_multiplier(weapon.is_iron) };
    if iron_multiplier > 1 {
        extra = extra.into_iter().flat_map(|die| std::iter::repeat_n(die, iron_multiplier as usize)).collect();
        extra.extend(pool.iter().copied().cycle().take(pool.len() * (iron_multiplier - 1) as usize));
    }
    let base = if nonpenetrating { expr.replace(['p', 'P'], "") } else { expr.into() };
    if extra.is_empty() {
        return base;
    }

    // Combine ordinary additive dice into e.g. 7d8p, preserving flat terms once.
    // Keep special expressions (such as "lower of") intact and append their bonus dice.
    let compact = base.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let mut constants = Vec::new();
    let simple = compact.split_inclusive(|c| c == '+' || c == '-');
    let mut sign = '+';
    let mut additive = true;
    for part in simple {
        let term = part.trim_end_matches(['+', '-']);
        if let Ok(value) = term.parse::<i32>() {
            constants.push((sign, value));
        } else if let Some((count, sides)) = term.split_once('d') {
            let sides = sides.strip_suffix('p').unwrap_or(sides);
            additive &= sign == '+' && (count.is_empty() || count.parse::<usize>().is_ok())
                && sides.parse::<i32>().is_ok();
        } else {
            additive = false;
        }
        if let Some(last @ ('+' | '-')) = part.chars().last() { sign = last; }
    }
    if !additive {
        return format!("({base}) + {}", format_damage_dice(&extra));
    }
    let mut dice = pool;
    dice.extend(extra);
    let mut expression = format_damage_dice(&dice);
    for (sign, value) in constants {
        expression.push_str(&format!(" {sign} {value}"));
    }
    expression
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeaponDamageMode {
    #[default]
    Normal,
    CloseHit,
    OpeningEngagement,
}

#[derive(Clone, Debug)]
pub struct WeaponDamageOption {
    pub mode: WeaponDamageMode,
    pub label: String,
    pub expression: String,
}

fn opening_engagement_extra_dice(attacker: &Combatant) -> i32 {
    attacker.apply_i32(StatIdI32::OpeningEngagementExtraDamageDice,
        i32::from(attacker.combat_flag_active(StatIdI32::FlagArmerociPoleStyle))).max(0)
}

/// Available outcomes of the resolved weapon's rules, independent of the macro UI.
pub(crate) fn weapon_roll20_damage_options(
    attacker: &Combatant, defender: &Combatant, slot: WeaponSlot, ranged: bool,
) -> Result<Vec<WeaponDamageOption>, crate::core::rules::DamageExprError> {
    let profile = attack_profile_for_slot(attacker, slot).expect("macro weapon slot");
    let weapon = &profile.weapon;
    let mut options = vec![WeaponDamageOption {
        mode: WeaponDamageMode::Normal,
        label: if weapon.use_jab { "Jab" } else { "Normal weapon damage" }.into(),
        expression: weapon_roll20_damage_expression(attacker, defender, slot, ranged, false)?,
    }];
    if weapon.close_hit_damage_cache_for_attack().is_some() {
        options.push(WeaponDamageOption {
            mode: WeaponDamageMode::CloseHit,
            label: format!("Close hit · margin <{}", weapon.use_close_hit_margin_less_than),
            expression: weapon_roll20_damage_expression(attacker, defender, slot, ranged, true)?,
        });
    }
    let extra_dice = opening_engagement_extra_dice(attacker);
    if !ranged && extra_dice > 0 {
        options.push(WeaponDamageOption {
            mode: WeaponDamageMode::OpeningEngagement,
            label: format!("Opening engagement · +{extra_dice} weapon {}", if extra_dice == 1 { "die" } else { "dice" }),
            expression: weapon_roll20_damage_with_extra_dice(attacker, defender, slot, ranged, false, extra_dice)?,
        });
    }
    Ok(options)
}

/// Roll20 form of the same weapon pool, mounted dice and flat bonuses used in combat.
pub(crate) fn weapon_roll20_damage_expression(
    attacker: &Combatant, defender: &Combatant, slot: WeaponSlot, ranged: bool, close_hit: bool,
) -> Result<String, crate::core::rules::DamageExprError> {
    weapon_roll20_damage_with_extra_dice(attacker, defender, slot, ranged, close_hit, 0)
}

/// The replacement pool and modifiers are resolved once for both combat and Roll20.
struct CloseHitDamage<'a> {
    cache: &'a DamageExprCache,
    nonpenetrating: bool,
    bonus: i32,
}

impl CloseHitDamage<'_> {
    fn roll(&self, rng: &mut impl rand::Rng, average: bool, iron_multiplier: i32) -> i32 {
        let cache = self.cache.with_multiplied_dice(iron_multiplier);
        if average { average_damage_cache_rounded_down(cache, self.nonpenetrating) }
        else { cache.roll(rng, self.nonpenetrating) }
    }

    fn raw_damage(&self, rolled: i32) -> i32 { (rolled + self.bonus).max(0) }

    fn roll20_expression(&self, multiplier: i32) -> Result<String, crate::core::rules::DamageExprError> {
        let mut expression = self.cache.with_multiplied_dice(multiplier).roll20_expression(self.nonpenetrating)?;
        if self.bonus != 0 { expression.push_str(&format!("{:+}", self.bonus)); }
        Ok(expression)
    }
}

fn close_hit_damage(weapon: &super::WeaponProfile, bonus: i32) -> Option<CloseHitDamage<'_>> {
    Some(CloseHitDamage {
        cache: weapon.close_hit_damage_cache_for_attack()?,
        nonpenetrating: weapon.use_jab || weapon.force_nonpenetrating_damage,
        bonus,
    })
}

fn weapon_roll20_damage_with_extra_dice(
    attacker: &Combatant, defender: &Combatant, slot: WeaponSlot, ranged: bool, close_hit: bool, extra_dice: i32,
) -> Result<String, crate::core::rules::DamageExprError> {
    let profile = attack_profile_for_slot(attacker, slot).expect("macro weapon slot");
    let weapon = &profile.weapon;
    let iron_multiplier = defender.iron_dice_multiplier(weapon.is_iron);
    if let Some(damage) = close_hit_damage(weapon, attack_damage_bonus(&profile, ranged) + profile.damage_penalty)
        .filter(|_| close_hit) {
        // Replace the entire pool, including a dedicated two-handed weapon's +3.
        // The profile bonus retains Strength, mastery, material and other modifiers.
        return damage.roll20_expression(iron_multiplier);
    }
    let nonpenetrating = weapon.use_jab || weapon.force_nonpenetrating_damage;
    let cache = weapon.damage_expr_cache_for_attack();
    let pool = parse_damage_dice(weapon.damage_expr_for_attack(), nonpenetrating,
        cache.d6_penetration_triggers(), cache.penetrate_on_max_minus_one());
    let extra = extra_damage_dice_iter(&pool, extra_dice * iron_multiplier, nonpenetrating)
        .map(|die| (die.sides, die.penetrating)).collect::<Vec<_>>();
    let halved = weapon.halves_damage_for_attack() || weapon.halve_damage;
    let mut expression = cache.with_multiplied_dice(iron_multiplier).roll20_with_added_dice(nonpenetrating, if halved { &[] } else { &extra })?;
    for die in mounted_extra_dice_iter(&pool, mounted_damage_plan(attacker, defender, weapon, ranged))
        .flat_map(|die| std::iter::repeat_n(die, iron_multiplier as usize)) {
        let expr = format!("1d{}{}", die.sides, if die.penetrating { "p" } else { "" });
        let cache = if die.penetrate_on_max_minus_one {
            DamageExprCache::new_with_max_minus_one_penetration(&expr)
        } else if let Some(triggers) = die.penetration_triggers {
            DamageExprCache::new_with_d6_penetration_triggers(&expr, triggers)
        } else { DamageExprCache::new(&expr) };
        expression.push_str(&format!("+{}", cache.roll20_expression(nonpenetrating)?));
    }
    let bonus = attack_damage_bonus(&profile, ranged);
    if bonus != 0 { expression.push_str(&format!("{bonus:+}")); }
    if weapon.halves_damage_for_attack() { expression = format!("floor(({expression})/2)"); }
    if weapon.halve_damage { expression = format!("floor(({expression})/2)"); }
    if profile.damage_penalty != 0 { expression.push_str(&format!("{:+}", profile.damage_penalty)); }
    if halved && !extra.is_empty() {
        // Engagement dice are added after Jab/style halving in attack resolution.
        expression.push_str(&format!("+{}", cache.roll20_extra_dice(nonpenetrating, &extra)?));
    }
    Ok(expression)
}

// Add dice, never multiply the weapon's flat term or Strength/mastery/material bonuses.
// Critical extra dice continue to use the original weapon pool.
#[cfg(test)]
fn roll_mounted_weapon_damage(
    weapon: &super::WeaponProfile, plan: MountedDamagePlan, use_jab: bool,
    shield: bool, average: bool, rng: &mut impl Rng,
) -> i32 {
    roll_mounted_weapon_damage_with_multiplier(weapon, plan, use_jab, shield, 1, average, rng)
}

// A worker repeatedly encounters a handful of immutable body, Jab and shield
// expressions. Key by their contents so edited weapons cannot reuse stale dice.
fn mounted_base_pool(expr: &str, nonpenetrating: bool, cache: &DamageExprCache) -> std::rc::Rc<[DamageDie]> {
    struct Entry {
        expr: String,
        nonpenetrating: bool,
        curse: bool,
        expanded: bool,
        dice: std::rc::Rc<[DamageDie]>,
    }
    thread_local! {
        static POOLS: std::cell::RefCell<std::collections::VecDeque<Entry>> = const {
            std::cell::RefCell::new(std::collections::VecDeque::new())
        };
    }
    let curse = cache.d6_penetration_triggers() == Some(CURSE_OF_AXE_D6_TRIGGERS);
    let expanded = cache.penetrate_on_max_minus_one();
    POOLS.with_borrow_mut(|entries| {
        if let Some(entry) = entries.iter().find(|e| e.nonpenetrating == nonpenetrating
            && e.curse == curse && e.expanded == expanded && e.expr == expr) {
            return entry.dice.clone();
        }
        let dice: std::rc::Rc<[_]> = parse_damage_dice(expr, nonpenetrating,
            cache.d6_penetration_triggers(), expanded).into();
        if entries.len() == 16 { entries.pop_front(); }
        entries.push_back(Entry { expr: expr.to_owned(), nonpenetrating, curse, expanded, dice: dice.clone() });
        dice
    })
}

fn roll_mounted_weapon_damage_with_multiplier(
    weapon: &super::WeaponProfile,
    plan: MountedDamagePlan,
    use_jab: bool,
    shield: bool,
    iron_multiplier: i32,
    average: bool,
    rng: &mut impl Rng,
) -> i32 {
    let (expr, cache) = if shield {
        match (&weapon.shield_damage_expr, &weapon.shield_damage_expr_cache) {
            (Some(expr), Some(cache)) => (expr.as_str(), cache),
            _ => return 0,
        }
    } else if use_jab {
        (weapon.damage_expr_for_attack(), weapon.damage_expr_cache_for_attack())
    } else {
        (weapon.damage_expr.as_str(), &weapon.damage_expr_cache)
    };
    let nonpenetrating = !shield && (use_jab || weapon.force_nonpenetrating_damage);
    let iron_multiplier = iron_multiplier.max(1) as usize;
    let cache = cache.with_multiplied_dice(iron_multiplier as i32);
    if !plan.double_base_dice && plan.extra_smallest == 0 {
        return if average { average_damage_cache_rounded_down(cache, nonpenetrating) }
            else { cache.roll(rng, nonpenetrating) };
    }
    let pool = mounted_base_pool(expr, nonpenetrating, cache);
    let extra = mounted_extra_dice_iter(&pool, plan)
        .flat_map(|die| std::iter::repeat_n(die, iron_multiplier));
    if average {
        return (cache.expected(nonpenetrating)
            + extra.map(expected_damage_die).sum::<f64>()).floor() as i32;
    }
    let mut result = cache.roll(rng, nonpenetrating);
    for die in extra {
        result += if die.penetrating && die.penetrate_on_max_minus_one {
            crate::core::rules::penetrating_roll_trigger_set(
                die.sides, &[(die.sides - 1).max(1), die.sides], rng)
        } else if let Some(triggers) = die.penetration_triggers {
            crate::core::rules::penetrating_roll_trigger_set(die.sides, triggers, rng)
        } else if die.penetrating {
            penetrating_roll(die.sides, rng)
        } else {
            roll_die(die.sides, rng)
        };
    }
    result
}

fn shield_block_raw_damage(
    weapon: &super::WeaponProfile,
    mounted_plan: MountedDamagePlan,
    strength_damage: i32,
    damage_penalty: i32,
    damage_multiplier: i32,
    average: bool,
    rng: &mut impl Rng,
) -> (i32, i32) {
    let Some(_) = weapon.shield_damage_expr_cache.as_ref() else {
        return (0, 0);
    };
    let rolled_damage = roll_mounted_weapon_damage_with_multiplier(weapon, mounted_plan, false, true, 1, average, rng);
    let mut raw = rolled_damage + strength_damage;
    if weapon.halve_damage {
        raw /= 2;
    }
    raw += damage_penalty;
    if raw < 0 {
        raw = 0;
    }
    raw = raw.saturating_mul(damage_multiplier.max(1));
    (rolled_damage, raw)
}

fn cached_damage_dice<'a>(
    cache: &'a mut WeaponCache,
    weapon: &super::types::WeaponProfile,
    use_jab: bool,
) -> &'a [DamageDie] {
    let slot = if use_jab {
        &mut cache.jab_damage_dice
    } else {
        &mut cache.damage_dice
    };
    if slot.is_none() {
        let expr = if use_jab {
            weapon
                .jab_special_expr
                .as_deref()
                .unwrap_or(weapon.damage_expr.as_str())
        } else {
            weapon.damage_expr.as_str()
        };
        *slot = Some(parse_damage_dice(
            expr,
            false,
            weapon.damage_expr_cache.d6_penetration_triggers(),
            weapon.damage_expr_cache.penetrate_on_max_minus_one(),
        ));
    }
    slot.as_deref().unwrap_or(&[])
}

fn roll_extra_damage_cached(
    cache: &mut WeaponCache,
    weapon: &super::types::WeaponProfile,
    use_jab: bool,
    dice: i32,
    force_nonpenetrating: bool,
    average: bool,
    rng: &mut impl Rng,
) -> i32 {
    let pool = cached_damage_dice(cache, weapon, use_jab);
    let sequence = extra_damage_dice_iter(pool, dice, force_nonpenetrating);
    if average {
        return sequence.map(expected_damage_die).sum::<f64>().floor() as i32;
    }
    let mut total = 0;
    for die in sequence {
        let value = if die.penetrating && die.penetrate_on_max_minus_one {
            crate::core::rules::penetrating_roll_trigger_set(
                die.sides,
                &[(die.sides - 1).max(1), die.sides],
                rng,
            )
        } else if let Some(triggers) = die.penetration_triggers {
            crate::core::rules::penetrating_roll_trigger_set(die.sides, triggers, rng)
        } else if die.penetrating {
            penetrating_roll(die.sides, rng)
        } else {
            roll_die(die.sides, rng)
        };
        total += value;
    }
    total
}

pub(crate) fn maybe_apply_trauma(
    combatants: &mut [Combatant],
    defender_idx: usize,
    damage: i32,
    rng: &mut impl Rng,
) -> Option<i32> {
    let threshold = combatants[defender_idx].sheet.vitals.threshold_of_pain;
    roll_trauma(&mut combatants[defender_idx], damage, threshold, false, rng)
}

fn weapon_trauma(
    defender: &mut Combatant, damage: i32, reduction: u8, automatic_failure: bool,
    rng: &mut impl Rng,
) -> (Option<i32>, Option<AssassinationEffect>) {
    let reduction = if defender.nearhuman_biped { reduction } else { 0 };
    let threshold = defender.sheet.vitals.threshold_of_pain.saturating_sub(i32::from(reduction));
    let Some(duration) = roll_trauma(defender, damage, threshold, automatic_failure, rng) else {
        return (None, None);
    };
    if reduction == 0 || defender.state.hp.saturating_add(damage) <= 0 {
        return (Some(duration), None);
    }
    let effect = defender.apply_assassination(damage.saturating_sub(threshold), duration, rng);
    (Some(duration), effect)
}

fn roll_trauma(
    defender: &mut Combatant, damage: i32, pain_threshold: i32,
    automatic_failure: bool, rng: &mut impl Rng,
) -> Option<i32> {
    if damage <= 0 || damage < pain_threshold {
        return None;
    }
    let con_half = (defender.sheet.vitals.constitution as i32) / 2;
    let trauma_die_sides = defender.sheet.vitals.trauma_die_sides.max(1);
    let trauma_penetrating = defender.sheet.vitals.trauma_die_penetrating;
    let force_twenty = defender.state.force_trauma_roll_20;
    if force_twenty {
        defender.state.force_trauma_roll_20 = false;
    }
    let trauma_roll = if force_twenty {
        20
    } else if trauma_penetrating {
        penetrating_roll(trauma_die_sides, rng)
    } else {
        roll_die(trauma_die_sides, rng)
    };
    if trauma_roll <= con_half && !automatic_failure {
        return None;
    }
    let duration = if trauma_roll == 20 {
        TRAUMA_DICE.roll(rng, false) * 60
    } else {
        // A forced failure lasts at least five seconds without manufacturing a natural 20.
        (trauma_roll - con_half).max(1) * 5
    };
    let duration = duration.max(1);
    let remaining = defender.state.trauma_remaining_seconds;
    defender.state.trauma_remaining_seconds = remaining.max(duration as i32);
    defender.state.clear_attack_timers();
    Some(duration as i32)
}

fn apply_trauma_duration(combatants: &mut [Combatant], defender_idx: usize, duration: i32) -> i32 {
    let duration = duration.max(1);
    let remaining = combatants[defender_idx].state.trauma_remaining_seconds;
    let new_duration = remaining.max(duration);
    combatants[defender_idx].state.trauma_remaining_seconds = new_duration;
    combatants[defender_idx].state.clear_attack_timers();
    new_duration
}

fn feat_of_agility_succeeds(combatant: &Combatant, difficulty: i32, rng: &mut impl Rng) -> bool {
    let roll = penetrating_roll(20, rng);
    let total = roll + combatant.sheet.defense.feat_of_agility
        - combatant.sheet.defense.armor_feat_of_agility_penalty.max(0);
    total >= difficulty.max(0)
}

fn resolve_eyesmite(
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    now: f32,
    rng: &mut impl Rng,
) -> CounterAttackOutcome {
    let defender_rules = possible_strike_rules(&combatants[defender_idx]);
    let actor = &combatants[attacker_idx];
    let drops_shield = actor.state.shield_intact && actor.state.prepared.as_ref().map_or_else(
        || super::prepared_fighter::drops_shield(actor.sheet.defense.shield_name.as_deref()),
        |p| p.drops_shield_for_eyesmite);
    if drops_shield {
        combatants[attacker_idx].state.shield_intact = false;
    }
    combatants[attacker_idx].state.record_attack();

    let attack_bonus = combatants[attacker_idx].apply_i32(
        StatIdI32::AttackBonusBase,
        combatants[attacker_idx].sheet.offense.attack_bonus_base,
    ) + combatants[attacker_idx].apply_i32(StatIdI32::UnarmedAttackBonus, 0);
    let strength_damage = combatants[attacker_idx].apply_i32(
        StatIdI32::StrengthDamageBase,
        combatants[attacker_idx].sheet.offense.strength_damage_base,
    ) + combatants[attacker_idx].apply_i32(
        StatIdI32::UnarmedDamageBonus,
        combatants[attacker_idx].sheet.offense.unarmed_damage_bonus,
    );

    let defender_state = AttackStateSnapshot::capture(&combatants[defender_idx], attacker_idx);
    let weapon_defense_bonus = take_weapon_defense_bonus(
        &mut combatants[defender_idx], false, defender_state.trauma_remaining_seconds,
    );
    let defender = &combatants[defender_idx];
    let defender_infinite_hp = defender.sheet.vitals.infinite_hp;
    let defender_total_dr = defender.sheet.defense.armor_dr + defender.sheet.defense.natural_dr;
    let shield_active = defender_state.shield_intact;
    let defense_mod = defender.apply_i32(StatIdI32::DefenseMod, defender.sheet.defense.defense_mod)
        + common_defense_bonus(defender)
        + stance_defense_bonus(defender, defender_rules & StatIdI32::FlagPilgrimsPathStyle.bit() != 0
            && defender.combat_flag_active(StatIdI32::FlagPilgrimsPathStyle))
        - called_shot_defense_penalty(defender)
        + defender_state.movement_defense_bonus();

    let shield_defense_bonus = if shield_active {
        4 + defender.apply_i32(
            StatIdI32::ShieldDefenseBonus,
            defender.sheet.defense.shield_defense_bonus,
        )
    } else {
        0
    };
    let defense_sides = defense_die_sides(
        false,
        defender_state.moved_last_tick,
        shield_active,
        defender_state.trauma_remaining_seconds > 0
            || combatants[defender_idx]
                .state
                .magic
                .restricted_defense(combatants[defender_idx].magic.talents),
        defender
            .sheet
            .maneuvers
            .offensive_dualwielding_defense_penalty,
    );
    let attack_die = penetrating_roll(20, rng);
    let (defense_die, _, other_defense_die) = roll_defense(
        defense_sides, false, defense_penetrates_early(defender, false, shield_active),
        defender.combat_flag_active(StatIdI32::FlagTwinVigilStyle), rng,
    );
    let attack_roll = attack_die + attack_bonus;
    let defense_roll = defense_die + defense_mod + weapon_defense_bonus + shield_defense_bonus;
    let eye_target = defense_roll
        + defender
            .sheet
            .maneuvers
            .called_shot_target_defense_bonus_base
            .max(1);
    let hit = attack_roll >= eye_target;
    let roll = AttackRollBreakdown {
        fumble_rolls: None,
        attack_die,
        defense_die,
        other_defense_die,
        attack_bonus,
        range_mod: 0,
        defense_base: defense_mod,
        weapon_defense_bonus,
        shield_defense_bonus,
        attack_total: attack_roll,
        defense_total: defense_roll,
    };

    combatants[defender_idx].state.aggressive_defense_pending = false;
    let mut damage = 0;
    let mut trauma_seconds = None;
    let mut assassination = None;
    let mut impact = ImpactTotals::default();
    let detailed = combatants[attacker_idx].state.prepared.is_none();
    let mut damage_breakdown = None;
    if hit {
        let rolled_damage = if combatants[defender_idx]
            .state
            .streamline_averages_incoming_damage
        {
            EYESMITE_DICE.expected(false).floor() as i32
        } else {
            EYESMITE_DICE.roll(rng, false)
        };
        let raw_damage = (rolled_damage + strength_damage).max(0);
        damage = raw_damage;
        combatants[attacker_idx].state.total_eyes_smote = combatants[attacker_idx]
            .state
            .total_eyes_smote
            .saturating_add(1);
        if !defender_infinite_hp {
            combatants[defender_idx].state.hp -= damage;
        }
        if damage > 0 {
            // Eyesmite inflicts its own downtime. Assassination still needs a failed save.
            let reduction = combatants[attacker_idx].assassination_reduction;
            if reduction > 0 && combatants[defender_idx].nearhuman_biped {
                (_, assassination) = weapon_trauma(&mut combatants[defender_idx], damage, reduction, false, rng);
            }
            trauma_seconds = Some(apply_trauma_duration(
                combatants,
                defender_idx,
                damage.saturating_mul(10),
            ));
        }
        impact = ImpactTotals::direct(raw_damage, 0);
        damage_breakdown = detailed.then(|| DamageBreakdown {
            rolled_damage,
            strength_damage,
            raw_damage,
            armor_dr: defender_total_dr,
            armor_penetration: 0,
            effective_armor_dr: 0,
            final_damage: damage,
        });
    }
    super::magic::on_attack_resolved(
        combatants,
        attacker_idx,
        defender_idx,
        now,
        hit,
        damage,
        WeaponSlot::Primary,
        false,
        &roll,
    );
    if (possible_strike_rules(&combatants[attacker_idx]) | possible_strike_rules(&combatants[defender_idx]))
        & StatIdI32::FlagRegenstatStyle.bit() != 0 {
        update_regenstat_on_exchange(combatants, attacker_idx, defender_idx, hit);
    }

    CounterAttackOutcome {
        impact,
        damage_source: ImpactSource::Eyesmite,
        attacker_idx,
        defender_idx,
        knockback_ft: 0.0,
        hit,
        shield_block: false,
        damage,
        shield_damage: 0,
        weapon_slot: WeaponSlot::Primary,
        use_jab: false,
        is_ranged: false,
        assassination,
        trauma_applied: trauma_seconds.is_some(),
        trauma_seconds,
        roll,
        damage_breakdown,
        shield_damage_breakdown: None,
        defender_hp_after: combatants[defender_idx].state.hp,
        critical: None,
        precognition_triggered: false,
    }
}

/// A ten-foot impact knocks the defender down, including shield hits and counters.
pub(crate) fn apply_knockback_recovery(
    defender: &mut Combatant,
    knockback_ft: f32,
    now: f32,
    weapon_speed: f32,
    hammerer: bool,
) {
    let knocked_down = knockback_ft >= 10.0;
    if knocked_down {
        defender.state.knockback_immobile_seconds =
            defender.state.knockback_immobile_seconds.max(1);
    }
    if knockback_ft > 0.0 && (knocked_down || hammerer) {
        let reset_time = now + weapon_speed.max(1.0);
        defender.state.set_next_attack_time(WeaponSlot::Primary, Some(reset_time));
        defender.state.set_next_attack_time(WeaponSlot::Secondary, Some(reset_time));
    }
}

// Ordinary strikes and counters share the same rules implementation. When neither
// participant can contribute these optional rules, Rust compiles their hooks out.
const CRITICAL_DEFENSE_RULES: u64 = StatIdI32::FlagIncomingCritExtraDamageHalved.bit()
    | StatIdI32::FlagIgnoreAncillaryCritEffects.bit();

const STRIKE_RULES: u64 = StatIdI32::FlagHammererStyle.bit()
    | StatIdI32::FlagHobblerStyle.bit()
    | StatIdI32::FlagFallingSunStyle.bit()
    | StatIdI32::FlagThreeMountainsStyle.bit()
    | StatIdI32::FlagReturnerStyle.bit()
    | StatIdI32::FlagArmerociPoleStyle.bit()
    | StatIdI32::FlagRegenstatStyle.bit()
    | StatIdI32::FlagQuietRiverStyle.bit()
    | StatIdI32::FlagSixPathsStyle.bit()
    | StatIdI32::FlagUnbreakableWallStyle.bit()
    | StatIdI32::FlagSuperiorDefense.bit()
    | StatIdI32::FlagEdgeCounter.bit()
    | StatIdI32::FlagOnePathPiercingStyle.bit()
    | StatIdI32::FlagOnePathCrushingStyle.bit()
    | StatIdI32::FlagDefiant.bit()
    | StatIdI32::FlagLeftHandOfEvoniaStyle.bit()
    | StatIdI32::FlagTwinVigilStyle.bit()
    | StatIdI32::FlagPilgrimsPathStyle.bit()
    | StatIdI32::FlagReaperOfTermonStyle.bit();

fn possible_strike_rules(actor: &Combatant) -> u64 {
    (actor.sheet.modifiers.positive_bits() | actor.state.active_effects.capabilities().integers) & STRIKE_RULES
}

#[derive(Clone, Copy, Default)]
struct CombatFlags(u64);

impl CombatFlags {
    #[inline]
    fn has(self, rule: StatIdI32) -> bool {
        self.0 & rule.bit() != 0
    }
}

fn strike_flags(actor: &Combatant) -> CombatFlags {
    effective_rules(actor, STRIKE_RULES)
}

fn effective_rules(actor: &Combatant, mask: u64) -> CombatFlags {
    let mut flags = actor.sheet.modifiers.positive_bits() & mask;
    let mut overrides = actor.state.active_effects.capabilities().integers & mask;
    if overrides != 0 {
        for effect in actor.state.active_effects.iter() {
            for stat in effect.modifiers.integer_stats() {
                let bit = stat.bit();
                if overrides & bit != 0 {
                    if actor.apply_i32(stat, 0) > 0 { flags |= bit; } else { flags &= !bit; }
                    overrides &= !bit;
                }
            }
        }
    }
    CombatFlags(flags)
}

#[cfg(test)]
#[test]
fn strike_rule_dispatch_tracks_effect_grants_suppression_and_raw_edits() {
    let mut actor = Combatant::default();
    let flag = StatIdI32::FlagRegenstatStyle;
    let mut effect = TemporaryEffect::new("penalty", 2);
    effect.modifiers.add_i32(StatIdI32::DefenseMod, ModifierOpI32::Add(-2));
    actor.state.add_effect(effect);
    assert_eq!(possible_strike_rules(&actor), 0);

    actor.state.active_effects[0].modifiers.add_i32(flag, ModifierOpI32::Set(1));
    assert_ne!(possible_strike_rules(&actor) & flag.bit(), 0);
    assert!(strike_flags(&actor).has(flag));
    let mut suppress = TemporaryEffect::new("consume", 1);
    suppress.consume_on_attack = true;
    suppress.modifiers.add_i32(flag, ModifierOpI32::Add(-1));
    actor.state.add_effect(suppress);
    assert!(!strike_flags(&actor).has(flag));
    actor.state.active_effects.retain(|e| !e.consume_on_attack);
    assert!(strike_flags(&actor).has(flag));
    actor.state.tick_effects();
    actor.state.tick_effects();
    assert_eq!(possible_strike_rules(&actor), 0);

    actor.sheet.modifiers.add_i32(flag, ModifierOpI32::Set(-3));
    let mut grant = TemporaryEffect::new("grant", 1);
    grant.modifiers.add_i32(flag, ModifierOpI32::Add(2));
    actor.state.add_effect(grant);
    assert!(!strike_flags(&actor).has(flag));
    actor.state.active_effects[0].modifiers.add_i32(flag, ModifierOpI32::Add(2));
    assert!(strike_flags(&actor).has(flag));
    actor.state.active_effects.clear();
    assert_eq!(possible_strike_rules(&actor), 0);
}

#[cfg(test)]
#[test]
fn consumed_suppression_reenables_regenstat_for_the_same_exchange() {
    let mut fighters = [Combatant::default(), Combatant::default()];
    let attacker = &mut fighters[0];
    attacker.sheet.offense.attack_bonus = 100;
    attacker.state.regenstat_stacks = 3;
    attacker.sheet.modifiers.add_i32(StatIdI32::FlagRegenstatStyle, ModifierOpI32::Set(1));
    let mut effect = TemporaryEffect::new("suppress until next strike", 10);
    effect.modifiers.add_i32(StatIdI32::FlagRegenstatStyle, ModifierOpI32::Set(0));
    effect.consume_on_attack = true;
    attacker.state.add_effect(effect);
    let event = super::test_support::resolve_basic_attack(&mut fighters, 0, 1, 0, false, 0.0, 0.0,
        &mut crate::core::rng::SimRng::from_seed(3));
    assert!(event.hit);
    assert_eq!(event.roll.attack_bonus, 100);
    assert_eq!(fighters[0].state.regenstat_stacks, 4);
}

fn resolve_counter_attack(
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    now: f32,
    weapon_slot: WeaponSlot,
    use_weapon: bool,
    ignore_armor: bool,
    allow_critical: bool,
    force_critical: bool,
    superior_unarmed: bool,
    damage_multiplier: i32,
    rng: &mut impl Rng,
) -> CounterAttackOutcome {
    let rules = possible_strike_rules(&combatants[attacker_idx]) | possible_strike_rules(&combatants[defender_idx]);
    if rules == 0 {
        resolve_counter_attack_with_rules::<false>(
            CombatFlags(rules), combatants, attacker_idx, defender_idx, now, weapon_slot, use_weapon,
            ignore_armor, allow_critical, force_critical, superior_unarmed, damage_multiplier, rng,
        )
    } else {
        resolve_counter_attack_with_rules::<true>(
            CombatFlags(rules), combatants, attacker_idx, defender_idx, now, weapon_slot, use_weapon,
            ignore_armor, allow_critical, force_critical, superior_unarmed, damage_multiplier, rng,
        )
    }
}

fn resolve_counter_attack_with_rules<const STYLES: bool>(
    possible: CombatFlags,
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    now: f32,
    weapon_slot: WeaponSlot,
    use_weapon: bool,
    ignore_armor: bool,
    allow_critical: bool,
    force_critical: bool,
    superior_unarmed: bool,
    damage_multiplier: i32,
    rng: &mut impl Rng,
) -> CounterAttackOutcome {
    let attacker_rules = if STYLES { strike_flags(&combatants[attacker_idx]) } else { CombatFlags::default() };
    let defender_rules = if STYLES { strike_flags(&combatants[defender_idx]) } else { CombatFlags::default() };
    combatants[attacker_idx].state.record_attack();
    let tactical_attack_penalty = combatants[attacker_idx]
        .state
        .tactical_next_attack_penalty
        .max(0);
    combatants[attacker_idx].state.tactical_next_attack_penalty = 0;
    let running_penalty = if combatants[attacker_idx].state.whistling_wind_running
        || combatants[attacker_idx].state.whistling_wind_next_attack_penalty { 4 } else { 0 };
    combatants[attacker_idx].state.whistling_wind_next_attack_penalty = false;
    let defender_state = AttackStateSnapshot::capture(&combatants[defender_idx], attacker_idx);
    let average_damage = combatants[defender_idx]
        .state
        .streamline_averages_incoming_damage;
    let weapon_defense_bonus = take_weapon_defense_bonus(
        &mut combatants[defender_idx], false, defender_state.trauma_remaining_seconds,
    );
    let defender = &combatants[defender_idx];
    let defender_infinite_hp = defender.sheet.vitals.infinite_hp;
    let damage_multiplier = damage_multiplier.max(1);
    let attacker_hammerer = attacker_rules.has(StatIdI32::FlagHammererStyle);
    let attacker_hobbler = attacker_rules.has(StatIdI32::FlagHobblerStyle);
    let attacker_falling_sun =
        attacker_rules.has(StatIdI32::FlagFallingSunStyle);
    let attacker_three_mountains =
        attacker_rules.has(StatIdI32::FlagThreeMountainsStyle);
    let attacker_regenstat_bonus = if attacker_rules.has(StatIdI32::FlagRegenstatStyle) {
        regenstat_stack_from_state(&combatants[attacker_idx].state)
    } else {
        0
    };
    let defender_regenstat_bonus = if defender_rules.has(StatIdI32::FlagRegenstatStyle) {
        defender_state
            .regenstat_stacks
            .clamp(0, REGENSTAT_STACK_CAP)
    } else {
        0
    };
    let (
        attack_bonus,
        strength_damage,
        armor_penetration,
        crit_min_roll,
        crit_severity,
        attacker_weapon_hacking_or_piercing,
        damage_penalty,
        weapon_profile,
        unarmed_expr,
    ) = if use_weapon {
        let profile = {
            let attacker = &combatants[attacker_idx];
            attack_profile_for_slot(attacker, weapon_slot)
                .expect("weapon slot missing for counter attack")
        };
        let crit_min_roll = {
            let attacker = &combatants[attacker_idx];
            attacker.apply_i32(StatIdI32::CritMinRoll, profile.weapon.crit_min_roll)
        };
        let crit_severity = {
            let attacker = &combatants[attacker_idx];
            attacker.apply_i32(
                StatIdI32::CritSeverityBonus,
                profile.weapon.crit_severity_bonus,
            )
        };
        (
            profile.attack_bonus,
            profile.strength_damage,
            profile.armor_penetration,
            crit_min_roll,
            crit_severity,
            profile.weapon.hacking_or_piercing,
            profile.damage_penalty,
            Some(profile.weapon),
            None,
        )
    } else {
        let damage_expr = if superior_unarmed {
            "(d4p)+(d4p)"
        } else {
            "max(1,d4p-2)+max(1,d4p-2)"
        };
        let (attack_bonus, strength_damage_base, unarmed_damage_bonus) = {
            let attacker = &combatants[attacker_idx];
            (
                attacker.apply_i32(
                    StatIdI32::AttackBonusBase,
                    attacker.sheet.offense.attack_bonus_base,
                ) + attacker.apply_i32(StatIdI32::UnarmedAttackBonus, 0),
                attacker.apply_i32(
                    StatIdI32::StrengthDamageBase,
                    attacker.sheet.offense.strength_damage_base,
                ),
                attacker.apply_i32(
                    StatIdI32::UnarmedDamageBonus,
                    attacker.sheet.offense.unarmed_damage_bonus,
                ),
            )
        };
        (
            attack_bonus,
            strength_damage_base + unarmed_damage_bonus,
            0,
            20,
            0,
            false,
            0,
            None,
            Some(damage_expr),
        )
    };
    let damage_source = weapon_profile.as_ref().map_or_else(
        || ImpactSource::Punch,
        |weapon| ImpactSource::Weapon(weapon.clone(), weapon_slot),
    );
    let unarmed_expr = unarmed_expr.unwrap_or("d4p");
    let quiet_river_unarmed = !use_weapon
        && attacker_rules.has(StatIdI32::FlagQuietRiverStyle);
    let halve_damage = quiet_river_unarmed
        || weapon_profile.as_ref().is_some_and(|weapon| weapon.halve_damage);
    let weapon_ignores_all_dr = quiet_river_unarmed
        || weapon_profile.as_ref().is_some_and(|weapon| weapon.ignore_all_dr);
    let mounted_plan = weapon_profile.as_ref().map(|weapon| mounted_damage_plan(
        &combatants[attacker_idx], &combatants[defender_idx], weapon, false,
    )).unwrap_or_default();
    let base_penetration = armor_penetration;
    let attacker_fight_defensively_penalty =
        fight_defensively_attack_penalty(&combatants[attacker_idx]);
    let defender_fight_defensively_bonus = stance_defense_bonus(defender, defender_rules.has(StatIdI32::FlagPilgrimsPathStyle));
    let defender_called_shot_penalty = called_shot_defense_penalty(defender);

    let (
        defense_mod,
        shield_active,
        shield_defense_bonus,
        trauma_incapacitated,
        defender_weapon_speed,
        defender_six_paths,
        defender_unbreakable_wall,
        defender_falling_sun,
    ) = {
        (
            defender.apply_i32(StatIdI32::DefenseMod, defender.sheet.defense.defense_mod)
                + common_defense_bonus(defender)
                + defender_regenstat_bonus
                + defender_fight_defensively_bonus
                - defender_called_shot_penalty
                + defender_state.movement_defense_bonus(),
            defender_state.shield_intact,
            if defender_state.shield_intact {
                defender.apply_i32(StatIdI32::ShieldDefenseBonus, defender.sheet.defense.shield_defense_bonus)
            } else { 0 },
            defender_state.trauma_remaining_seconds > 0
                || combatants[defender_idx]
                    .state
                    .magic
                    .restricted_defense(combatants[defender_idx].magic.talents),
            defender.apply_f32(StatIdF32::WeaponSpeed, defender.sheet.offense.weapon.speed),
            defender_rules.has(StatIdI32::FlagSixPathsStyle),
            defender_rules.has(StatIdI32::FlagUnbreakableWallStyle),
            defender_rules.has(StatIdI32::FlagFallingSunStyle),
        )
    };

    let shield_defense_bonus = if shield_active {
        4 + shield_defense_bonus
    } else {
        0
    };

    let (attack_die, attack_first) = equipment_roll(20, attacker_falling_sun, weapon_profile.as_ref().is_some_and(|w| w.attack_penetrates_early), rng);
    let defense_sides = defense_die_sides(
        false,
        defender_state.moved_last_tick,
        shield_active,
        trauma_incapacitated
            || combatants[defender_idx]
                .state
                .magic
                .restricted_defense(combatants[defender_idx].magic.talents),
        defender
            .sheet
            .maneuvers
            .offensive_dualwielding_defense_penalty,
    );
    let (defense_die, defense_first, other_defense_die) = roll_defense(
        defense_sides, defender_falling_sun, defense_penetrates_early(defender, false, shield_active),
        defender_rules.has(StatIdI32::FlagTwinVigilStyle), rng,
    );
    let attack_bonus_total = attack_bonus + attacker_regenstat_bonus
        - attacker_fight_defensively_penalty
        - tactical_attack_penalty
        - running_penalty;
    let attack_roll = attack_die + attack_bonus_total;
    let defense_roll = defense_die + defense_mod + weapon_defense_bonus + shield_defense_bonus;
    let roll = AttackRollBreakdown {
        fumble_rolls: fumble_choice(attack_first, weapon_profile.as_ref().is_some_and(|w| w.choose_fumble), rng),
        attack_die,
        defense_die,
        other_defense_die,
        attack_bonus: attack_bonus_total,
        range_mod: 0,
        defense_base: defense_mod,
        weapon_defense_bonus,
        shield_defense_bonus,
        attack_total: attack_roll,
        defense_total: defense_roll,
    };

    let mut hit = attack_roll >= defense_roll;
    if attack_first == 20 {
        if defense_first == 20 && defense_roll > attack_roll {
            hit = false;
        } else {
            hit = true;
        }
    }
    let precognition_triggered = hit
        && defender.sheet.defense.precognition
        && combatants[defender_idx].state.has_escape_space()
        && feat_of_agility_succeeds(defender, attack_roll - defense_roll, rng);

    combatants[defender_idx].state.aggressive_defense_pending = false;
    let mut damage = 0;
    let mut shield_block = false;
    let mut shield_damage = 0;
    let mut knockback_ft = 0.0;
    let mut trauma_seconds = None;
    let mut impact = ImpactTotals::default();
    let detailed = combatants[attacker_idx].state.prepared.is_none();
    let mut damage_breakdown = None;
    let mut shield_damage_breakdown = None;
    let mut assassination = None;
    let mut critical = None;
    let crit_trigger = CriticalTrigger::for_attack(
        force_critical || (allow_critical && attack_first >= crit_min_roll),
        allow_critical && weapon_profile.as_ref().is_some_and(|weapon| weapon.rose_of_arach),
        attack_roll - defense_roll,
    );
    let is_critical = crit_trigger != CriticalTrigger::None;
    let iron_multiplier = combatants[defender_idx].iron_dice_multiplier(
        weapon_profile.as_ref().is_some_and(|w| w.is_iron));

    if hit {
        let (armor_dr, natural_dr, armor_is_heavy, armor_penetration) =
            impact_armor(&combatants[defender_idx], base_penetration, attacker_rules);
        let knockback_rule = super::knockback_rule_for_attack(
            &combatants[attacker_idx], &combatants[defender_idx],
            use_weapon.then_some(weapon_slot), false, false,
        );
        let roll = |rng: &mut _| {
            if let Some(weapon) = weapon_profile.as_ref() {
                roll_mounted_weapon_damage_with_multiplier(weapon, mounted_plan, false, false, iron_multiplier, average_damage, rng)
            } else if average_damage {
                DamageExprCache::new(unarmed_expr).expected(false).floor() as i32
            } else {
                roll_damage_expr(unarmed_expr, rng, false)
            }
        };
        let mut rolled_damage = roll(rng);
        if !average_damage && is_critical && defender_rules.has(StatIdI32::FlagDefiant) {
            rolled_damage = rolled_damage.min(roll(rng));
        }
        let mut raw = rolled_damage + strength_damage + damage_penalty;
        if halve_damage {
            raw /= 2;
        }
        raw = raw.saturating_mul(damage_multiplier);
        if raw < 0 {
            raw = 0;
        }
        let raw_base = raw;
        let defender_hp_before = combatants[defender_idx].state.hp;
        let effective_dr = if weapon_ignores_all_dr {
            0
        } else if ignore_armor {
            natural_dr.max(0)
        } else if armor_dr >= 5 || armor_is_heavy {
            (armor_dr - armor_penetration).max(0)
        } else {
            armor_dr.max(0)
        };
        let mut crit_trauma_seconds = None;
        if is_critical || attacker_hobbler {
            let reaper_multiplier = reaper_extra_dice_multiplier(attacker_rules, weapon_profile.as_deref());
            let defender = &combatants[defender_idx];
            let defender_crit_severity_reduction = defender.apply_i32(StatIdI32::IncomingCritSeverityReduction, 0).max(0)
                + if ignore_armor || weapon_ignores_all_dr { 0 } else { defender.sheet.defense.covered_crit_reduction };
            let critical_defenses = effective_rules(defender, CRITICAL_DEFENSE_RULES);
            let defender_halves_crit_extra_damage = critical_defenses.has(StatIdI32::FlagIncomingCritExtraDamageHalved);
            let defender_ignore_ancillary_crit_effects = critical_defenses.has(StatIdI32::FlagIgnoreAncillaryCritEffects);
            let crit_dr = defender.dr_for_critical(raw_base, effective_dr, weapon_ignores_all_dr);
            let severity = (attack_roll - defense_roll + raw_base - crit_dr + crit_severity
                - defender_crit_severity_reduction)
                .max(1);
            let mut effect = apply_ancillary_critical_immunity(
                crit_trigger.effect(severity),
                is_critical
                    && attacker_weapon_hacking_or_piercing
                    && defender_ignore_ancillary_crit_effects,
            );
            effect.extra_dice *= reaper_multiplier;
            if effect.instant_kill {
                critical = Some(CriticalHit {
                    severity: effect.severity,
                    extra_dice: if attacker_hobbler {
                        0
                    } else {
                        effect.extra_dice
                    },
                    extra_damage: 0,
                    speed_reset: effect.speed_reset,
                    trauma_seconds: None,
                    instant_kill: true,
                });
            } else {
                let extra_dice = if attacker_hobbler {
                    0
                } else {
                    effect.extra_dice
                };
                let extra_damage = if extra_dice > 0 {
                    if let Some(weapon_profile) = weapon_profile.as_ref() {
                        let cache = combatants[attacker_idx].state.weapon_cache_mut(weapon_slot);
                        let rolled = roll_extra_damage_cached(
                            cache,
                            weapon_profile.as_ref(),
                            false,
                            extra_dice * iron_multiplier,
                            weapon_profile.force_nonpenetrating_damage,
                            average_damage,
                            rng,
                        );
                        if defender_halves_crit_extra_damage {
                            rolled / 2
                        } else {
                            rolled
                        }
                    } else {
                        let rolled =
                            roll_extra_damage(unarmed_expr, extra_dice, false, average_damage, rng);
                        if defender_halves_crit_extra_damage {
                            rolled / 2
                        } else {
                            rolled
                        }
                    }
                } else {
                    0
                };
                raw += extra_damage;
                if effect.auto_trauma {
                    let forced = TRAUMA_DICE.roll(rng, false) * 60;
                    let applied = apply_trauma_duration(combatants, defender_idx, forced);
                    crit_trauma_seconds = Some(applied);
                }
                if effect.speed_reset && crit_trauma_seconds.is_none() {
                    let reset_time = now + defender_weapon_speed.max(1.0);
                    combatants[defender_idx]
                        .state
                        .set_next_attack_time(WeaponSlot::Primary, Some(reset_time));
                    combatants[defender_idx]
                        .state
                        .set_next_attack_time(WeaponSlot::Secondary, Some(reset_time));
                }
                critical = Some(CriticalHit {
                    severity: effect.severity,
                    extra_dice: extra_dice,
                    extra_damage: extra_damage,
                    speed_reset: effect.speed_reset,
                    trauma_seconds: crit_trauma_seconds,
                    instant_kill: false,
                });
            }
        }

        let effective_dr = combatants[defender_idx].dr_for_wound(
            raw, effective_dr, weapon_ignores_all_dr, now as u32,
        );
        if critical
            .as_ref()
            .map(|crit| crit.instant_kill)
            .unwrap_or(false)
            && !defender_infinite_hp
        {
            combatants[defender_idx].state.hp = 0;
            damage = defender_hp_before.max(0);
            trauma_seconds = None;
        } else {
            damage = (raw - effective_dr).max(0);
            if damage > 0 {
                damage += weapon_profile
                    .as_ref()
                    .map(|weapon| weapon.internal_hemorrhage_damage.max(0))
                    .unwrap_or(0);
            }
            if precognition_triggered {
                damage /= 2;
            }
            if !defender_infinite_hp {
                combatants[defender_idx].state.hp -= damage;
            }
            knockback_ft = knockback_rule.distance_ft(raw);
            let reduction = combatants[attacker_idx].assassination_reduction;
            (trauma_seconds, assassination) = weapon_trauma(&mut combatants[defender_idx], damage, reduction, false, rng);
            if let Some(crit) = critical.as_mut() {
                if let Some(crit_seconds) = crit.trauma_seconds {
                    trauma_seconds =
                        Some(trauma_seconds.map_or(crit_seconds, |base| base.max(crit_seconds)));
                    crit.trauma_seconds = trauma_seconds;
                }
            }
        }
        impact = ImpactTotals::direct(raw, effective_dr);
        damage_breakdown = detailed.then(|| DamageBreakdown {
            rolled_damage,
            strength_damage,
            raw_damage: raw,
            armor_dr: if weapon_ignores_all_dr {
                0
            } else if ignore_armor {
                natural_dr
            } else {
                armor_dr
            },
            armor_penetration: if ignore_armor || weapon_ignores_all_dr {
                0
            } else {
                armor_penetration
            },
            effective_armor_dr: effective_dr,
            final_damage: damage,
        });
    } else if shield_active {
        let miss_margin = defense_roll - attack_roll;
        let shield_block_window = if defender_six_paths {
            SIX_PATHS_SHIELD_BLOCK_WINDOW
        } else {
            DEFAULT_SHIELD_BLOCK_WINDOW
        };
        if miss_margin < shield_block_window {
            let (armor_dr, natural_dr, armor_is_heavy, armor_penetration) =
                impact_armor(&combatants[defender_idx], base_penetration, attacker_rules);
            let knockback_rule = super::knockback_rule_for_attack(
                &combatants[attacker_idx], &combatants[defender_idx],
                use_weapon.then_some(weapon_slot), false, false,
            );
            shield_block = true;
            let (rolled_damage, raw) = if use_weapon {
                let weapon = weapon_profile.as_ref().expect("weapon profile missing");
                shield_block_raw_damage(
                    weapon,
                    mounted_plan,
                    strength_damage,
                    damage_penalty,
                    damage_multiplier,
                    average_damage,
                    rng,
                )
            } else if quiet_river_unarmed {
                // Near-perfect defenses punch with the unarmed pool rather than
                // the held weapon; Quiet River still applies to those punches.
                let expr = if superior_unarmed { "d4p" } else { "max(1,d4p-2)" };
                let rolled = if average_damage {
                    average_damage_cache_rounded_down(&DamageExprCache::new(expr), false)
                } else {
                    roll_damage_expr(expr, rng, false)
                };
                let raw = ((rolled + strength_damage) / 2 + damage_penalty)
                    .max(0).saturating_mul(damage_multiplier.max(1));
                (rolled, raw)
            } else {
                // Unarmed has no dedicated shield-damage expression, so shield hits do zero.
                (0, 0)
            };
            shield_damage = raw;
            knockback_ft = knockback_rule.distance_ft(raw);
            let effective_shield_dr = if ignore_armor || weapon_ignores_all_dr { 0 } else { combatants[defender_idx].apply_i32(StatIdI32::ShieldDr, combatants[defender_idx].sheet.defense.shield_dr) };
            let shield_after_dr = (raw - effective_shield_dr).max(0);
            let effective_dr = if weapon_ignores_all_dr {
                0
            } else if ignore_armor {
                natural_dr.max(0)
            } else if armor_dr >= 5 || armor_is_heavy {
                (armor_dr - armor_penetration).max(0)
            } else {
                armor_dr.max(0)
            };
            let effective_dr = combatants[defender_idx].dr_for_wound(
                shield_after_dr, effective_dr, weapon_ignores_all_dr, now as u32,
            );
            let hp_damage = (shield_after_dr - effective_dr).max(0);
            if hp_damage > 0 {
                if !defender_infinite_hp {
                    combatants[defender_idx].state.hp -= hp_damage;
                }
                let reduction = combatants[attacker_idx].assassination_reduction;
                (trauma_seconds, assassination) = weapon_trauma(&mut combatants[defender_idx], hp_damage, reduction, false, rng);
            }
            let breakage_raw = if defender_unbreakable_wall {
                (raw - effective_shield_dr).max(0)
            } else {
                raw
            };
            let shield_broken = shield_breaks(&combatants[defender_idx], breakage_raw, rng);
            if shield_broken {
                combatants[defender_idx].state.shield_intact = false;
            }
            damage = hp_damage;
            impact = ImpactTotals::shield(raw, effective_dr, effective_shield_dr, shield_broken);
            shield_damage_breakdown = detailed.then(|| ShieldDamageBreakdown {
                rolled_damage,
                strength_damage,
                raw_damage: raw,
                shield_dr: effective_shield_dr,
                armor_dr: if weapon_ignores_all_dr { 0 } else if ignore_armor { natural_dr } else { armor_dr },
                armor_penetration: if ignore_armor || weapon_ignores_all_dr { 0 } else { armor_penetration },
                effective_armor_dr: effective_dr,
                hp_damage,
                shield_broken,
            });
        }
    }

    super::magic::on_attack_resolved(
        combatants,
        attacker_idx,
        defender_idx,
        now,
        hit,
        damage,
        weapon_slot,
        false,
        &roll,
    );
    let defender_hp_after = combatants[defender_idx].state.hp;
    if combatants[defender_idx].arborite.warrior_woad {
        let wound = impact.direct.is_some() && weapon_profile.as_ref().is_some_and(|w| w.hacking_or_piercing);
        combatants[defender_idx].trigger_warrior_woad(damage, wound, rng);
    }
    if STYLES && possible.has(StatIdI32::FlagRegenstatStyle) {
        update_regenstat_on_exchange(combatants, attacker_idx, defender_idx, hit);
    }
    if hit && attacker_three_mountains {
        combatants[attacker_idx].state.three_mountains_hit_streak += 1;
        if combatants[attacker_idx].state.three_mountains_hit_streak >= 3 {
            combatants[defender_idx].state.force_trauma_roll_20 = true;
        }
    } else if attacker_three_mountains {
        combatants[attacker_idx].state.three_mountains_hit_streak = 0;
    }
    if hit || shield_block {
        apply_knockback_recovery(
            &mut combatants[defender_idx],
            knockback_ft,
            now,
            defender_weapon_speed,
            attacker_hammerer,
        );
    }
    let trauma_applied = trauma_seconds.is_some();
    CounterAttackOutcome {
        impact,
        damage_source,
        attacker_idx,
        defender_idx,
        knockback_ft,
        hit,
        shield_block,
        damage,
        shield_damage,
        weapon_slot,
        use_jab: false,
        is_ranged: false,
        assassination,
        trauma_applied,
        trauma_seconds,
        roll,
        damage_breakdown,
        shield_damage_breakdown,
        defender_hp_after,
        critical,
        precognition_triggered,
    }
}

pub(crate) fn resolve_attack(
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    range_mod: i32,
    is_ranged: bool,
    distance_ft: f32,
    attack_mode: AttackMode,
    weapon_slot: WeaponSlot,
    now: f32,
    state_snapshot: Option<&CombatRoundSnapshot>,
    rng: &mut impl Rng,
) -> AttackOutcome {
    let rules = possible_strike_rules(&combatants[attacker_idx]) | possible_strike_rules(&combatants[defender_idx]);
    if rules == 0 {
        resolve_attack_with_rules::<false>(
            CombatFlags(rules), combatants, attacker_idx, defender_idx, range_mod, is_ranged,
            distance_ft, attack_mode, weapon_slot, now, state_snapshot, rng,
        )
    } else {
        resolve_attack_with_rules::<true>(
            CombatFlags(rules), combatants, attacker_idx, defender_idx, range_mod, is_ranged,
            distance_ft, attack_mode, weapon_slot, now, state_snapshot, rng,
        )
    }
}

fn resolve_attack_with_rules<const STYLES: bool>(
    possible: CombatFlags,
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    range_mod: i32,
    is_ranged: bool,
    distance_ft: f32,
    attack_mode: AttackMode,
    weapon_slot: WeaponSlot,
    now: f32,
    state_snapshot: Option<&CombatRoundSnapshot>,
    rng: &mut impl Rng,
) -> AttackOutcome {
    let attacker_rules = if STYLES { strike_flags(&combatants[attacker_idx]) } else { CombatFlags::default() };
    let defender_rules = if STYLES { strike_flags(&combatants[defender_idx]) } else { CombatFlags::default() };
    let is_aggressive = aggressive_attack_available(&combatants[attacker_idx], attack_mode, is_ranged)
        && attack_profile_for_slot(&combatants[attacker_idx], weapon_slot)
            .is_some_and(|profile| !profile.use_jab);
    let halve_aggressive_damage = is_aggressive
        && aggressive_retreat_halves_damage(&combatants[attacker_idx], &combatants[defender_idx]);
    let tactical_attack_penalty = combatants[attacker_idx]
        .state
        .tactical_next_attack_penalty
        .max(0);
    combatants[attacker_idx].state.tactical_next_attack_penalty = 0;
    let defender_state = state_snapshot
        .and_then(|snapshot| snapshot.get(defender_idx))
        .copied()
        .unwrap_or_else(|| AttackStateSnapshot::capture(&combatants[defender_idx], attacker_idx));
    let average_damage = combatants[defender_idx]
        .state
        .streamline_averages_incoming_damage;
    let defender_infinite_hp = combatants[defender_idx].sheet.vitals.infinite_hp;
    let attack_profile = {
        let attacker = &combatants[attacker_idx];
        attack_profile_for_slot(attacker, weapon_slot).expect("weapon slot missing for attack")
    };
    let iron_multiplier = combatants[defender_idx].iron_dice_multiplier(attack_profile.weapon.is_iron);
    let damage_source = ImpactSource::Weapon(attack_profile.weapon.clone(), weapon_slot);
    let attacker_hammerer = attacker_rules.has(StatIdI32::FlagHammererStyle);
    let attacker_hobbler = attacker_rules.has(StatIdI32::FlagHobblerStyle);
    let attacker_falling_sun =
        attacker_rules.has(StatIdI32::FlagFallingSunStyle);
    let attacker_three_mountains =
        attacker_rules.has(StatIdI32::FlagThreeMountainsStyle);
    let attacker_returner = attacker_rules.has(StatIdI32::FlagReturnerStyle);
    let defender_returner = defender_rules.has(StatIdI32::FlagReturnerStyle);
    let attacker_armeroci =
        attacker_rules.has(StatIdI32::FlagArmerociPoleStyle);
    let attacker_regenstat_bonus = if attacker_rules.has(StatIdI32::FlagRegenstatStyle) {
        state_snapshot.and_then(|snapshot| snapshot.get(attacker_idx))
            .map_or(combatants[attacker_idx].state.regenstat_stacks, |s| s.regenstat_stacks)
            .clamp(0, REGENSTAT_STACK_CAP)
    } else {
        0
    };
    let defender_regenstat_bonus = if defender_rules.has(StatIdI32::FlagRegenstatStyle) {
        defender_state
            .regenstat_stacks
            .clamp(0, REGENSTAT_STACK_CAP)
    } else {
        0
    };
    if attacker_returner {
        combatants[attacker_idx].state.returner_counter_available = true;
    }

    let forgo_opening_returner = attacker_returner
        && !is_ranged
        && attack_mode == AttackMode::Normal
        && weapon_slot == WeaponSlot::Primary
        && combatants[attacker_idx].state.returner_skip_opening_attack;
    if forgo_opening_returner {
        combatants[attacker_idx].state.returner_skip_opening_attack = false;
        combatants[attacker_idx].state.returner_double_counter_ready = true;
        if attacker_three_mountains {
            combatants[attacker_idx].state.three_mountains_hit_streak = 0;
        }
        if attacker_rules.has(StatIdI32::FlagRegenstatStyle) {
            combatants[attacker_idx].state.regenstat_stacks = 0;
        }
        let roll = AttackRollBreakdown {
            fumble_rolls: None,
            attack_die: 0,
            defense_die: 0,
            other_defense_die: None,
            attack_bonus: attack_profile.attack_bonus + attacker_regenstat_bonus,
            range_mod,
            defense_base: 0,
            weapon_defense_bonus: 0,
            shield_defense_bonus: 0,
            attack_total: 0,
            defense_total: 0,
        };
        return AttackOutcome {
            impact: ImpactTotals::default(),
            is_aggressive: false,
            damage_source,
            attacker_idx,
            defender_idx,
            knockback_ft: 0.0,
            hit: false,
            shield_block: false,
            damage: 0,
            shield_damage: 0,
            hold_at_bay: attack_mode == AttackMode::HoldAtBay,
            weapon_slot,
            use_jab: attack_profile.use_jab,
            is_ranged,
            assassination: None,
            trauma_applied: false,
            trauma_seconds: None,
            roll,
            damage_breakdown: None,
            shield_damage_breakdown: None,
            defender_hp_after: combatants[defender_idx].state.hp,
            critical: None,
            precognition_triggered: false,
            counter_attack: None,
            additional_counters: Vec::new(),
        };
    }
    if combatants[attacker_idx].weapon_setups.is_some() {
        let actor = &mut combatants[attacker_idx];
        let setup = actor.state.weapon_setup.active.index();
        actor.state.weapon_setup.has_attacked[setup] = true;
        let recovery = now + actor.apply_f32(StatIdF32::WeaponSpeed, attack_profile.weapon.speed).max(1.0);
        actor.state.weapon_setup.recoveries[setup] = Some(actor.state.weapon_setup.recoveries[setup].unwrap_or(0.0).max(recovery));
    }
    combatants[attacker_idx].state.record_attack();
    combatants[attacker_idx].state.aggressive_maneuvers_locked = is_aggressive;
    if is_aggressive {
        combatants[attacker_idx].state.aggressive_defense_pending = true;
    }
    let defender_initial_attack_bonus = if combatants[defender_idx]
        .sheet
        .maneuvers
        .called_shot_deceptive_defender
    {
        let first = combatants[defender_idx].state.remember_attacker(attacker_idx);
        i32::from(first && !defender_state.deceptive_defender_seen_attacker)
    } else {
        0
    };
    let defender_fight_defensively_bonus =
        stance_defense_bonus(&combatants[defender_idx], defender_rules.has(StatIdI32::FlagPilgrimsPathStyle));
    let attacker_called_shot = called_shot_active(&combatants[attacker_idx]);
    let (attacker_called_shot_precision_bonus, defender_called_shot_bonus) = if attacker_called_shot {
        let attacker = &combatants[attacker_idx].sheet.maneuvers;
        let defender = &combatants[defender_idx].sheet.maneuvers;
        let matchup = attacker.called_shot_delay_profile.against(defender.called_shot_deceptive_defender);
        let threshold = matchup.precision_threshold(
            defender.called_shot_target_defense_bonus_base,
            attacker.called_shot_defense_bonus,
        );
        (threshold, matchup.defense_bonus())
    } else {
        (0, 0)
    };
    let mut attack_bonus = standard_attack_bonus(&combatants[attacker_idx], &attack_profile);
    combatants[attacker_idx].state.whistling_wind_next_attack_penalty = false;
    if is_aggressive {
        attack_bonus += aggressive_attack_bonus(&combatants[attacker_idx]);
    }
    if attack_mode == AttackMode::Charge && !combatants[attacker_idx].sheet.maneuvers.mounted {
        attack_bonus += CHARGE_ATTACK_BONUS;
    }
    attack_bonus += attacker_regenstat_bonus;
    attack_bonus -= tactical_attack_penalty;
    let strength_damage = attack_damage_bonus(&attack_profile, is_ranged);
    let base_penetration = attack_profile.armor_penetration;
    let use_jab = attack_profile.use_jab;
    let damage_penalty = attack_profile.damage_penalty;
    let weapon = attack_profile.weapon;
    let mounted_plan = mounted_damage_plan(
        &combatants[attacker_idx],
        &combatants[defender_idx],
        &weapon,
        is_ranged,
    );
    let movement_ranged_distance = defender_state.movement_ranged_distance;
    let chronoblur_melee_bonus = if is_ranged {
        0
    } else {
        defender_state.movement_defense_bonus()
    };
    let (range_mod, chronoblur_out_of_range) = if is_ranged && movement_ranged_distance > 0.0 {
        let range_scale = combatants[attacker_idx].apply_f32(
            StatIdF32::RangeDistanceMultiplier,
            weapon.range_distance_multiplier,
        );
        match range_modifier_for_weapon_with_scale(
            weapon.as_ref(),
            distance_ft + movement_ranged_distance,
            range_scale,
        ) {
            Some(modifier) => (modifier, false),
            None => (range_mod.min(-8), true),
        }
    } else {
        (range_mod, false)
    };
    let range_mod = if is_ranged { weapon.ranged_styles.range_modifier(range_mod) } else { range_mod };
    let gravesend_ignores_armor = is_ranged && weapon.ranged_styles.gravesend_aim
        .is_some_and(super::GravesendAim::ignores_armor);
    let reduction = if !is_ranged || distance_ft <= 20.0 {
        combatants[attacker_idx].assassination_reduction
    } else { 0 };
    let gravesend_forces_trauma = is_ranged && weapon.ranged_styles.gravesend_aim
        == Some(super::GravesendAim::ForceTrauma);
    let weapon_defense_bonus = take_weapon_defense_bonus(
        &mut combatants[defender_idx], is_ranged, defender_state.trauma_remaining_seconds,
    );
    let (
        defense_mod,
        ranged_defense_mod,
        shield_active,
        shield_defense_bonus,
        shield_cover_value,
        trauma_incapacitated,
        defender_weapon_speed,
        defender_superior_defense,
        defender_edge_counter,
        defender_six_paths,
        defender_unbreakable_wall,
        defender_falling_sun,
    ) = {
        let defender = &combatants[defender_idx];
        (
            if !is_ranged || defender.sheet.defense.prescience {
                base_defense_modifier(defender, false) + defender_regenstat_bonus
                    + defender_initial_attack_bonus + chronoblur_melee_bonus
            } else { 0 },
            if is_ranged {
                base_defense_modifier(defender, true) + defender_regenstat_bonus + defender_initial_attack_bonus
            } else { 0 },
            defender_state.shield_intact,
            if defender_state.shield_intact {
                defender.apply_i32(StatIdI32::ShieldDefenseBonus, defender.sheet.defense.shield_defense_bonus)
            } else { 0 },
            if defender_state.shield_intact {
                defender.sheet.defense.shield_cover_value.map(|v| defender.apply_i32(StatIdI32::ShieldCoverValue, v))
            } else { None },
            defender_state.trauma_remaining_seconds > 0
                || combatants[defender_idx]
                    .state
                    .magic
                    .restricted_defense(combatants[defender_idx].magic.talents),
            defender.apply_f32(StatIdF32::WeaponSpeed, defender.sheet.offense.weapon.speed),
            defender_rules.has(StatIdI32::FlagSuperiorDefense),
            defender_rules.has(StatIdI32::FlagEdgeCounter),
            defender_rules.has(StatIdI32::FlagSixPathsStyle),
            defender_rules.has(StatIdI32::FlagUnbreakableWallStyle),
            defender_rules.has(StatIdI32::FlagFallingSunStyle),
        )
    };

    let shield_defense_bonus = if shield_active {
        let base = if is_ranged { 0 } else { 4 };
        base + shield_defense_bonus
    } else {
        0
    };

    let (attack_die, attack_first) = equipment_roll(20, attacker_falling_sun, weapon.attack_penetrates_early, rng);
    let defense_sides = defense_die_sides(
        is_ranged,
        defender_state.moved_last_tick,
        shield_active,
        trauma_incapacitated
            || combatants[defender_idx]
                .state
                .magic
                .restricted_defense(combatants[defender_idx].magic.talents),
        combatants[defender_idx]
            .sheet
            .maneuvers
            .offensive_dualwielding_defense_penalty,
    );
    let mut attack_roll = attack_die + attack_bonus + range_mod;
    let mut use_shield_for_ranged = false;
    let (defense_mod_used, shield_defense_bonus_used) = if is_ranged {
        let (base, shield, use_shield) = ranged_defense_choice(ranged_defense_mod,
            shield_defense_bonus, shield_active, defender_fight_defensively_bonus);
        use_shield_for_ranged = use_shield;
        (base, shield)
    } else {
        (
            defense_mod + defender_fight_defensively_bonus,
            shield_defense_bonus,
        )
    };
    // Mount movement protects the rider with either ranged defense option and in melee.
    let defense_mod_used = defense_mod_used + common_defense_bonus(&combatants[defender_idx]);
    if is_ranged && use_shield_for_ranged {
        if let Some(cap) = shield_cover_value {
            attack_roll = attack_roll.min(cap);
        }
    }
    let (defense_die, defense_first, other_defense_die) = roll_defense(
        defense_sides, defender_falling_sun,
        defense_penetrates_early(&combatants[defender_idx], is_ranged, if is_ranged { use_shield_for_ranged } else { shield_active }),
        !is_ranged && defender_rules.has(StatIdI32::FlagTwinVigilStyle), rng,
    );
    let defense_roll = defense_die
        + defense_mod_used
        + weapon_defense_bonus
        + shield_defense_bonus_used
        + defender_called_shot_bonus;
    let called_shot_precision_target = if attacker_called_shot {
        defense_roll + attacker_called_shot_precision_bonus
    } else {
        defense_roll
    };
    let roll = AttackRollBreakdown {
        fumble_rolls: fumble_choice(attack_first, weapon.choose_fumble, rng),
        attack_die,
        defense_die,
        other_defense_die,
        attack_bonus,
        range_mod,
        defense_base: defense_mod_used,
        weapon_defense_bonus,
        shield_defense_bonus: shield_defense_bonus_used,
        attack_total: attack_roll,
        defense_total: defense_roll,
    };
    combatants[defender_idx].state.aggressive_defense_pending = false;
    let mut damage = 0;
    let mut hit = false;
    let mut shield_block = false;
    let mut shield_damage = 0;
    let mut knockback_ft = 0.0;
    let mut trauma_seconds = None;
    let mut impact = ImpactTotals::default();
    let detailed = combatants[attacker_idx].state.prepared.is_none();
    let mut damage_breakdown = None;
    let mut shield_damage_breakdown = None;
    let mut assassination = None;
    let mut critical = None;
    let mut crit_min_roll = {
        let attacker = &combatants[attacker_idx];
        attacker.apply_i32(StatIdI32::CritMinRoll, weapon.crit_min_roll)
    };
    if is_ranged {
        if let Some(ranged_min) = weapon.crit_min_roll_ranged {
            let ranged_min = {
                let attacker = &combatants[attacker_idx];
                attacker.apply_i32(StatIdI32::CritMinRoll, ranged_min)
            };
            crit_min_roll = crit_min_roll.min(ranged_min);
        }
    }
    let traditional_crit = attack_first >= crit_min_roll;
    let mut counter_attack = None;

    let mut attack_hits = if attacker_called_shot {
        attack_roll > defense_roll
    } else {
        attack_roll >= defense_roll
    };
    let mut called_shot_precise_hit =
        attacker_called_shot && attack_roll >= called_shot_precision_target;
    if traditional_crit && defense_first == 20 {
        if defense_roll > attack_roll {
            attack_hits = false;
            called_shot_precise_hit = false;
        } else if attack_roll > defense_roll {
            attack_hits = true;
            called_shot_precise_hit =
                attacker_called_shot && attack_roll >= called_shot_precision_target;
        }
    }
    if chronoblur_out_of_range {
        attack_hits = false;
        called_shot_precise_hit = false;
    }
    if attack_hits && is_ranged && combatants[defender_idx].sheet.defense.prescience {
        let passive_defense_roll =
            penetrating_roll(20, rng) + defense_mod + defender_fight_defensively_bonus;
        let difficulty = attack_roll - passive_defense_roll;
        if feat_of_agility_succeeds(&combatants[defender_idx], difficulty, rng) {
            attack_hits = false;
            called_shot_precise_hit = false;
        }
    }
    let crit_trigger = CriticalTrigger::for_attack(
        traditional_crit
            || (called_shot_precise_hit && attacker_rules.has(StatIdI32::FlagOnePathPiercingStyle)),
        !is_ranged && weapon.rose_of_arach,
        attack_roll - defense_roll,
    );
    let is_critical = crit_trigger != CriticalTrigger::None;
    let precognition_triggered = attack_hits
        && !is_ranged
        && combatants[defender_idx].sheet.defense.precognition
        && combatants[defender_idx].state.has_escape_space()
        && feat_of_agility_succeeds(&combatants[defender_idx], attack_roll - defense_roll, rng);
    let armeroci_opening = attacker_armeroci
        && !is_ranged
        && combatants[attacker_idx]
            .state
            .armeroci_opening_strike_available;
    if attacker_armeroci && !is_ranged {
        combatants[attacker_idx]
            .state
            .armeroci_opening_strike_available = false;
    }

    if attack_hits {
        let (armor_dr, natural_dr, armor_is_heavy, armor_penetration) =
            impact_armor(&combatants[defender_idx], base_penetration, attacker_rules);
        let knockback_rule = super::knockback_rule_for_attack(
            &combatants[attacker_idx], &combatants[defender_idx], Some(weapon_slot),
            is_ranged, attack_mode == AttackMode::Charge,
        );
        hit = true;
        let mut rolled_damage = roll_mounted_weapon_damage_with_multiplier(
            &weapon, mounted_plan, use_jab, false, iron_multiplier, average_damage, rng);
        if !average_damage && is_critical && defender_rules.has(StatIdI32::FlagDefiant) {
            rolled_damage = rolled_damage.min(roll_mounted_weapon_damage_with_multiplier(
                &weapon, mounted_plan, use_jab, false, iron_multiplier, average_damage, rng));
        }
        let halve_jab_damage = use_jab && weapon.halves_damage_for_attack();
        let mut raw = rolled_damage + strength_damage;
        if halve_jab_damage {
            raw /= 2;
        }
        if weapon.halve_damage {
            raw /= 2;
        }
        raw += damage_penalty;
        if raw < 0 {
            raw = 0;
        }
        if armeroci_opening {
            let extra_damage = {
                let extra_dice = opening_engagement_extra_dice(&combatants[attacker_idx]);
                let cache = combatants[attacker_idx].state.weapon_cache_mut(weapon_slot);
                roll_extra_damage_cached(
                    cache,
                    weapon.as_ref(),
                    use_jab,
                    extra_dice * iron_multiplier,
                    use_jab || weapon.force_nonpenetrating_damage,
                    average_damage,
                    rng,
                )
            };
            raw += extra_damage;
        }
        if attack_mode == AttackMode::HoldAtBay && !use_jab {
            damage = 0;
            knockback_ft = 0.0;
        } else {
            let armor_ignored = called_shot_precise_hit || weapon.ignore_all_dr || gravesend_ignores_armor;
            let effective_dr = if armor_ignored {
                if weapon.ignore_all_dr {
                    0
                } else {
                    natural_dr.max(0)
                }
            } else if armor_dr >= 5 || armor_is_heavy {
                (armor_dr - armor_penetration).max(0)
            } else {
                armor_dr
            };
            let close_damage =
                close_hit_damage(&weapon, strength_damage + damage_penalty).filter(|_| {
                    attack_roll - defense_roll < weapon.use_close_hit_margin_less_than
                });
            if let Some(damage) = close_damage {
                // Replace the entire weapon pool, including its built-in flat term.
                rolled_damage = damage.roll(rng, average_damage, iron_multiplier);
                raw = damage.raw_damage(rolled_damage);
            }
            let raw_base = raw;
            let defender_hp_before = combatants[defender_idx].state.hp;
            let mut crit_effect = None;
            let mut crit_extra_damage = 0;
            let mut crit_trauma_seconds = None;
            if is_critical || attacker_hobbler {
                let reaper_multiplier = reaper_extra_dice_multiplier(attacker_rules, Some(&weapon));
                let defender = &combatants[defender_idx];
                let defender_crit_severity_reduction = defender.apply_i32(StatIdI32::IncomingCritSeverityReduction, 0).max(0)
                    + if armor_ignored { 0 } else { defender.sheet.defense.covered_crit_reduction };
                let critical_defenses = effective_rules(defender, CRITICAL_DEFENSE_RULES);
                let defender_halves_crit_extra_damage = critical_defenses.has(StatIdI32::FlagIncomingCritExtraDamageHalved);
                let defender_ignore_ancillary_crit_effects = critical_defenses.has(StatIdI32::FlagIgnoreAncillaryCritEffects);
                let severity_defense_roll = if armor_ignored {
                    called_shot_precision_target
                } else {
                    defense_roll
                };
                let severity_damage = if halve_aggressive_damage { raw_base / 2 } else { raw_base };
                let crit_dr = defender.dr_for_critical(severity_damage, effective_dr, weapon.ignore_all_dr);
                let severity = (attack_roll - severity_defense_roll + severity_damage - crit_dr + {
                    let attacker = &combatants[attacker_idx];
                    attacker.apply_i32(StatIdI32::CritSeverityBonus, weapon.crit_severity_bonus)
                } - defender_crit_severity_reduction)
                    .max(1);
                let mut effect = apply_ancillary_critical_immunity(
                    crit_trigger.effect(severity),
                    is_critical
                        && weapon.hacking_or_piercing
                        && defender_ignore_ancillary_crit_effects,
                );
                effect.extra_dice *= reaper_multiplier;
                if effect.instant_kill {
                    crit_effect = Some(effect);
                } else {
                    let extra_dice = if attacker_hobbler {
                        0
                    } else {
                        effect.extra_dice
                    };
                    crit_extra_damage = if extra_dice > 0 {
                        let cache = combatants[attacker_idx].state.weapon_cache_mut(weapon_slot);
                        let rolled = roll_extra_damage_cached(
                            cache,
                            weapon.as_ref(),
                            use_jab,
                            extra_dice * iron_multiplier,
                            use_jab || weapon.force_nonpenetrating_damage,
                            average_damage,
                            rng,
                        );
                        if defender_halves_crit_extra_damage {
                            rolled / 2
                        } else {
                            rolled
                        }
                    } else {
                        0
                    };
                    raw += crit_extra_damage;
                    crit_effect = Some(effect);
                }
            }
            if halve_aggressive_damage {
                raw /= 2;
            }
            let effective_dr = combatants[defender_idx].dr_for_wound(
                raw, effective_dr, weapon.ignore_all_dr, now as u32,
            );
            damage = (raw - effective_dr).max(0);
            if damage > 0 {
                damage += weapon.internal_hemorrhage_damage.max(0);
            }
            if precognition_triggered {
                damage /= 2;
            }
            if !defender_infinite_hp {
                combatants[defender_idx].state.hp -= damage;
            }
            knockback_ft = knockback_rule.distance_ft(raw);

            if let Some(effect) = crit_effect {
                if effect.instant_kill {
                    if !defender_infinite_hp {
                        combatants[defender_idx].state.hp = 0;
                        damage = defender_hp_before.max(0);
                    }
                    critical = Some(CriticalHit {
                        severity: effect.severity,
                        extra_dice: if attacker_hobbler {
                            0
                        } else {
                            effect.extra_dice
                        },
                        extra_damage: crit_extra_damage,
                        speed_reset: effect.speed_reset,
                        trauma_seconds: None,
                        instant_kill: true,
                    });
                } else {
                    if effect.auto_trauma {
                        let forced = TRAUMA_DICE.roll(rng, false) * 60;
                        let applied = apply_trauma_duration(combatants, defender_idx, forced);
                        crit_trauma_seconds = Some(applied);
                    }
                    if effect.speed_reset && crit_trauma_seconds.is_none() {
                        let reset_time = now + defender_weapon_speed.max(1.0);
                        combatants[defender_idx]
                            .state
                            .set_next_attack_time(WeaponSlot::Primary, Some(reset_time));
                        combatants[defender_idx]
                            .state
                            .set_next_attack_time(WeaponSlot::Secondary, Some(reset_time));
                    }
                    critical = Some(CriticalHit {
                        severity: effect.severity,
                        extra_dice: if attacker_hobbler {
                            0
                        } else {
                            effect.extra_dice
                        },
                        extra_damage: crit_extra_damage,
                        speed_reset: effect.speed_reset,
                        trauma_seconds: crit_trauma_seconds,
                        instant_kill: false,
                    });
                }
            }

            if critical
                .as_ref()
                .map(|crit| crit.instant_kill)
                .unwrap_or(false)
            {
                trauma_seconds = None;
            } else {
                (trauma_seconds, assassination) = weapon_trauma(&mut combatants[defender_idx], damage, reduction, gravesend_forces_trauma, rng);
                if let Some(crit) = critical.as_mut() {
                    if let Some(crit_seconds) = crit.trauma_seconds {
                        trauma_seconds = Some(
                            trauma_seconds.map_or(crit_seconds, |base| base.max(crit_seconds)),
                        );
                        crit.trauma_seconds = trauma_seconds;
                    }
                }
            }
            impact = ImpactTotals::direct(raw, effective_dr);
            damage_breakdown = detailed.then(|| DamageBreakdown {
                rolled_damage,
                strength_damage,
                raw_damage: raw,
                armor_dr: if weapon.ignore_all_dr {
                    0
                } else if armor_ignored {
                    natural_dr
                } else {
                    armor_dr
                },
                armor_penetration: if armor_ignored || weapon.ignore_all_dr {
                    0
                } else {
                    armor_penetration
                },
                effective_armor_dr: effective_dr,
                final_damage: damage,
            });
        }
    } else if shield_active && !is_ranged {
        let miss_margin = defense_roll - attack_roll;
        let shield_block_window = if defender_six_paths {
            SIX_PATHS_SHIELD_BLOCK_WINDOW
        } else {
            DEFAULT_SHIELD_BLOCK_WINDOW
        };
        if miss_margin < shield_block_window {
            let (armor_dr, natural_dr, armor_is_heavy, armor_penetration) =
                impact_armor(&combatants[defender_idx], base_penetration, attacker_rules);
            let knockback_rule = super::knockback_rule_for_attack(
                &combatants[attacker_idx], &combatants[defender_idx], Some(weapon_slot),
                is_ranged, attack_mode == AttackMode::Charge,
            );
            shield_block = true;
            let (rolled_damage, raw) = shield_block_raw_damage(
                &weapon,
                mounted_plan,
                strength_damage,
                damage_penalty,
                1,
                average_damage,
                rng,
            );
            let raw = if halve_aggressive_damage { raw / 2 } else { raw };
            shield_damage = raw;
            knockback_ft = knockback_rule.distance_ft(raw);
            let effective_shield_dr = if weapon.ignore_all_dr { 0 } else { combatants[defender_idx].apply_i32(StatIdI32::ShieldDr, combatants[defender_idx].sheet.defense.shield_dr) };
            let shield_after_dr = (raw - effective_shield_dr).max(0);

            let effective_dr = if weapon.ignore_all_dr {
                0
            } else if gravesend_ignores_armor {
                natural_dr.max(0)
            } else if armor_dr >= 5 || armor_is_heavy {
                (armor_dr - armor_penetration).max(0)
            } else {
                armor_dr
            };
            let effective_dr = combatants[defender_idx].dr_for_wound(
                shield_after_dr, effective_dr, weapon.ignore_all_dr, now as u32,
            );
            let hp_damage = (shield_after_dr - effective_dr).max(0);
            if hp_damage > 0 {
                if !defender_infinite_hp {
                    combatants[defender_idx].state.hp -= hp_damage;
                }
                (trauma_seconds, assassination) = weapon_trauma(&mut combatants[defender_idx], hp_damage, reduction, gravesend_forces_trauma, rng);
            }

            let breakage_raw = if defender_unbreakable_wall {
                (raw - effective_shield_dr).max(0)
            } else {
                raw
            };
            let shield_broken = shield_breaks(&combatants[defender_idx], breakage_raw, rng);
            if shield_broken {
                combatants[defender_idx].state.shield_intact = false;
            }
            damage = hp_damage;
            impact = ImpactTotals::shield(raw, effective_dr, effective_shield_dr, shield_broken);
            shield_damage_breakdown = detailed.then(|| ShieldDamageBreakdown {
                rolled_damage,
                strength_damage,
                raw_damage: raw,
                shield_dr: effective_shield_dr,
                armor_dr: if weapon.ignore_all_dr { 0 } else { armor_dr },
                armor_penetration: if weapon.ignore_all_dr { 0 } else { armor_penetration },
                effective_armor_dr: effective_dr,
                hp_damage,
                shield_broken,
            });
        }
    }

    if combatants[defender_idx].arborite.warrior_woad {
        combatants[defender_idx].trigger_warrior_woad(damage, hit && weapon.hacking_or_piercing, rng);
    }

    super::magic::on_attack_resolved(
        combatants,
        attacker_idx,
        defender_idx,
        now,
        hit,
        damage,
        weapon_slot,
        is_ranged,
        &roll,
    );

    if attack_mode == AttackMode::Charge {
        apply_charge_defense_penalty(combatants, attacker_idx);
    }
    if STYLES && possible.has(StatIdI32::FlagRegenstatStyle) {
        update_regenstat_on_exchange(combatants, attacker_idx, defender_idx, hit);
    }
    if attacker_three_mountains {
        if hit {
            combatants[attacker_idx].state.three_mountains_hit_streak += 1;
            if combatants[attacker_idx].state.three_mountains_hit_streak >= 3 {
                combatants[defender_idx].state.force_trauma_roll_20 = true;
            }
        } else {
            combatants[attacker_idx].state.three_mountains_hit_streak = 0;
        }
    }

    if !hit
        && knockback_ft == 0.0
        && combatants[defender_idx].magic_can_attack(WeaponSlot::Primary, now)
        && combatants[attacker_idx].state.hp > 0
        && combatants[defender_idx].state.hp > 0
        && !combatants[defender_idx].sheet.maneuvers.passive
        && defense_roll > attack_roll
    {
        let defender_reach = combatants[defender_idx].effective_reach();
        let perfect_in_reach = distance_ft <= defender_reach;
        let near_in_reach = distance_ft <= 5.0;
        let near_perfect_min = if defender_superior_defense { 18 } else { 19 };
        if defense_first == 20 && perfect_in_reach {
            counter_attack = Some(resolve_counter_attack(
                combatants,
                defender_idx,
                attacker_idx,
                now,
                WeaponSlot::Primary,
                true,
                false,
                true,
                defender_edge_counter,
                false,
                1,
                rng,
            ));
        } else if roll.both_defenses_win() {
            // Keep perfect-defense benefits above. A double win upgrades a
            // near-perfect punch to a polearm strike, never a second counter.
            counter_attack = resolve_style_strike(
                combatants, defender_idx, attacker_idx, WeaponSlot::Primary, distance_ft, now, rng,
            );
        } else if defense_first >= near_perfect_min && defense_first < 20 && near_in_reach {
            if combatants[defender_idx].sheet.defense.eyesmite {
                counter_attack = Some(resolve_eyesmite(
                    combatants,
                    defender_idx,
                    attacker_idx,
                    now,
                    rng,
                ));
            } else {
                let defender_weapon = &combatants[defender_idx].sheet.offense.weapon;
                let offhand_small = combatants[defender_idx]
                    .sheet
                    .maneuvers
                    .offensive_dualwielding
                    && combatants[defender_idx]
                        .sheet
                        .offense
                        .offhand
                        .as_ref()
                        .map(|offhand| offhand.weapon.is_small_weapon && !offhand.weapon.is_unarmed)
                        .unwrap_or(false);
                let (use_weapon, weapon_slot) = if offhand_small {
                    (true, WeaponSlot::Secondary)
                } else {
                    (
                        defender_weapon.is_small_weapon && !defender_weapon.is_unarmed,
                        WeaponSlot::Primary,
                    )
                };
                let superior_unarmed = defender_superior_defense && !use_weapon;
                counter_attack = Some(resolve_counter_attack(
                    combatants,
                    defender_idx,
                    attacker_idx,
                    now,
                    weapon_slot,
                    use_weapon,
                    !use_weapon,
                    use_weapon,
                    false,
                    superior_unarmed,
                    1,
                    rng,
                ));
            }
        }
    }
    if counter_attack.is_none()
        && defender_returner
        && combatants[defender_idx].magic_can_attack(WeaponSlot::Primary, now)
        && combatants[defender_idx].state.returner_counter_available
        && combatants[defender_idx].state.trauma_remaining_seconds <= 0
        && combatants[attacker_idx].state.hp > 0
        && combatants[defender_idx].state.hp > 0
        && !combatants[defender_idx].sheet.maneuvers.passive
    {
        let defender_reach = combatants[defender_idx].effective_reach();
        if !is_ranged && distance_ft <= defender_reach {
            let returner_multiplier =
                if combatants[defender_idx].state.returner_double_counter_ready {
                    2
                } else {
                    1
                };
            counter_attack = Some(resolve_counter_attack(
                combatants,
                defender_idx,
                attacker_idx,
                now,
                WeaponSlot::Primary,
                true,
                false,
                true,
                false,
                false,
                returner_multiplier,
                rng,
            ));
            combatants[defender_idx].state.returner_counter_available = false;
            combatants[defender_idx].state.returner_double_counter_ready = false;
        }
    }

    if hit || shield_block {
        apply_knockback_recovery(
            &mut combatants[defender_idx],
            knockback_ft,
            now,
            defender_weapon_speed,
            attacker_hammerer,
        );
    }

    if !is_ranged {
        combatants[attacker_idx].state.charge_distance_ft = 0.0;
        combatants[attacker_idx]
            .state
            .charge_threshold_started_within_20ft = false;
    }

    let defender_hp_after = combatants[defender_idx].state.hp;
    let additional_counters = if STYLES && (possible.has(StatIdI32::FlagLeftHandOfEvoniaStyle)
        || possible.has(StatIdI32::FlagTwinVigilStyle))
    {
        let extra_parry = (!hit && !is_ranged
            && combatants[defender_idx].combat_flag_active(StatIdI32::FlagLeftHandOfEvoniaStyle))
            .then_some((defender_idx, attacker_idx, WeaponSlot::Secondary));
        resolve_style_replies(combatants, extra_parry, counter_attack.as_ref(), distance_ft, now, rng)
    } else { Vec::new() };
    let trauma_applied = trauma_seconds.is_some();
    AttackOutcome {
        impact,
        is_aggressive,
        damage_source,
        attacker_idx,
        defender_idx,
        knockback_ft,
        hit,
        shield_block,
        damage,
        shield_damage,
        hold_at_bay: attack_mode == AttackMode::HoldAtBay,
        weapon_slot,
        use_jab,
        is_ranged,
        assassination,
        trauma_applied,
        trauma_seconds,
        roll,
        damage_breakdown,
        shield_damage_breakdown,
        defender_hp_after,
        critical,
        precognition_triggered,
        counter_attack,
        additional_counters,
    }
}

fn apply_charge_defense_penalty(combatants: &mut [Combatant], attacker_idx: usize) {
    let dex_bonus = combatants[attacker_idx]
        .sheet
        .defense
        .dex_defense_bonus
        .max(0);
    let state = &mut combatants[attacker_idx].state;
    state
        .active_effects
        .retain(|effect| effect.id != CHARGE_DEFENSE_EFFECT_ID);
    if dex_bonus == 0 {
        return;
    }
    let mut effect = TemporaryEffect::new(CHARGE_DEFENSE_EFFECT_ID, CHARGE_DEFENSE_PENALTY_SECONDS);
    effect
        .modifiers
        .add_i32(StatIdI32::DefenseMod, ModifierOpI32::Add(-dex_bonus));
    state.add_effect(effect);
}

pub(crate) fn resolve_knock_aside(
    combatants: &mut [Combatant],
    attacker_idx: usize,
    defender_idx: usize,
    state_snapshot: Option<&CombatRoundSnapshot>,
    rng: &mut impl Rng,
) -> KnockAsideOutcome {
    let running_penalty = if combatants[attacker_idx].state.whistling_wind_running
        || combatants[attacker_idx].state.whistling_wind_next_attack_penalty { 4 } else { 0 };
    combatants[attacker_idx].state.whistling_wind_next_attack_penalty = false;
    let tactical_attack_penalty = combatants[attacker_idx]
        .state
        .tactical_next_attack_penalty
        .max(0);
    combatants[attacker_idx].state.tactical_next_attack_penalty = 0;
    let defender_state = state_snapshot
        .and_then(|snapshot| snapshot.get(defender_idx))
        .copied()
        .unwrap_or_else(|| AttackStateSnapshot::capture(&combatants[defender_idx], attacker_idx));
    combatants[attacker_idx].state.weapon_defense_spent = false;
    let weapon_defense_bonus = take_weapon_defense_bonus(
        &mut combatants[defender_idx], false, defender_state.trauma_remaining_seconds,
    );
    let attacker = &combatants[attacker_idx];
    let defender = &combatants[defender_idx];
    let attacker_fight_defensively_penalty = fight_defensively_attack_penalty(attacker);
    let defender_fight_defensively_bonus = fight_defensively_defense_bonus(defender);
    let defender_called_shot_penalty = called_shot_defense_penalty(defender);
    let attack_die = equipment_roll(20, false, attacker.sheet.offense.weapon.attack_penetrates_early, rng).0;
    let attack_bonus = attacker.sheet.offense.attack_bonus
        + attacker.intimidation_penalty()
        - attacker_fight_defensively_penalty
        - tactical_attack_penalty
        - running_penalty;
    let attack_roll = attack_die + attack_bonus;
    let defense_die = equipment_roll(
        defense_die_sides(
            false,
            defender_state.moved_last_tick,
            false,
            defender_state.trauma_remaining_seconds > 0
                || combatants[defender_idx]
                    .state
                    .magic
                    .restricted_defense(combatants[defender_idx].magic.talents),
            defender
                .sheet
                .maneuvers
                .offensive_dualwielding_defense_penalty,
        ),
        false, defense_penetrates_early(defender, false, false), rng,
    ).0;

    let defense_base = defender
        .apply_i32(StatIdI32::DefenseMod, defender.sheet.defense.defense_mod)
        + defender_fight_defensively_bonus
        - defender_called_shot_penalty
        + defender_state.movement_defense_bonus();
    let defense_roll = defense_die + defense_base + weapon_defense_bonus;
    combatants[defender_idx].state.aggressive_defense_pending = false;
    let success = attack_roll >= defense_roll;
    let roll = KnockAsideRollBreakdown {
        attack_die,
        defense_die,
        attack_bonus,
        defense_base,
        weapon_defense_bonus,
        attack_total: attack_roll,
        defense_total: defense_roll,
    };
    KnockAsideOutcome { success, roll }
}

fn shield_breaks(defender: &Combatant, raw: i32, rng: &mut impl Rng) -> bool {
    let Some(steps) = &defender.sheet.defense.shield_breakage else { return false };
    let tier = defender.state.prepared.as_ref().and_then(|p| p.break_tier(raw))
        .unwrap_or_else(|| super::prepared_fighter::shield_tier(steps, raw));
    match tier {
        0 => false,
        4 => true,
        n => breakage_roll(steps[usize::from(n) - 1], rng),
    }
}

fn breakage_roll(step: ShieldBreakageStep, rng: &mut impl Rng) -> bool {
    if let Some(modifier) = step.save_mod {
        let attacker_roll = penetrating_roll(20, rng);
        let defender_roll = penetrating_roll(20, rng) + modifier;
        attacker_roll >= defender_roll
    } else {
        true
    }
}
