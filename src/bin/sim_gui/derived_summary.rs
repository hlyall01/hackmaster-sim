use super::*;

/// Format the opening profile shown in Derived. Equipment tags name learned
/// talents relevant to that piece, including those that affect rolls other than DR.
pub(super) fn format_summary(
    resolved: &game_logic::ResolvedPlayerStats,
    armor_catalog: &ArmorCatalog,
    talents: &TalentCatalog,
) -> String {
    let player = &resolved.config;
    let combatant = &resolved.combatant;
    let summary = &resolved.summary;
    let weapon_pool = combatant
        .sheet
        .offense
        .weapon
        .damage_expr_cache_for_attack();
    let damage_bonus = summary
        .roll
        .strength_damage
        .saturating_add(weapon_pool.flat_modifier());
    let has = |id: &str| player.talents.iter().any(|t| t.id == id);
    let equipment = |name: &str, tier: i32| {
        let tier = tier.clamp(0, 5);
        if tier == 0 {
            name.to_lowercase()
        } else {
            format!("{} +{tier}", name.to_lowercase())
        }
    };
    let mut armor_notes = Vec::new();
    if let Some(armor) = armor_catalog
        .get(player.armor_id)
        .and_then(|e| e.armor.as_ref())
    {
        armor_notes.push(equipment(&armor.name, player.armor_material_tier));
        // Report the highest learned tier of the armor training chain.
        if let Some((_, tag)) = [
            ("armor_master", "am"),
            ("armor_specialization", "as"),
            ("armor_focus", "af"),
        ]
        .into_iter()
        .find(|(id, _)| has(id))
        {
            armor_notes.push(tag.into());
        }
        let optimization = match combatant.armor_type.as_str() {
            "Heavy" => Some(("heavy_armor_optimization", "hao")),
            "Medium" => Some(("medium_armor_optimization", "mao")),
            "Light" => Some(("light_armor_optimization", "lao")),
            _ => None,
        };
        if let Some((_, tag)) = optimization.filter(|(id, _)| has(id)) {
            armor_notes.push(tag.into());
        }
    } else {
        armor_notes.push("unarmored".into());
    }

    let defense = &combatant.sheet.defense;
    let mut shield_notes = Vec::new();
    let shield_dr = if let Some(name) = defense
        .shield_name
        .as_deref()
        .filter(|_| combatant.state.shield_intact)
    {
        let short_name = match name {
            "Large metallic shield" => "lmshield",
            "Large wooden shield" => "lwshield",
            "Medium metallic shield" => "mmshield",
            "Medium wooden shield" => "mwshield",
            "Small metallic shield" => "smshield",
            "Small wooden shield" => "swshield",
            other => other,
        };
        shield_notes.push(equipment(short_name, player.shield_material_tier));
        for (id, tag) in [
            ("shield_focus", "sf"),
            ("shield_specialization", "ss"),
            ("shield_master", "sm"),
        ] {
            if has(id) {
                shield_notes.push(tag.into());
            }
        }
        defense.shield_dr
    } else {
        shield_notes.push("no shield".into());
        0
    };
    let styles = if combatant.active_style_ids.is_empty() {
        "none".into()
    } else {
        weapon_style_selection_label(&combatant.active_style_ids, talents).to_lowercase()
    };
    format!(
        "INIT: {:+}, SP: {:+}, ATT: {:+}, DEF: {:+}, DAM: {:+}, DR: {} ({}), SDR: {} ({}), WS: {}",
        summary.derived.initiative_mod,
        summary.derived.speed_mod,
        summary.roll.attack_bonus,
        summary.defense.melee_bonus,
        damage_bonus,
        summary.derived.armor_dr,
        armor_notes.join(", "),
        shield_dr,
        shield_notes.join(", "),
        styles,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_damage_includes_the_weapon_pool_and_grip_bonus_once() {
        let app = SimGuiApp::new();
        for (weapon, grip, jab, bonus) in [
            ("Halberd", true, false, 3),
            ("Halberd", true, true, 3),
            ("Greatsword", false, false, 3), // This weapon always takes two hands.
            ("Longsword", false, false, 0),
            ("Longsword", true, false, 3),
            ("Mancatcher", true, false, 0),
            ("Shortbow", true, false, 0),
            ("Gauntlet", false, false, -2),
            ("Fist", false, false, 0),
        ] {
            let id = find_weapon_id_by_name(&app.weapon_catalog, weapon).unwrap();
            let mut player = PlayerConfig::new("Grip test", id);
            player.two_hand_grip = grip;
            player.use_jab = jab;
            let profile = game_logic::resolve_player_stats(
                &player,
                &app.weapon_catalog,
                &app.armor_catalog,
                &app.shield_catalog,
                &app.npc_presets,
                &app.talent_catalog,
            );
            let line = format_summary(&profile, &app.armor_catalog, &app.talent_catalog);
            let expected = format!("DAM: {bonus:+}");
            assert!(
                line.split(", ").any(|field| field == expected),
                "{weapon}, grip={grip}, jab={jab}: {line}"
            );
        }
    }

    #[test]
    fn summary_uses_equipped_gear_owned_talents_and_resolved_profile() {
        let app = SimGuiApp::new();
        let mut p = app.players[0].clone();
        p.weapon_id = find_weapon_id_by_name(&app.weapon_catalog, "Short sword").unwrap();
        p.ranged_weapon_setup = None;
        p.two_hand_grip = false;
        p.offhand_weapon_id = None;
        p.tactical_policy.enabled = false;
        p.shield_id = find_shield_id_by_name(&app.shield_catalog, "Large metallic shield").unwrap();
        p.shield_material_tier = 2;
        p.armor_material_tier = 2;
        p.talents.clear();
        p.default_weapon_style_ids = Some(vec!["six_paths".into()]);
        for id in [
            "armor_master",
            "heavy_armor_optimization",
            "shield_focus",
            "six_paths",
        ] {
            p.talents.push(TalentSelection {
                id: id.into(),
                rank: 1,
                weapon: None,
            });
        }
        let resolve = |p: &PlayerConfig| {
            game_logic::resolve_player_stats(
                p,
                &app.weapon_catalog,
                &app.armor_catalog,
                &app.shield_catalog,
                &app.npc_presets,
                &app.talent_catalog,
            )
        };
        let profile = resolve(&p);
        let text = format_summary(&profile, &app.armor_catalog, &app.talent_catalog);
        let s = &profile.summary;
        assert_eq!(
            text,
            format!(
                "INIT: {:+}, SP: {:+}, ATT: {:+}, DEF: {:+}, DAM: {:+}, DR: {} (platemail +2, am, hao), SDR: {} (lmshield +2, sf), WS: none",
                s.derived.initiative_mod,
                s.derived.speed_mod,
                s.roll.attack_bonus,
                s.defense.melee_with_shield_dv.unwrap(),
                s.roll.strength_damage,
                s.derived.armor_dr,
                profile.combatant.sheet.defense.shield_dr
            )
        );

        p.weapon_id = find_weapon_id_by_name(&app.weapon_catalog, "Broadsword").unwrap();
        p.shield_id =
            find_shield_id_by_name(&app.shield_catalog, "Medium metallic shield").unwrap();
        assert!(
            format_summary(&resolve(&p), &app.armor_catalog, &app.talent_catalog)
                .ends_with("(mmshield +2, sf), WS: six paths")
        );

        p.armor_id = app.armor_catalog.first_id().unwrap();
        p.shield_id = app.shield_catalog.first_id().unwrap();
        let bare = resolve(&p);
        assert!(
            format_summary(&bare, &app.armor_catalog, &app.talent_catalog)
                .ends_with("(unarmored), SDR: 0 (no shield), WS: none")
        );
    }
}
