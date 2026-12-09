use super::*;
use crate::core::magic::{AutoCast, SpellCastAi};
use crate::data;
use AbilityQuality::*;

const JSON: &str = include_str!("../../../data/sim/npc_talent_spending.json");

struct Fixture {
    weapons: WeaponCatalog,
    armor: ArmorCatalog,
    shields: ShieldCatalog,
    talents: TalentCatalog,
    rules: NpcTalentRules,
}

impl Fixture {
    fn new() -> Self {
        let (weapons, armor, shields) = data::load_catalogs().unwrap();
        let talents = data::load_talents(data::TALENTS_PATH).unwrap();
        let rules = NpcTalentRules::parse(JSON, &talents).unwrap();
        Self {
            weapons,
            armor,
            shields,
            talents,
            rules,
        }
    }
    fn set_order(&mut self, order: serde_json::Value) {
        let mut config: serde_json::Value = serde_json::from_str(JSON).unwrap();
        config["priority"] = serde_json::json!([{"group":"test"}]);
        config["groups"] = serde_json::json!({"test":order});
        self.rules = NpcTalentRules::parse(&config.to_string(), &self.talents).unwrap();
    }

    fn player(&self, weapon: &str) -> PlayerConfig {
        let index = self
            .weapons
            .entries()
            .iter()
            .position(|w| w.name == weapon)
            .unwrap();
        let mut p = PlayerConfig::new("NPC", self.weapons.id_from_index(index).unwrap());
        p.npc_mode = Some(Default::default());
        p.apply_npc_progression(&[]);
        p
    }
    fn spend(&self, p: &mut PlayerConfig) -> String {
        self.rules
            .spend(
                p,
                &self.weapons,
                &self.armor,
                &self.shields,
                &[],
                &self.talents,
            )
            .unwrap()
    }
}

#[test]
fn quality_grants_use_the_attained_level_and_separate_growth() {
    let f = Fixture::new();
    for (quality, expected) in [
        (Common, [35, 95, 170, 270, 370]),
        (Normal, [40, 120, 220, 320, 420]),
        (Elite, [45, 125, 225, 350, 475]),
        (Heroic, [50, 130, 255, 405, 580]),
    ] {
        assert_eq!(
            [1, 5, 10, 15, 20].map(|l| f.rules.budget(l, (quality, quality))),
            expected
        );
    }
    let mut p = f.player("Fist");
    p.npc_mode.as_mut().unwrap().separate_progression = Some(super::super::AbilityChoice {
        quality: Heroic,
        ..Default::default()
    });
    let qualities = p.npc_mode.as_ref().unwrap().bp_qualities();
    assert_eq!(f.rules.budget(1, qualities), 35);
    assert_eq!(f.rules.budget(20, qualities), 565);
}

#[test]
fn buys_for_weapon_and_armor_and_banks_for_next_priority() {
    let mut f = Fixture::new();
    f.set_order(serde_json::json!([
        {"talent":"power_attack","min":{"power_attack_weapon":1,"power_attack_damage":3},"max":{"power_attack_accuracy_lost":1}},
        {"talent":"heavy_armor_optimization","min":{"heavy_armor":1}},
        {"talent":"damage_bonus_weapon"}
    ]));
    let mut p = f.player("Greataxe");
    p.strength_base = 18;
    p.dex_base = 10;
    p.intelligence = 10;
    p.armor_id = f
        .armor
        .id_from_index(
            f.armor
                .entries()
                .iter()
                .position(|a| {
                    a.armor
                        .as_ref()
                        .is_some_and(|a| a.armor_type == ArmorType::Heavy)
                })
                .unwrap(),
        )
        .unwrap();
    let msg = f.spend(&mut p);
    assert_eq!(p.talents.len(), 1);
    assert_eq!(p.talents[0].id, "power_attack");
    assert!(
        msg.contains("5 of 35 BP banked")
            && msg.contains("Heavy Armor Optimization needs 20 more BP")
    );
    let talents = p.talents.clone();
    f.spend(&mut p);
    assert_eq!(p.talents, talents);
    p.level = 2;
    assert!(f.spend(&mut p).contains("20 of 50 BP banked"));
    p.level = 3;
    f.spend(&mut p);
    assert_eq!(p.talents[1].id, "heavy_armor_optimization");
    assert_eq!(p.talents[2].weapon.as_deref(), Some("Greataxe"));
}

#[test]
fn direct_generation_matches_level_clicks_and_rewinds_generated_purchases() {
    let f = Fixture::new();
    let mut p = f.player("Short sword");
    p.shield_id = f
        .shields
        .id_from_index(
            f.shields
                .entries()
                .iter()
                .position(|s| s.shield.is_some())
                .unwrap(),
        )
        .unwrap();
    // An existing style, including one with a stale catalog price, is free.
    p.talents.push(TalentSelection {
        id: "whistling_wind".into(),
        weapon: None,
        rank: 1,
        ignore_level_requirement: false,
    });
    let mut direct = p.clone();
    let mut at_one = Vec::new();
    for level in 1..=9 {
        p.level = level;
        p.apply_npc_progression(&[]);
        f.spend(&mut p);
        if level == 1 {
            at_one = p.talents.clone();
        }
        assert!(!player_has_talent(&p, "shield_specialization") || level >= 3);
        assert!(!player_has_talent(&p, "shield_master"));
    }
    direct.level = 9;
    direct.apply_npc_progression(&[]);
    f.spend(&mut direct);
    assert_eq!(p.talents, direct.talents);
    direct.level = 1;
    direct.apply_npc_progression(&[]);
    assert_eq!(direct.talents, at_one);
    assert_eq!(p.talents[0].id, "whistling_wind");
}

#[test]
fn json_order_and_prices_control_purchases_and_invalid_rules_are_rejected() {
    let mut f = Fixture::new();
    let mut config: serde_json::Value = serde_json::from_str(JSON).unwrap();
    config["priority"] = serde_json::json!([{"group":"opening"}]);
    config["groups"] = serde_json::json!({"opening":[{"talent":"tough_as_nails"}]});
    config["bp_grants"][0]["common"] = 20.into();
    f.rules = NpcTalentRules::parse(&config.to_string(), &f.talents).unwrap();
    let mut p = f.player("Shortbow");
    assert!(f.spend(&mut p).contains("0 of 20 BP banked"));
    assert_eq!(p.talents[0].id, "tough_as_nails");
    config["groups"]["opening"][0]["talent"] = "whistling_wind".into();
    assert!(NpcTalentRules::parse(&config.to_string(), &f.talents).is_err());
}

#[test]
fn spell_policy_does_not_change_physical_purchases_or_the_opening_weapon() {
    let f = Fixture::new();
    let mut archer = f.player("Fist");
    archer.level = 20;
    archer.npc_mode.as_mut().unwrap().starting.quality = Heroic;
    archer.apply_npc_progression(&[]);
    archer.ranged_weapon_setup =
        Some(serde_json::from_value(serde_json::json!({"weapon":"Longbow"})).unwrap());
    archer.magic.learn_spell("echo_strike");
    archer
        .magic
        .spell_ai
        .insert("echo_strike".into(), SpellCastAi::AsOftenAsPossible);
    let mut caster = archer.clone();
    archer.magic.auto_cast = AutoCast::Manual;
    f.spend(&mut archer);
    f.spend(&mut caster);
    assert_eq!(archer.talents, caster.talents);
    assert!(caster.magic.knows_spell("echo_strike"));
    assert!(
        caster
            .talents
            .iter()
            .any(|t| t.id == "crack_shot" && t.weapon.as_deref() == Some("Longbow"))
    );
    assert!(
        caster
            .talents
            .iter()
            .all(|t| t.weapon.as_deref() != Some("Fist"))
    );

    let mut dual = f.player("Short sword");
    dual.level = 20;
    dual.npc_mode.as_mut().unwrap().starting = super::super::AbilityChoice {
        archetype: "Acrobat".into(),
        quality: Heroic,
    };
    dual.apply_npc_progression(&[]);
    dual.offhand_weapon_id = Some(dual.weapon_id);
    dual.offensive_dualwielding = true;
    f.spend(&mut dual);
    assert!(player_has_talent(&dual, "two_weapon_fighting"));
}

#[test]
fn bundled_priorities_only_buy_implemented_nonmagical_talents() {
    let f = Fixture::new();
    for rule in f.rules.groups.values().flatten() {
        let spec = find_talent(&f.talents, &rule.talent).unwrap();
        assert!(!spec.category.eq_ignore_ascii_case("Magic"), "{}", spec.id);
        assert!(
            !spec
                .effects
                .iter()
                .any(|effect| matches!(effect, TalentEffect::MagicTalent { .. })),
            "{}",
            spec.id
        );
        assert!(talent_is_implemented(spec), "{}", spec.id);
    }
    let mut p = f.player("Staff");
    p.talents.push(TalentSelection {
        id: "combat_casting".into(),
        rank: 1,
        weapon: None,
        ignore_level_requirement: false,
    });
    f.spend(&mut p);
    assert!(player_has_talent(&p, "combat_casting"));
}

#[test]
fn repeated_hit_point_purchases_have_one_receipt_entry_and_rewind_by_rank() {
    let mut f = Fixture::new();
    f.set_order(serde_json::json!([{"talent":"hit_point_bonus","rank":10}]));
    let mut p = f.player("Fist");
    p.level = 3;
    let receipt = f.spend(&mut p);
    assert_eq!(p.talents[0].rank, 6);
    assert_eq!(receipt.matches("Hit Point Bonus").count(), 2); // Purchases and next priority.
    assert!(receipt.contains("Hit Point Bonus ×6 (60 BP)"));
    p.level = 1;
    p.apply_npc_progression(&[]);
    assert_eq!(p.talents[0].rank, 3);
    assert!(f.spend(&mut p).starts_with("5 of 35 BP banked."));
}

#[test]
fn edited_rules_check_prerequisites_for_the_equipped_weapon_group() {
    let mut f = Fixture::new();
    let mut config: serde_json::Value = serde_json::from_str(JSON).unwrap();
    config["priority"] = serde_json::json!([{"group":"opening"}]);
    config["groups"]["opening"] = serde_json::json!([{"talent":"weapon_specialization"}]);
    f.rules = NpcTalentRules::parse(&config.to_string(), &f.talents).unwrap();
    let mut p = f.player("Greataxe");
    p.strength_base = 16;
    p.dex_base = 16;
    p.talents.push(TalentSelection {
        id: "weapon_focus".into(),
        weapon: Some("Blunt".into()),
        rank: 1,
        ignore_level_requirement: false,
    });
    f.spend(&mut p);
    assert_eq!(p.talents.len(), 1);
    p.talents[0].weapon = Some("Axes".into());
    f.spend(&mut p);
    assert_eq!(p.talents[1].id, "weapon_specialization");
    assert_eq!(p.talents[1].weapon.as_deref(), Some("Axes"));
}

#[test]
fn armor_dr_changes_defense_priority_and_quality_changes_reprice_the_build() {
    let mut f = Fixture::new();
    f.set_order(serde_json::json!([
        {"talent":"crack_shot","min":{"ranged":1}},
        {"talent":"light_armor_optimization","min":{"light_armor":1,"armor_dr":4}},
        {"talent":"dodge","min":{"dexterity":14}},
        {"talent":"hit_point_bonus","rank":10}
    ]));
    let mut npc = f.player("Longbow");
    npc.dex_base = 16;
    npc.npc_mode.as_mut().unwrap().starting.quality = Heroic;
    npc.armor_id = f
        .armor
        .id_from_index(
            f.armor
                .entries()
                .iter()
                .position(|a| {
                    a.armor.as_ref().is_some_and(|a| {
                        a.armor_type == ArmorType::Light && a.damage_reduction == 2
                    })
                })
                .unwrap(),
        )
        .unwrap();
    let mut improved_armor = npc.clone();
    improved_armor.armor_material_tier = 2;
    f.spend(&mut npc);
    f.spend(&mut improved_armor);
    assert_eq!(npc.talents[1].id, "dodge");
    assert_eq!(improved_armor.talents[1].id, "light_armor_optimization");

    npc.npc_mode.as_mut().unwrap().starting.quality = Common;
    assert!(f.spend(&mut npc).contains("0 of 35 BP banked"));
    assert_eq!(npc.talents.len(), 2);
    let mut restored: PlayerConfig =
        serde_json::from_value(serde_json::to_value(&npc).unwrap()).unwrap();
    f.spend(&mut restored);
    assert_eq!(restored.talents, npc.talents);
}

#[test]
fn only_selected_maneuvers_and_enabled_tactics_unlock_specialty_rules() {
    use crate::core::tactics::{TacticalAction, TacticalRule};

    let mut f = Fixture::new();
    f.set_order(serde_json::json!([
        {"talent":"precision_aiming","min":{"called_shots_planned":1}},
        {"talent":"combat_expertise","min":{"defensive_penalty":4}}
    ]));
    let mut p = f.player("Longsword");
    p.level = 4;
    p.apply_npc_progression(&[]);
    let mut called = TacticalRule::new(TacticalAction::CalledShot, vec![]);
    called.enabled = false;
    p.tactical_policy.rules = vec![
        called,
        TacticalRule::new(TacticalAction::FightDefensively { penalty: 6 }, vec![]),
    ];
    f.spend(&mut p);
    assert!(p.talents.is_empty());
    p.tactical_policy.enabled = true;
    f.spend(&mut p);
    assert!(player_has_talent(&p, "combat_expertise"));
    assert!(!player_has_talent(&p, "precision_aiming"));
    p.tactical_policy.rules[0].enabled = true;
    f.spend(&mut p);
    assert!(player_has_talent(&p, "precision_aiming"));
}

#[test]
fn trauma_condition_tracks_the_real_threshold_after_an_hp_purchase() {
    let mut f = Fixture::new();
    f.set_order(serde_json::json!([
        {"talent":"hit_point_bonus","improves":"trauma_threshold"}
    ]));
    let presets = NpcPresetCatalog::new(vec![]);
    let threshold = |player: &PlayerConfig| {
        build_combatant(
            player, &f.weapons, &f.armor, &f.shields, &presets, &f.talents,
        )
        .sheet
        .vitals
        .threshold_of_pain
    };
    let mut outcomes = [false; 2];
    for hp in 5..25 {
        let mut p = f.player("Short sword");
        p.base_hp = hp;
        let mut preview = p.clone();
        preview.talents.push(TalentSelection {
            id: "hit_point_bonus".into(),
            rank: 1,
            weapon: None,
            ignore_level_requirement: false,
        });
        let improves = threshold(&preview) > threshold(&p);
        outcomes[usize::from(improves)] = true;
        f.spend(&mut p);
        assert_eq!(player_has_talent(&p, "hit_point_bonus"), improves);
    }
    assert_eq!(outcomes, [true, true]);
}
