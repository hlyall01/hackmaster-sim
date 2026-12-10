//! Original and first-person views of the duel. The simulator remains the sole owner of
//! positions, attack timing, equipment changes, and damage.
use super::{PlayerConfig, SimState, WeaponCatalog, sim};
use eframe::egui::{self, Color32, Rect};
use hackmaster_sim::character::WeaponGroup;

#[path = "arena/actions.rs"]
mod actions;
use actions::{ActionPose, BowShot, Casting};
#[path = "arena/fighters.rs"]
mod fighters;
#[path = "arena/hall.rs"]
mod hall;
#[path = "arena/original.rs"]
mod original;

const SWING_SECONDS: f64 = 0.56;

#[derive(Clone, Copy)]
struct Swing {
    start: f64,
    weapon: WeaponGroup,
    thrust: bool,
}

impl Swing {
    fn pose(self, now: f64) -> f32 {
        let t = ((now - self.start) / SWING_SECONDS).clamp(0., 1.) as f32;
        // Draw back, cut rapidly past the centre, then recover to guard.
        let (from, to, part) = if t < 0.24 {
            (0., -0.24, t / 0.24)
        } else if t < 0.57 {
            (-0.24, 1., (t - 0.24) / 0.33)
        } else {
            (1., 0., (t - 0.57) / 0.43)
        };
        from + (to - from) * ease(part)
    }
}

fn ease(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

#[derive(Default)]
pub(super) struct Arena {
    first_person: bool,
    pov: usize,
    hall: hall::Hall,
    material: Option<egui::TextureHandle>,
    seen: usize,
    swings: [[Option<Swing>; 2]; 2],
    casts: [Casting; 2],
    shots: [Option<BowShot>; 2],
    last_hit: [Option<f64>; 2],
    guard_at: [Option<f64>; 2],
    positions: Option<Travel>,
}

struct Travel {
    from: [f64; 2],
    to: [f64; 2],
    started: f64,
}

impl Travel {
    fn sample(&self, now: f64) -> [f64; 2] {
        let t = ease(((now - self.started) / 0.28).clamp(0., 1.) as f32) as f64;
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * t)
    }
}

fn group(catalog: &WeaponCatalog, name: &str) -> WeaponGroup {
    catalog
        .entries()
        .iter()
        .find(|item| item.name.eq_ignore_ascii_case(name))
        .map_or(WeaponGroup::Unarmed, |item| item.group)
}

// Defensive dual wielding equips a blade without an offhand attack timer.
fn held_offhand(
    fighter: &sim::Combatant,
    player: &PlayerConfig,
    catalog: &WeaponCatalog,
) -> Option<WeaponGroup> {
    if let Some(attack) = &fighter.sheet.offense.offhand {
        return Some(group(catalog, &attack.weapon.name));
    }
    if fighter.sheet.maneuvers.defensive_dualwielding {
        return player
            .offhand_weapon_id
            .and_then(|id| catalog.get(id))
            .map(|w| w.group);
    }
    None
}

fn incapacitated(c: &sim::Combatant) -> bool {
    c.state.hp <= 0
        || c.state.trauma_remaining_seconds > 0
        || c.state.knockback_immobile_seconds > 0
}

fn eye_height(mounted: bool, down: bool) -> f32 {
    if down {
        0.48
    } else if mounted {
        2.42
    } else {
        1.57
    }
}

// Compress very long starting ranges so the opponent is legible throughout the approach.
// The HUD always shows the engine's actual range in feet.
fn stage_distance(feet: f64) -> f32 {
    2.32 + (feet.abs() * 0.067).ln_1p() as f32 * 2.42
}

impl Arena {
    pub(super) fn reset_duel(&mut self) {
        self.positions = None;
        self.seen = 0;
        self.swings = Default::default();
        self.casts = Default::default();
        self.shots = [None; 2];
        self.last_hit = [None; 2];
        self.guard_at = [None; 2];
    }

    fn events(&mut self, sim: &SimState, catalog: &WeaponCatalog, now: f64) {
        for event in &sim.combat_events[self.seen..] {
            if event.attacker_idx >= 2
                || event.defender_idx >= 2
                || event.time.saturating_add(1) < sim.elapsed_seconds
            {
                continue;
            }
            if let sim::CombatEventKind::Spell(spell) = &event.kind {
                self.casts[event.attacker_idx].event(&spell.kind, now);
                continue;
            }
            let sim::CombatEventKind::Attack(attack) = &event.kind else {
                continue;
            };
            if attack.hit && attack.damage > 0 {
                self.last_hit[event.defender_idx] = Some(now);
            }
            let (slot, kind) = match &attack.damage_source {
                sim::DamageSource::Weapon { name, slot } => (*slot, group(catalog, name)),
                sim::DamageSource::Unarmed { .. } => (attack.weapon_slot, WeaponGroup::Unarmed),
                _ => continue,
            };
            if !attack.is_ranged
                && sim.combatants[event.defender_idx]
                    .sheet
                    .maneuvers
                    .defensive_dualwielding
            {
                self.guard_at[event.defender_idx] = Some(now);
            }
            let hand = usize::from(slot == sim::WeaponSlot::Secondary);
            if attack.is_ranged && kind == WeaponGroup::Bows {
                let shot = BowShot {
                    start: now,
                    hit: attack.hit || attack.shield_block,
                };
                self.shots[event.attacker_idx] = Some(shot);
                if attack.hit && attack.damage > 0 {
                    self.last_hit[event.defender_idx] = Some(shot.impact_at());
                }
                self.swings[event.attacker_idx][hand] = None;
                continue;
            }
            self.swings[event.attacker_idx][hand] = Some(Swing {
                start: now,
                weapon: kind,
                thrust: attack.use_jab || attack.is_ranged || kind == WeaponGroup::Spears,
            });
        }
        self.seen = sim.combat_events.len();
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        sim: &SimState,
        catalog: &WeaponCatalog,
        players: &[PlayerConfig; 2],
        colors: [Color32; 2],
    ) {
        let view = Rect::from_min_max(rect.min, rect.max - egui::vec2(0., 27.));
        if view.height() < 4. || view.width() < 4. {
            return;
        }
        let footer = Rect::from_min_max(egui::pos2(rect.left(), view.bottom() + 3.), rect.max);
        ui.allocate_ui_at_rect(footer, |ui| {
            ui.horizontal_centered(|ui| {
                ui.selectable_value(&mut self.first_person, false, "Original");
                ui.selectable_value(&mut self.first_person, true, "First person");
                if self.first_person {
                    ui.separator();
                    if ui
                        .small_button("Switch view")
                        .on_hover_text("Watch from the other fighter’s eyes")
                        .clicked()
                    {
                        self.pov = 1 - self.pov;
                    }
                }
                ui.separator();
                ui.small(format!("{:.0} ft", sim.distance()));
                if self.first_person && view.width() > 360. {
                    ui.add(egui::Label::new(&players[self.pov].name).truncate(true));
                }
            });
        });
        let now = ui.input(|i| i.time);
        self.events(sim, catalog, now);
        let actions: [ActionPose; 2] = std::array::from_fn(|i| {
            let magic = &sim.combatants[i].state.magic;
            ActionPose {
                spell: self.casts[i]
                    .pose(magic.casting.is_some() || magic.channeling.is_some(), now),
                shot: self.shots[i].and_then(|shot| shot.pose(now)),
            }
        });
        if actions
            .iter()
            .any(|p| p.spell.is_some() || p.shot.is_some())
        {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
        if !self.first_person {
            self.positions = None;
            original::draw(ui, view, sim, catalog, players, colors, actions);
            return;
        }
        let me = self.pov;
        let them = 1 - me;
        let c = &sim.combatants[me];
        let mut animate = false;
        for hands in &mut self.swings {
            for swing in hands {
                if swing.is_some_and(|s| now - s.start >= SWING_SECONDS) {
                    *swing = None;
                }
                animate |= swing.is_some();
            }
        }

        let targets = std::array::from_fn(|i| {
            f64::from(sim.actors[i].position.x) * f64::from(sim.config.tile_size_ft)
        });
        let travel = self.positions.get_or_insert(Travel {
            from: targets,
            to: targets,
            started: now,
        });
        if travel.to != targets {
            *travel = Travel {
                from: travel.sample(now),
                to: targets,
                started: now,
            };
        }
        let position = travel.sample(now);
        let moving = position != targets;
        animate |= moving;
        let facing = if position[them] < position[me] || (position[them] == position[me] && me == 1)
        {
            -1.0
        } else {
            1.0
        };
        let camera_z = position[me] * facing * 0.14;
        let depth = stage_distance(position[them] - position[me]);
        let far_end = if facing > 0. {
            f64::from(sim.config.grid_width) * f64::from(sim.config.tile_size_ft)
        } else {
            0.
        };
        let far = stage_distance(far_end - position[me]).max(depth) + 3.5;
        let stride = |i: usize| {
            if moving && travel.from[i] != targets[i] {
                ((position[i] * 0.6).sin() as f32)
                    * (((now - travel.started) / 0.28).clamp(0., 1.) * std::f64::consts::PI).sin()
                        as f32
            } else {
                0.
            }
        };
        let eye = eye_height(players[me].mounted, incapacitated(c)) + stride(me).abs() * 0.034;
        let painter = ui.painter_at(view);
        self.hall.draw(
            &painter,
            view,
            camera_z.rem_euclid(f64::from(hall::BAY)) as f32,
            eye,
            far,
        );
        let focal = hall::focal(view.width(), view.height());
        let horizon = view.top() + view.height() * hall::HORIZON;
        let feet = egui::pos2(view.center().x, horizon + focal * eye / depth);
        let scale = focal * 1.88 / (98. * depth);
        let foe = &sim.combatants[them];
        let loadout = |i: usize| {
            let fighter = &sim.combatants[i];
            let offense = &fighter.sheet.offense;
            let offhand = held_offhand(fighter, &players[i], catalog);
            let base = [
                group(catalog, &offense.weapon.name),
                offhand.unwrap_or(WeaponGroup::Unarmed),
            ];
            let color = colors[i];
            fighters::Loadout {
                hands: std::array::from_fn(|h| self.swings[i][h].map_or(base[h], |s| s.weapon)),
                has_offhand: offhand.is_some() || self.swings[i][1].is_some(),
                shield: fighter.state.shield_intact && fighter.sheet.defense.shield_name.is_some(),
                mounted: players[i].mounted,
                cloth: u32::from_be_bytes([0, color.r(), color.g(), color.b()]),
            }
        };
        let dark = Color32::from_black_alpha(95);
        painter.add(egui::epaint::EllipseShape::filled(
            feet,
            egui::vec2(23. * scale, 3.7 * scale),
            dark,
        ));
        let recoil = self.last_hit[them].map_or(0., |start| {
            let t = ((now - start) / 0.4).clamp(0., 1.) as f32;
            if t < 1. {
                animate = true;
            }
            (std::f32::consts::PI * t).sin()
        });
        let material = self
            .material
            .get_or_insert_with(|| fighters::material(ui.ctx()))
            .id();
        let art = fighters::Art::new(&painter, material, feet, scale);
        let figure = if incapacitated(foe) {
            art.pose(-29., -2., 0.92, 0.92, 1.46)
        } else {
            art.pose(0., 0., 1., 1., 0.065 * recoil)
        };
        let guards = self.guard_at.map(|start| {
            start.map_or(0., |start| {
                let t = ((now - start) / 0.46).clamp(0., 1.) as f32;
                if t >= 1. {
                    return 0.;
                }
                animate = true;
                0.55 * (t * std::f32::consts::PI).sin()
            })
        });
        let poses = std::array::from_fn(|h| {
            self.swings[them][h].map_or(if h == 1 { guards[them] } else { 0. }, |s| s.pose(now))
        });
        let incoming_target = egui::pos2(view.center().x, view.bottom());
        fighters::opponent(
            &figure,
            &loadout(them),
            poses,
            stride(them),
            actions[them],
            incoming_target,
        );

        let mine = loadout(me);
        let hand_scale = (view.height() * 0.0109).min(view.width() * 0.0093);
        let us = actions[me];
        let bow = us.shot.is_some() || mine.hands[0] == WeaponGroup::Bows;
        if bow && (us.shot.is_some() || us.spell.is_none()) {
            let raised = us.shot.map_or(0., |s| s.raise());
            let grip = egui::pos2(
                view.center().x + view.width() * (0.12 - 0.065 * raised),
                view.top() + view.height() * (0.74 - 0.10 * raised + stride(me) * 0.009),
            );
            let bow_art = fighters::Art::new(&painter, material, grip, hand_scale * 0.83)
                .pose(0., 0., 1., 1., -0.16);
            let aim = figure.pt(0., -52. - if players[them].mounted { 29. } else { 0. });
            fighters::first_person_bow(&bow_art, us, aim, scale);
        } else {
            for h in [1, 0] {
                if h == 1 && !mine.has_offhand && !mine.shield {
                    continue;
                }
                let side = if h == 0 { 1. } else { -1. };
                let swing = self.swings[me][h];
                let pose = swing.map_or(if h == 1 { guards[me] } else { 0. }, |s| s.pose(now));
                let spell = us.spell.filter(|_| h == 0);
                let lift = spell.map_or(0., |glow| glow.lift);
                let thrust = swing.is_some_and(|s| s.thrust);
                let arc = if thrust { pose * 0.21 } else { pose };
                let down = if incapacitated(c) { 0.25 } else { 0. };
                let hand = egui::pos2(
                    view.center().x + side * view.width() * (0.29 - arc.abs() * 0.40 - 0.12 * lift),
                    view.top()
                        + view.height()
                            * (0.84 + down - pose.abs() * 0.07 - 0.17 * lift + stride(me) * 0.009),
                );
                let size = if thrust { 1. - pose.abs() * 0.22 } else { 1. };
                let grip = fighters::Art::new(&painter, material, hand, hand_scale * size).pose(
                    0.,
                    0.,
                    side,
                    1.,
                    side * (-0.23 - arc * 1.28),
                );
                if let Some(glow) = spell {
                    fighters::casting_hand(&grip, glow);
                } else if h == 1 && mine.shield && !mine.has_offhand {
                    fighters::weapon(&grip.pose(0., 0., 2.4, 2.4, 0.), WeaponGroup::Shields);
                } else {
                    fighters::weapon(&grip, mine.hands[h]);
                    fighters::gauntlet(&grip);
                }
            }
        }
        if animate {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_retreat_and_ground_level_share_the_same_perspective() {
        for distance in [0., 1., 20., 200., 4000., f64::from(i32::MAX)] {
            assert!(stage_distance(distance).is_finite());
            assert!(stage_distance(distance + 1.) >= stage_distance(distance));
            assert_eq!(stage_distance(distance), stage_distance(-distance));
        }
        assert!(eye_height(false, true) < eye_height(false, false));
        assert!(eye_height(true, false) > eye_height(false, false));
        let travel = Travel {
            from: [-150., 20.],
            to: [-160., 18.],
            started: 10.,
        };
        assert_eq!(travel.sample(9.), travel.from);
        assert_eq!(travel.sample(11.), travel.to);
        assert!(travel.sample(10.14)[0] < -150.);
    }

    #[test]
    fn stepping_an_actual_attack_animates_its_hand_once_and_reset_clears_it() {
        use super::super::{Catalog, SimGuiApp};
        let mut app =
            SimGuiApp::with_presets(Catalog::new(vec![]), Catalog::new(vec![]), vec![], None);
        app.sim.config.set_start_distance(0.);
        app.reset_positions();
        for tick in 1..=120 {
            app.sim.tick();
            let new = &app.sim.combat_events[app.arena.seen..];
            let strike = new.iter().rev().find_map(|e| {
                let sim::CombatEventKind::Attack(a) = &e.kind else {
                    return None;
                };
                match &a.damage_source {
                    sim::DamageSource::Weapon { slot, name } => {
                        Some((e.attacker_idx, *slot, group(&app.weapon_catalog, name)))
                    }
                    sim::DamageSource::Unarmed { .. } => {
                        Some((e.attacker_idx, a.weapon_slot, WeaponGroup::Unarmed))
                    }
                    _ => None,
                }
            });
            let now = f64::from(tick);
            app.arena.events(&app.sim, &app.weapon_catalog, now);
            if let Some((who, slot, kind)) = strike {
                let hand = usize::from(slot == sim::WeaponSlot::Secondary);
                app.arena.events(&app.sim, &app.weapon_catalog, now + 0.1);
                let swing = app.arena.swings[who][hand].unwrap();
                assert_eq!(swing.start, now);
                assert_eq!(swing.weapon, kind);
                app.reset_positions();
                assert_eq!(app.arena.seen, 0);
                assert!(app.arena.swings.iter().flatten().all(Option::is_none));
                return;
            }
        }
        panic!("the close-range fixture should resolve a physical attack");
    }

    #[test]
    fn both_volfango_presets_hold_two_short_swords_including_the_defensive_offhand() {
        use super::super::{Catalog, SimGuiApp};
        let presets =
            hackmaster_sim::data::load_fighter_presets("data/sim/fighter_presets.json").unwrap();
        let mut app = SimGuiApp::with_presets(Catalog::new(vec![]), presets, vec![], None);
        for (name, attacks) in [
            ("Volfango Drakos", false),
            ("Volfango Drakos (Perfect Two-Weapon)", true),
        ] {
            app.apply_default_fighter_preset(1, name, None);
            app.reset_positions();
            let who = &app.sim.combatants[1];
            assert_eq!(
                group(&app.weapon_catalog, &who.sheet.offense.weapon.name),
                WeaponGroup::SmallSwords
            );
            assert_eq!(
                held_offhand(who, &app.players[1], &app.weapon_catalog),
                Some(WeaponGroup::SmallSwords)
            );
            assert_eq!(who.sheet.offense.offhand.is_some(), attacks);
        }
    }

    #[test]
    fn vill_fires_a_drawn_bow_once_then_returns_to_guard() {
        use super::super::{Catalog, SimGuiApp};
        let presets =
            hackmaster_sim::data::load_fighter_presets("data/sim/fighter_presets.json").unwrap();
        let mut app = SimGuiApp::with_presets(Catalog::new(vec![]), presets, vec![], None);
        app.apply_default_fighter_preset(0, "Vill", None);
        app.reset_positions();
        for _ in 0..50 {
            app.sim.tick();
            let now = f64::from(app.sim.elapsed_seconds);
            app.arena.events(&app.sim, &app.weapon_catalog, now);
            if let Some(shot) = app.arena.shots[0] {
                assert!(app.arena.swings[0][0].is_none());
                assert!(shot.pose(now + 0.49).unwrap().draw() > 0.98);
                assert_eq!(shot.pose(now + 0.67).unwrap().draw(), 0.);
                app.arena.events(&app.sim, &app.weapon_catalog, now + 2.);
                assert!(app.arena.shots[0].unwrap().pose(now + 2.).is_none());
                app.reset_positions();
                assert!(app.arena.shots.iter().all(Option::is_none));
                return;
            }
        }
        panic!("Vill should fire a recurve bow from the opening distance");
    }

    #[test]
    fn manual_casts_animate_the_caster_and_fade_after_cancel_or_release() {
        use super::super::{Catalog, SimGuiApp, game_logic};
        let mut app =
            SimGuiApp::with_presets(Catalog::new(vec![]), Catalog::new(vec![]), vec![], None);
        app.players[1].level = 10;
        for id in ["spell_streamline", "echo_strike"] {
            app.players[1].magic.learn_spell(id);
        }
        for (id, cancel) in [("spell_streamline", true), ("echo_strike", false)] {
            app.reset_positions();
            app.handle_spell_action(1, game_logic::SpellAction::Cast(id.into()));
            assert!(app.spell_error.is_none());
            app.arena.events(&app.sim, &app.weapon_catalog, 10.);
            assert!(app.arena.casts[0].pose(false, 10.).is_none());
            if cancel {
                assert!(app.sim.combatants[1].state.magic.casting.is_some());
                assert!(app.arena.casts[1].pose(true, 20.).is_some());
                app.handle_spell_action(1, game_logic::SpellAction::Cancel);
                app.arena.events(&app.sim, &app.weapon_catalog, 20.);
                assert!(app.arena.casts[1].pose(false, 20.2).is_some());
            } else {
                assert!(app.sim.combatants[1].state.magic.casting.is_none());
                assert!(app.arena.casts[1].pose(false, 10.2).is_some());
            }
            app.arena.events(&app.sim, &app.weapon_catalog, 22.);
            assert!(app.arena.casts[1].pose(false, 22.).is_none());
        }
    }

    #[test]
    fn swings_wind_up_cut_and_return_to_guard() {
        let swing = Swing {
            start: 2.,
            weapon: WeaponGroup::LargeSwords,
            thrust: false,
        };
        assert_eq!(swing.pose(2.), 0.);
        assert!(swing.pose(2.1) < 0.);
        assert!(swing.pose(2.3) > 0.9);
        assert_eq!(swing.pose(3.), 0.);
    }
}
