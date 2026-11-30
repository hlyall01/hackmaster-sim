//! Single-choice masterwork dropdowns for equipped items.
use super::*;
use game_logic::masterwork::{
    ArmorMasterwork, ShieldMasterwork, TradeStat, WeaponMasterwork, WeaponTrade,
};

fn dropdown<T: Copy + Default + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    value: &mut T,
    choices: &[(T, &str)],
) {
    let selected = choices
        .iter()
        .find(|(choice, _)| choice == value)
        .map_or("None", |(_, text)| *text);
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_source((id, label))
            .selected_text(selected)
            .show_ui(ui, |ui| {
                ui.selectable_value(value, T::default(), "None");
                for &(choice, text) in choices {
                    ui.selectable_value(value, choice, text);
                }
            });
    });
}

fn save<T: Copy + Default + PartialEq>(items: &mut BTreeMap<String, T>, key: &str, value: T) {
    if value == T::default() {
        items.remove(key);
    } else if items.get(key) != Some(&value) {
        items.insert(key.to_owned(), value);
    }
}

pub(super) fn weapon(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    item: &game_logic::WeaponPreset,
    items: &mut BTreeMap<String, WeaponMasterwork>,
) -> WeaponMasterwork {
    use WeaponMasterwork::*;
    if matches!(item.name.as_str(), "Fist" | "Antler" | "Claw" | "Fang") {
        return None;
    }
    let mut q = items.get(&item.name).copied().unwrap_or_default();
    let custom = match q {
        Customized(_) => q,
        _ => Customized(WeaponTrade {
            improve: TradeStat::Speed,
            sacrifice: if item.reach_ft >= 1.5 {
                TradeStat::Reach
            } else {
                TradeStat::Damage
            },
            amount: 1,
        }),
    };
    dropdown(
        ui,
        id,
        label,
        &mut q,
        &[
            (Reach, "+10% reach (nearest ½ ft)"),
            (AttackPenetration, "Attack die penetrates one lower"),
            (DefensePenetration, "Defense die penetrates one lower"),
            (Lightweight, "75% weight"),
            (DrPenetration, "+1 DR penetration"),
            (Critical3, "+3 critical severity"),
            (Critical6, "+6 critical severity"),
            (Larger, "Increase size one category"),
            (custom, "Customized trade-off"),
            (FumbleChoice, "Fumble: roll two d1000 and choose"),
            (Ornate, "Ornate"),
        ],
    );
    if let Customized(trade) = &mut q {
        ui.push_id((id, label, "trade"), |ui| {
            let stats = [
                (TradeStat::Reach, "Reach (ft)"),
                (TradeStat::Speed, "Speed (seconds)"),
                (TradeStat::Damage, "Damage"),
                (TradeStat::DrPenetration, "DR penetration"),
            ];
            for improve in [true, false] {
                let title = if improve { "Improve" } else { "Sacrifice" };
                ui.horizontal(|ui| {
                    ui.label(title);
                    let current = if improve {
                        trade.improve
                    } else {
                        trade.sacrifice
                    };
                    let text = stats.iter().find(|(s, _)| *s == current).unwrap().1;
                    egui::ComboBox::from_id_source(title)
                        .selected_text(text)
                        .show_ui(ui, |ui| {
                            for &(stat, text) in &stats {
                                let mut next = *trade;
                                if improve {
                                    next.improve = stat;
                                } else {
                                    next.sacrifice = stat;
                                }
                                // Swap the old selection when selecting the opposite stat.
                                if next.improve == next.sacrifice {
                                    if improve {
                                        next.sacrifice = current;
                                    } else {
                                        next.improve = current;
                                    }
                                }
                                ui.add_enabled_ui(next.max_amount(item) > 0, |ui| {
                                    if ui.selectable_label(current == stat, text).clicked() {
                                        *trade = next;
                                    }
                                });
                            }
                        });
                });
            }
            let max = trade.max_amount(item);
            ui.horizontal(|ui| {
                ui.label("Amount on each side");
                ui.add(egui::DragValue::new(&mut trade.amount).clamp_range(1.min(max)..=max));
            });
        });
    }
    save(items, &item.name, q);
    q
}

pub(super) fn shield(
    ui: &mut egui::Ui,
    id: &str,
    item: &game_logic::ShieldPreset,
    items: &mut BTreeMap<String, ShieldMasterwork>,
) {
    use ShieldMasterwork::*;
    let mut q = items.get(&item.name).copied().unwrap_or_default();
    let mut choices = vec![(DefensePenetration, "Defense die penetrates one lower")];
    if item.name.to_ascii_lowercase().contains("wooden") {
        choices.push((MetalBreakage, "Use metallic shield breakage thresholds"));
    }
    choices.extend([
        (ExtraDr, "+1 shield DR"),
        (Lightweight, "75% weight"),
        (Ornate, "Ornate"),
    ]);
    dropdown(ui, id, "Shield masterwork", &mut q, &choices);
    save(items, &item.name, q);
}

pub(super) fn armor(
    ui: &mut egui::Ui,
    id: &str,
    entry: &ArmorEntry,
    items: &mut BTreeMap<String, ArmorMasterwork>,
) {
    let Some(item) = &entry.armor else {
        return;
    };
    use ArmorMasterwork::*;
    let mut q = items.get(&entry.label).copied().unwrap_or_default();
    let mut choices = vec![
        (Critical5, "−5 critical severity at covered locations"),
        (Critical10, "−10 critical severity at covered locations"),
    ];
    if matches!(
        item.armor_type,
        character::ArmorType::Medium | character::ArmorType::Heavy
    ) {
        choices.extend([
            (Skills15, "15% less skill penalty"),
            (Skills30, "30% less skill penalty"),
        ]);
    }
    let initiative = if matches!(q, Initiative(_)) {
        q
    } else {
        Initiative(1)
    };
    let speed = if matches!(q, Speed(_)) { q } else { Speed(1) };
    choices.extend([
        (initiative, "−1 initiative penalty per piece"),
        (speed, "−1 speed penalty per piece"),
        (Lightweight, "75% weight · full set lowers armor type"),
        (Ornate, "Ornate"),
    ]);
    dropdown(ui, id, "Armor masterwork", &mut q, &choices);
    if let Initiative(pieces) | Speed(pieces) = &mut q {
        ui.horizontal(|ui| {
            ui.label("Improved pieces");
            ui.add(egui::DragValue::new(pieces).clamp_range(1..=u8::MAX));
        });
    }
    save(items, &entry.label, q);
    if q != None {
        let mut armor = item.clone();
        q.apply(&mut armor);
        ui.small(format!(
            "{:?} · {} lb · Initiative {:+} · Speed {:+}",
            armor.armor_type, armor.weight_lbs, armor.initiative_mod, armor.speed_mod
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropdown_replaces_the_previous_choice_and_presets_restore_it() {
        let (weapons, armor, shields) = data::load_catalogs().unwrap();
        let index = weapons
            .entries()
            .iter()
            .position(|w| w.name == "Polehammer")
            .unwrap();
        let base = &weapons.entries()[index];
        let mut player = PlayerConfig::new("Smith", WeaponId::new(index));
        let ctx = egui::Context::default();
        let frame = |player: &mut PlayerConfig, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        weapon(
                            ui,
                            "player1",
                            "Weapon masterwork",
                            base,
                            &mut player.masterwork.weapons,
                        );
                    });
                },
            )
        };
        let click_text = |player: &mut PlayerConfig, text: &str| {
            let out = frame(player, vec![]);
            let pos = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == text => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing dropdown choice '{text}'"));
            for pressed in [true, false] {
                frame(
                    player,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
        };
        click_text(&mut player, "None");
        click_text(&mut player, "+3 critical severity");
        assert_eq!(
            player.masterwork.weapon(&base.name, false),
            WeaponMasterwork::Critical3
        );
        ctx.memory_mut(|m| m.close_popup());
        click_text(&mut player, "+3 critical severity");
        click_text(&mut player, "+6 critical severity");
        let preset = fighter_preset_from_player(&player, &weapons, &armor, &shields, "Smith");
        let preset = serde_json::from_slice(&serde_json::to_vec(&preset).unwrap()).unwrap();
        let mut restored = PlayerConfig::new("Other", WeaponId::new(0));
        apply_fighter_preset(&mut restored, &preset, &weapons, &armor, &shields, &[]);
        assert_eq!(restored.masterwork.weapons.len(), 1);
        assert_eq!(
            restored.masterwork.weapon(&base.name, false),
            WeaponMasterwork::Critical6
        );
    }
}
