//! Render every simulator UI section without requiring a native window.
use super::*;

#[test]
fn failed_fighter_saves_keep_catalog_and_selection_for_insert_and_overwrite() {
    let mut app = SimGuiApp::new();
    let original = serde_json::to_value(app.fighter_presets.entries()).unwrap();
    let selection = app.players[0].fighter_preset;
    for new_name in [None, Some("New unsaved fighter")] {
        let mut preset = app.fighter_presets.entries()[0].clone();
        preset.level += 1;
        if let Some(name) = new_name {
            preset.name = name.into();
        }
        let error = save_fighter_preset_with(
            &mut app.fighter_presets,
            &mut app.players[0].fighter_preset,
            preset,
            |_| Err("Injected storage failure".into()),
        ).unwrap_err();
        assert_eq!(error, "Injected storage failure");
        assert_eq!(serde_json::to_value(app.fighter_presets.entries()).unwrap(), original);
        assert_eq!(app.players[0].fighter_preset, selection);
    }
}

#[test]
fn successful_fighter_save_commits_only_the_persisted_candidate() {
    let app = SimGuiApp::new();
    let mut presets = Catalog::new(Vec::new());
    let mut selected = None;
    let mut preset = app.fighter_presets.entries()[0].clone();
    for level in [2, 3] {
        preset.level = level;
        save_fighter_preset_with(&mut presets, &mut selected, preset.clone(), |candidate| {
            assert_eq!(candidate.entries().len(), 1);
            assert_eq!(candidate.entries()[0].level, level);
            Ok(())
        }).unwrap();
        assert_eq!(presets.entries().len(), 1);
        assert_eq!(presets.get(selected.unwrap()).unwrap().level, level);
    }
}

#[test]
fn empty_fighter_catalog_keeps_the_save_controls_available() {
    let mut app = SimGuiApp::new();
    app.fighter_presets = Catalog::new(Vec::new());
    app.players[0].fighter_preset = None;
    app.show_player_editor = [true, false];
    let ctx = egui::Context::default();
    let mut output = None;
    for _ in 0..3 {
        output = Some(ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 900.0))),
            ..Default::default()
        }, |ctx| app.show(ctx)));
    }
    fn has_text(shape: &egui::epaint::Shape, text: &str) -> bool {
        match shape {
            egui::epaint::Shape::Text(shape) => shape.galley.text() == text,
            egui::epaint::Shape::Vec(shapes) => shapes.iter().any(|shape| has_text(shape, text)),
            _ => false,
        }
    }
    let output = output.unwrap();
    for label in ["Name", "Save preset"] {
        assert!(output.shapes.iter().any(|shape| has_text(&shape.shape, label)), "Missing {label}");
    }
}

#[test]
fn archetype_and_dropdown_are_centered_on_the_frameless_badge() {
    let ctx = egui::Context::default();
    let mut choice = AbilityChoice::default();
    for label in ["Abilities archetype", "Progression archetype"] {
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| { npc_ability_choice(ui, label, &mut choice); });
        });
        let badge = output.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Path(path) if path.closed && path.points.len() == 7 => Some(Rect::from_points(&path.points)),
            _ => None,
        }).unwrap();
        for text in [label, "Jack"] {
            let center_y = output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos.y + 0.5 * t.galley.size().y),
                _ => None,
            }).unwrap();
            assert!((center_y - badge.center().y).abs() <= 1.0, "{text}: {center_y} vs {:?}", badge.center());
        }
        assert!(!output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Rect(r) if r.rect.contains(badge.center()) && r.rect.width() <= NPC_BADGE_SIZE.x + 2.0)));
    }
}

#[test]
fn npc_quality_badge_cycles_in_place_and_explains_the_next_click() {
    let ctx = egui::Context::default();
    ctx.style_mut(|s| s.interaction.tooltip_delay = 0.0);
    let mut quality = AbilityQuality::Common;
    let mut draw = |events| {
        let mut rect = Rect::NOTHING;
        let out = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                rect = npc_quality_badge(ui, "Abilities archetype", &mut quality).rect;
            });
        });
        (out, rect, quality)
    };
    let (_, rect, _) = draw(vec![]);
    let pos = rect.center();
    for expected in [AbilityQuality::Common, AbilityQuality::Normal, AbilityQuality::Elite, AbilityQuality::Heroic] {
        draw(vec![egui::Event::PointerMoved(pos)]);
        let (out, current_rect, current) = draw(vec![]);
        assert_eq!((current_rect, current), (rect, expected));
        let hint = format!("Abilities archetype quality: {expected:?}. Click for {:?}.", expected.next());
        assert!(out.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(t) if t.galley.text() == hint)));
        for pressed in [true, false] {
            draw(vec![egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
            }]);
        }
    }
    assert_eq!(quality, AbilityQuality::Common);
}

#[test]
fn npc_mode_requires_a_blank_preset_and_updates_the_core_editor() {
    let mut app = SimGuiApp::new();
    app.show_player_editor = [true, false];
    let ctx = egui::Context::default();
    let draw = |app: &mut SimGuiApp, events| ctx.run(egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 1000.0))),
        events, ..Default::default()
    }, |ctx| app.show(ctx));
    let locate = |out: &egui::FullOutput, label: &str| {
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(Rect::from_min_size(t.pos, t.galley.size())),
            _ => None,
        })
    };
    let check_columns = |out: &egui::FullOutput| {
        let stats = locate(out, "Stats").unwrap();
        let advances = locate(out, "Advancements").unwrap();
        let masteries = locate(out, "Weapon masteries").unwrap();
        assert_eq!(stats.height(), advances.height());
        assert!((stats.left() - advances.left()).abs() < 1.0);
        assert!(advances.top() > locate(out, "CHA").unwrap().bottom());
        assert!(masteries.left() > advances.right());
        assert!(masteries.top() < locate(out, "STR").unwrap().top());
    };
    let section_positions = |out: &egui::FullOutput| {
        ["Stats", "STR", "Advancements", "Attack Tier", "Weapon masteries", "Unarmed"]
            .map(|label| locate(out, label).unwrap_or_else(|| panic!("Missing {label}")).min)
    };
    let click = |app: &mut SimGuiApp, pos| {
        let button = |pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
        };
        draw(app, vec![egui::Event::PointerMoved(pos)]);
        draw(app, vec![button(true)]);
        draw(app, vec![button(false)]);
        draw(app, vec![])
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    let out = draw(&mut app, vec![]);
    check_columns(&out);
    let toggle = locate(&out, "NPC Mode").unwrap().center();
    assert!(locate(&out, "Spend talent points").is_none());
    assert!(app.players[0].fighter_preset.is_some());
    click(&mut app, toggle);
    assert!(app.players[0].npc_mode.is_none());
    app.players[0].fighter_preset = None;
    app.players[0].level = 10;
    let out = draw(&mut app, vec![]);
    assert!(locate(&out, "AP archetype").is_none());
    assert!(locate(&out, "Weapon skill").is_none());
    let positions = section_positions(&out);
    let out = click(&mut app, toggle);
    assert_eq!(app.players[0].npc_mode.as_ref().unwrap().weapon_skill, WeaponSkill::Low);
    assert_eq!(app.players[0].mastery(WeaponGroup::Spears).attack, 3);
    assert_eq!(section_positions(&out), positions);
    assert!(locate(&out, "Abilities archetype").unwrap().top() > locate(&out, "CHA").unwrap().bottom());
    check_columns(&out);
    assert!(locate(&out, "Jack").is_some());
    assert!(locate(&out, "Progression archetype").is_none());
    let out = click(&mut app, locate(&out, "Separate progression").unwrap().center());
    assert!(locate(&out, "Progression archetype").is_some());
    assert_eq!(section_positions(&out), positions);
    let out = click(&mut app, locate(&out, "NPC Mode").unwrap().center());
    assert_eq!(section_positions(&out), positions);
    assert!(locate(&out, "Abilities archetype").is_none());
    let out = click(&mut app, locate(&out, "NPC Mode").unwrap().center());
    assert!(locate(&out, "Progression archetype").is_none());
    // The selectors follow the tables and may be below the initial viewport.
    let inside = locate(&out, "STR").unwrap().center();
    draw(&mut app, vec![egui::Event::PointerMoved(inside), egui::Event::Scroll(egui::vec2(0.0, -600.0))]);
    for _ in 0..25 { draw(&mut app, vec![]); }
    let out = draw(&mut app, vec![]);
    for (control, last_row) in [("AP archetype", "Initiative Die Tier"), ("Weapon skill", "Shields")] {
        assert!(locate(&out, control).unwrap().top() > locate(&out, last_row).unwrap().bottom());
    }
    let skill = locate(&out, "Weapon skill").unwrap();
    let out = click(&mut app, skill.right_center() + egui::vec2(25.0, 0.0));
    let out = click(&mut app, locate(&out, "High").unwrap().center());
    let out = click(&mut app, locate(&out, "Fighter").unwrap().center());
    for label in ["Barbarian", "Fighter", "Knight", "Ranger", "Rogue"] {
        assert!(locate(&out, label).is_some(), "Missing AP archetype {label}");
    }
    let out = click(&mut app, locate(&out, "Rogue").unwrap().center());
    let inside = locate(&out, "AP archetype").unwrap().center();
    draw(&mut app, vec![egui::Event::PointerMoved(inside), egui::Event::Scroll(egui::vec2(0.0, 600.0))]);
    for _ in 0..25 { draw(&mut app, vec![]); }
    let out = draw(&mut app, vec![]);
    let slider = locate(&out, "Level").unwrap().right_center();
    click(&mut app, slider + egui::vec2(104.0, 0.0));
    let p = &app.players[0];
    assert_eq!(p.level, 20);
    assert_eq!(p.progression.attack, ProgressionTier::VI);
    assert_eq!(p.progression.initiative_die, Some(ProgressionTier::IV));
    assert_eq!(p.mastery(WeaponGroup::Spears).attack, 6);
    assert_eq!(p.mastery(WeaponGroup::Shields).attack, 0);
    assert_eq!(p.mastery(WeaponGroup::Bows).defense, 0);
    let out = click(&mut app, slider + egui::vec2(9.0, 0.0));
    assert_eq!(app.players[0].level, 1);
    assert_eq!(app.players[0].progression.attack, ProgressionTier::I);
    assert_eq!(app.players[0].mastery(WeaponGroup::Spears).attack, 0);
    let out = click(&mut app, locate(&out, "Spend talent points").unwrap().center());
    assert!(out.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text().contains("of 35 BP banked"))));
    assert!(!app.players[0].talents.is_empty());
    let purchased = app.players[0].talents.clone();
    let out = click(&mut app, locate(&out, "Spend talent points").unwrap().center());
    assert_eq!(app.players[0].talents, purchased);
    let out = click(&mut app, locate(&out, "NPC Mode").unwrap().center());
    assert!(locate(&out, "Spend talent points").is_none());
    assert!(locate(&out, "AP archetype").is_none());
    assert!(locate(&out, "Weapon skill").is_none());
}

#[test]
fn wren_hasta_jab_uses_two_hand_grip_speed_penalty() {
    let presets = data::load_fighter_presets("data/sim/fighter_presets.json").unwrap();
    let wren = presets.entries().iter().find(|p| p.name == "Wren").unwrap();
    let mut app = SimGuiApp::new();
    app.apply_default_fighter_preset(0, "Wren", Some(wren));

    for (two_hand_grip, jab, expected_speed) in [
        (false, true, 4.0), // Hasta and shield
        (true, false, 9.0),
        (true, true, 6.0),
    ] {
        app.players[0].two_hand_grip = two_hand_grip;
        app.players[0].use_jab = jab;
        app.reset_positions();
        let weapon = &app.sim.combatants[0].sheet.offense.weapon;
        assert_eq!(weapon.use_jab, jab);
        assert_eq!(weapon.speed, expected_speed, "two_hand_grip={two_hand_grip}, jab={jab}");
    }
}

#[test]
fn wren_power_attack_refreshes_damage_after_a_previous_attack() {
    use game_logic::roll_macros::{MacroSession, Modifier, RollKind};
    let mut app = SimGuiApp::new();
    let preset = app
        .fighter_presets
        .entries()
        .iter()
        .find(|p| p.name == "Wren")
        .unwrap()
        .clone();
    apply_fighter_preset(
        &mut app.players[0],
        &preset,
        &app.weapon_catalog,
        &app.armor_catalog,
        &app.shield_catalog,
        &app.race_catalog,
    );
    for mounted in [false, true] {
        let mut player = app.players[0].clone();
        player.mounted = mounted;
        player.mounted_combat.trot_or_faster = mounted;
        let build = |session: &MacroSession| {
            game_logic::build_combatant(
                &session.state.profile_config(&player),
                &app.weapon_catalog,
                &app.armor_catalog,
                &app.shield_catalog,
                &app.npc_presets,
                &app.talent_catalog,
            )
        };
        let mut session = MacroSession::default();
        let normal = build(&session);
        let normal_rolls = session.state.preview(&normal, &normal).unwrap();
        session.copy(RollKind::Attack, &normal, &normal).unwrap();
        session.adjust(Modifier::PowerAttack, true);
        let powered = build(&session);
        let rolls = session.state.preview(&powered, &normal).unwrap();
        assert!(rolls.attack_bonus < normal_rolls.attack_bonus);
        assert!(rolls.damage.contains("Power attack"));
        assert!(powered.sheet.offense.strength_damage > normal.sheet.offense.strength_damage);
        assert!(
            rolls
                .damage
                .contains(&format!("{:+}]]", powered.sheet.offense.strength_damage))
        );
        eprintln!(
            "Wren mounted={mounted}: {} -> {}",
            normal_rolls.damage, rolls.damage
        );

        // Removing the selection updates Damage immediately as well.
        session.adjust(Modifier::PowerAttack, false);
        assert_eq!(
            session.state.preview(&normal, &normal).unwrap().damage,
            normal_rolls.damage
        );
        session.adjust(Modifier::PowerAttack, true);
        session.copy(RollKind::Attack, &powered, &normal).unwrap();
        assert_eq!(
            session.copy(RollKind::Damage, &powered, &normal).unwrap(),
            rolls.damage
        );
        assert!(session.state.power_attack);
        session.adjust(Modifier::PowerAttack, false);
        session.copy(RollKind::Attack, &normal, &normal).unwrap();
        assert_eq!(
            session.copy(RollKind::Damage, &normal, &normal).unwrap(),
            normal_rolls.damage
        );
    }
}

#[test]
fn talent_search_and_current_talents_work_independently_for_each_fighter() {
    let mut app = SimGuiApp::new();
    app.talent_catalog = Catalog::new(app.talent_catalog.entries().iter()
        .filter(|talent| matches!(talent.id.as_str(), "hit_point_bonus" | "tough_as_nails"))
        .cloned().collect());
    app.player_editor_tabs = [PlayerEditorTab::Talents; 2];
    for player in &mut app.players {
        player.npc_preset = None;
        player.talents = vec![
            TalentSelection { id: "tough_as_nails".into(), rank: 1, weapon: None, ignore_level_requirement: false },
            TalentSelection { id: "hit_point_bonus".into(), rank: 2, weapon: None, ignore_level_requirement: false },
        ];
    }
    let ctx = egui::Context::default();
    ctx.style_mut(|s| s.animation_time = 0.0);
    let draw = |app: &mut SimGuiApp, slot: usize, events| {
        app.show_player_editor = [slot == 0, slot == 1];
        ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 900.0))),
            events, ..Default::default()
        }, |ctx| app.show(ctx))
    };
    let find = |out: &egui::FullOutput, text: &str| {
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(Rect::from_min_size(t.pos, t.galley.size())),
            _ => None,
        })
    };
    let click = |app: &mut SimGuiApp, pos| {
        for pressed in [true, false] {
            draw(app, 0, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
            }]);
        }
        draw(app, 0, vec![])
    };

    draw(&mut app, 0, vec![]);
    let out = draw(&mut app, 0, vec![]);
    assert!(find(&out, "Race").is_none());
    assert!(find(&out, "Hit Point Bonus (rank 2)").is_none());
    let search = find(&out, "Search talents").unwrap();
    click(&mut app, search.right_center() + egui::vec2(25.0, 0.0));
    let out = draw(&mut app, 0, vec![egui::Event::Text("  pOiNt  ".into())]);
    assert!(find(&out, "Hit Point Bonus").is_some());
    assert!(find(&out, "Tough as Nails").is_none());
    let out = click(&mut app, find(&out, "Current talents (2)").unwrap().center());
    assert!(find(&out, "Hit Point Bonus (rank 2)").is_some());
    assert!(find(&out, "Tough as Nails").is_some());
    draw(&mut app, 1, vec![]);
    let other = draw(&mut app, 1, vec![]);
    assert!(find(&other, "Tough as Nails").is_some());
    assert!(find(&other, "Hit Point Bonus (rank 2)").is_none());
    let out = draw(&mut app, 0, vec![]);
    let out = click(&mut app, find(&out, "Current talents (2)").unwrap().center());
    assert!(find(&out, "Tough as Nails").is_none());
    let out = click(&mut app, find(&out, "Learned Talents (1)").unwrap().center());
    assert!(find(&out, "Hit Point Bonus (rank 2)").is_some());
    let out = click(&mut app, find(&out, "Remove").unwrap().center());
    assert!(find(&out, "No matching talents.").is_some());
    assert_eq!(app.players[0].talents[0].id, "tough_as_nails");
    assert_eq!(app.players[0].talents.len(), 1);

    app.player_editor_tabs[1] = PlayerEditorTab::Misc;
    assert!(find(&draw(&mut app, 1, vec![]), "Race").is_none());
    app.player_editor_tabs[1] = PlayerEditorTab::Core;
    assert!(find(&draw(&mut app, 1, vec![]), "Race").is_some());
}

#[test]
fn all_gui_sections_render_and_tessellate() {
    let mut app = SimGuiApp::new();
    let ctx = egui::Context::default();
    let tool_start = 7 + PLAYER_EDITOR_TABS.len();
    for view in 0..tool_start + FighterTool::ALL.len() {
        app.show_player_editor = [false, false];
        if view < 4 {
            app.active_tab = [MainTab::Simulator, MainTab::DetailedStats, MainTab::Tools, MainTab::FeatureRequests][view];
        } else if view < 7 {
            app.active_tab = MainTab::Tools;
            app.active_tool_tab = [
                ToolTab::WoundHealing,
                ToolTab::EssenceWounds,
                ToolTab::EgoGeneration,
            ][view - 4];
        } else {
            app.active_tab = MainTab::Simulator;
            app.show_player_editor = [true, false];
            if view < tool_start {
                app.player_editor_tabs[0] = PLAYER_EDITOR_TABS[view - 7];
            } else {
                app.player_editor_tabs[0] = PlayerEditorTab::Tools;
                app.fighter_tools[0] = FighterTool::ALL[view - tool_start];
            }
        }
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 900.0))),
                    time: Some(view as f64),
                    ..Default::default()
                },
                |ctx| app.show(ctx),
            ));
        }
        let output = output.unwrap();
        assert!(!output.shapes.is_empty());
        let mut texts = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>();
        texts.sort();
        assert!(!texts.is_empty(), "view {view} should render text");
        assert!(
            !ctx.tessellate(output.shapes, output.pixels_per_point)
                .is_empty()
        );
    }
}

#[test]
fn macro_ctrl_scroll_zooms_locally_and_stacks_rolls_in_narrow_windows() {
    let app = SimGuiApp::new();
    let mut panel = macros::MacroPanel::default();
    let ctx = egui::Context::default();
    let base_font = ctx.style().text_styles[&egui::TextStyle::Body].size;
    let draw = |panel: &mut macros::MacroPanel, width, ctrl, events| {
        ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 1500.0))),
            events, modifiers: egui::Modifiers { ctrl, ..Default::default() }, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    panel.show(ui, &app.players[0], &app.players[1], &app.weapon_catalog,
                        &app.armor_catalog, &app.shield_catalog, &app.npc_presets, &app.talent_catalog);
                });
            });
        })
    };
    let find = |output: &egui::FullOutput, text: &str| {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == text || t.galley.text().starts_with(&format!("{text}\n[[")) =>
                Some(Rect::from_min_size(t.pos, t.galley.size())),
            _ => None,
        }).unwrap_or_else(|| panic!("Missing macro text: {text}"))
    };
    let mut output = draw(&mut panel, 1100.0, false, vec![]);
    let original_size = find(&output, "Weapon style").height();
    assert!(original_size < 20.0);
    let pointer = egui::Event::PointerMoved(egui::pos2(200.0, 200.0));
    // The native egui adapter turns Ctrl+wheel into Zoom events.
    output = draw(&mut panel, 1100.0, true, vec![pointer.clone(), egui::Event::Zoom(2.0)]);
    assert!(find(&output, "Weapon style").height() > original_size);
    let enlarged = find(&output, "Weapon style").height();
    output = draw(&mut panel, 1100.0, false, vec![pointer.clone(), egui::Event::Scroll(egui::vec2(0.0, -20.0))]);
    assert_eq!(find(&output, "Weapon style").height(), enlarged);
    output = draw(&mut panel, 1100.0, true, vec![pointer.clone(), egui::Event::Zoom(0.5)]);
    assert_eq!(find(&output, "Weapon style").height(), original_size);
    output = draw(&mut panel, 1100.0, true, vec![pointer.clone(), egui::Event::Zoom(0.75)]);
    assert!(find(&output, "Weapon style").height() < original_size);
    draw(&mut panel, 1100.0, true, vec![pointer, egui::Event::Zoom(2.0 / 0.75)]);
    for _ in 0..3 { output = draw(&mut panel, 450.0, false, vec![]); }
    let attack = find(&output, "Attack");
    let defence = find(&output, "Defence");
    let damage = find(&output, "Damage");
    assert!(attack.bottom() < defence.top() && defence.bottom() < damage.top());
    for rect in [attack, defence, damage] {
        assert!(rect.left() >= 0.0 && rect.right() <= 450.0, "{rect:?}");
    }
    assert_eq!(ctx.style().text_styles[&egui::TextStyle::Body].size, base_font);
}

#[test]
fn macro_tab_mouse_buttons_and_clipboard_work_without_editing_character() {
    let mut app = SimGuiApp::new();
    let original = app.players.clone();
    app.show_player_editor = [true, false];
    app.player_editor_tabs[0] = PlayerEditorTab::Tools;
    app.fighter_tools[0] = FighterTool::Macros;
    let ctx = egui::Context::default();
    let draw = |app: &mut SimGuiApp, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 1000.0))),
                events,
                ..Default::default()
            },
            |ctx| app.show(ctx),
        )
    };
    let mut output = draw(&mut app, vec![]);
    for _ in 0..3 {
        output = draw(&mut app, vec![]);
    }
    let find = |output: &egui::FullOutput, needle: &str| {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing macro control: {needle}"))
    };
    let click = |app: &mut SimGuiApp, pos, button| {
        draw(
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw(
            app,
            vec![egui::Event::PointerButton {
                pos,
                button,
                pressed: false,
                modifiers: Default::default(),
            }],
        )
    };
    let ground = find(&output, "+5 DEF / −1 ATK");
    output = click(&mut app, ground, egui::PointerButton::Primary);
    assert_eq!(app.macro_panels[0].session.state.ground, 1);
    let ground = find(&output, "+5 DEF / −1 ATK");
    output = click(&mut app, ground, egui::PointerButton::Secondary);
    assert_eq!(app.macro_panels[0].session.state.ground, 0);
    let ground = find(&output, "+5 DEF / −1 ATK");
    click(&mut app, ground, egui::PointerButton::Primary);
    output = draw(&mut app, vec![]);
    let attack = find(&output, "Attack — Give Ground ×1\n[[");
    output = click(&mut app, attack, egui::PointerButton::Primary);
    assert!(output.platform_output.copied_text.starts_with("[[1d20!p"));
    assert!(
        output
            .platform_output
            .copied_text
            .contains("Give Ground ×1")
    );
    assert_eq!(app.macro_panels[0].session.state.ground, 0);
    assert_eq!(app.macro_panels[1].session.state.ground, 0);
    assert!(app.players == original);

    let last_macro = output.platform_output.copied_text.clone();
    output = draw(&mut app, vec![]);
    let copy_again = find(&output, "Copy last again");
    output = click(&mut app, copy_again, egui::PointerButton::Primary);
    assert_eq!(output.platform_output.copied_text, last_macro);
    assert_eq!(app.macro_panels[0].session.state.ground, 0);
    assert!(app.players == original);

    // The new control follows the actual character and responds to both buttons.
    let power_text = "×2 STR damage / no +INT, +DEX ATK";
    app.players[0].talents.retain(|t| t.id != "power_attack");
    draw(&mut app, vec![]);
    output = draw(&mut app, vec![]);
    assert!(
        !output.shapes.iter().any(
            |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains(power_text))
        )
    );
    app.players[0].talents.push(TalentSelection {
        ignore_level_requirement: false,
        id: "power_attack".into(),
        rank: 1,
        weapon: None,
    });
    app.players[0].strength_base = 18;
    app.players[0].weapon_id = app
        .weapon_catalog
        .entries()
        .iter()
        .position(|w| w.name == "Halberd")
        .and_then(|i| app.weapon_catalog.id_from_index(i))
        .unwrap();
    draw(&mut app, vec![]);
    output = draw(&mut app, vec![]);
    let power = find(&output, power_text);
    click(&mut app, power, egui::PointerButton::Primary);
    assert!(app.macro_panels[0].session.state.power_attack);
    output = draw(&mut app, vec![]);
    let damage = find(&output, "Damage — Power attack\n[[");
    let copied = click(&mut app, damage, egui::PointerButton::Primary);
    assert!(
        copied
            .platform_output
            .copied_text
            .contains("Damage — Power attack")
    );
    assert!(app.macro_panels[0].session.state.power_attack);
    output = draw(&mut app, vec![]);
    let power = find(&output, power_text);
    click(&mut app, power, egui::PointerButton::Primary);
    assert!(!app.macro_panels[0].session.state.power_attack);
    output = draw(&mut app, vec![]);
    let power = find(&output, power_text);
    click(&mut app, power, egui::PointerButton::Primary);
    assert!(app.macro_panels[0].session.state.power_attack);
    output = draw(&mut app, vec![]);
    let power = find(&output, power_text);
    click(&mut app, power, egui::PointerButton::Secondary);
    assert!(!app.macro_panels[0].session.state.power_attack);
    app.players[0] = PlayerConfig::new("Opening damage", app.players[0].weapon_id);
    app.macro_panels[0].session.reset();
    app.players[0].proficiencies = vec!["Halberd".into()];
    app.players[0].default_weapon_style_ids = Some(vec!["armeroci_pole".into()]);
    app.players[0].talents.push(TalentSelection {
        ignore_level_requirement: false,
        id: "armeroci_pole".into(), rank: 1, weapon: None,
    });
    draw(&mut app, vec![]);
    output = draw(&mut app, vec![]);
    find(&output, "Damage options");
    let opening = find(&output, "Opening engagement · +1 weapon die   [[3d10!p");
    click(&mut app, opening, egui::PointerButton::Primary);
    output = draw(&mut app, vec![]);
    let damage = find(&output, "Damage — Opening engagement · +1 weapon die\n[[3d10!p");
    output = click(&mut app, damage, egui::PointerButton::Primary);
    assert!(output.platform_output.copied_text.starts_with("[[3d10!p"));
    assert!(output.platform_output.copied_text.contains("Opening engagement"));
    output = draw(&mut app, vec![]);
    let attack = find(&output, "Attack\n[[");
    click(&mut app, attack, egui::PointerButton::Primary);
    app.players[0].talents.push(TalentSelection {
        ignore_level_requirement: false,
        id: "rohavalan_bridge".into(), rank: 1, weapon: None,
    });
    app.players[0].talents.push(TalentSelection {
        ignore_level_requirement: false,
        id: "falling_sun".into(), rank: 1, weapon: None,
    });
    let saved_player = app.players[0].clone();
    output = draw(&mut app, vec![]);
    let dropdown = find(&output, "Armeroci Pole");
    click(&mut app, dropdown, egui::PointerButton::Primary);
    output = draw(&mut app, vec![]);
    find(&output, "Falling Sun — unavailable with current equipment");
    let bridge = find(&output, "Rohavalan Bridge");
    click(&mut app, bridge, egui::PointerButton::Primary);
    output = draw(&mut app, vec![]);
    find(&output, "Close hit · margin <10   [[2d4!p");
    assert_eq!(app.macro_panels[0].session.state.weapon_style_ids,
        Some(vec!["rohavalan_bridge".into()]));
    assert!(app.players[0] == saved_player);
    app.macro_panels[0].session.undo();
    output = draw(&mut app, vec![]);
    find(&output, "Opening engagement · +1 weapon die   [[3d10!p");
}
