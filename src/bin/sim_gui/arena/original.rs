//! Original side-on duel with world-fixed distance marks.
use super::{PlayerConfig, SimState, WeaponCatalog, WeaponGroup, group, held_offhand};
use super::{actions::ActionPose, sim::SimConfig};
use eframe::egui::{self, Color32, Pos2, Rect};

/// Keep the opening view steady until a fighter needs more room on either side.
fn fight_view_tiles(config: SimConfig, positions: [i32; 2]) -> std::ops::Range<f64> {
    let [a, b] = positions.map(f64::from);
    let opening_tiles = f64::from(config.start_distance) / f64::from(config.tile_size_ft.max(0.01));
    let span = opening_tiles.max((b - a).abs()).max(1.0) * 1.5;
    let opening_center = f64::from(config.grid_width - 1) * 0.5;
    let center = opening_center.clamp(a.max(b) - span * 0.4, a.min(b) + span * 0.4);
    center - span * 0.5..center + span * 0.5
}

pub(super) fn draw(
    ui: &egui::Ui,
    rect: Rect,
    sim: &SimState,
    catalog: &WeaponCatalog,
    players: &[PlayerConfig; 2],
    colors: [Color32; 2],
    actions: [ActionPose; 2],
) {
    let padding = 20.0;
    if rect.width() <= padding * 2.0 || rect.height() <= 0.0 {
        return;
    }
    let painter = &ui.painter_at(rect);
    let ground_y = rect.center().y + rect.height() * 0.15;
    let left = rect.left() + padding;
    let right = rect.right() - padding;
    let arena_width = (right - left).max(1.0);
    let positions = [sim.actors[0].position.x, sim.actors[1].position.x];
    let view = fight_view_tiles(sim.config, positions);
    let span = view.end - view.start;
    let screen_x = |tile: f64| left + ((tile - view.start) / span) as f32 * arena_width;
    let ground = (2.0, Color32::from_gray(80));
    painter.line_segment(
        [Pos2::new(left, ground_y), Pos2::new(right, ground_y)],
        ground,
    );
    // World-fixed ground marks make movement visible while the camera pans.
    let spacing = 2.0_f64.powf((span / 8.0).log2().ceil());
    let first_mark = (view.start / spacing).ceil() * spacing;
    for i in 0..=8 {
        let tile = first_mark + f64::from(i) * spacing;
        if tile > view.end {
            break;
        }
        let x = screen_x(tile);
        painter.line_segment(
            [Pos2::new(x, ground_y), Pos2::new(x, ground_y + 4.0)],
            ground,
        );
    }
    let [mut x0, mut x1] = positions.map(|x| screen_x(f64::from(x)));
    let gap = (x1 - x0).abs();
    let min_gap = 28.0_f32.min(arena_width);
    if gap < min_gap {
        let dir = if x1 >= x0 { 1.0 } else { -1.0 };
        if sim.combatants[0].sheet.offense.weapon.reach_ft
            >= sim.combatants[1].sheet.offense.weapon.reach_ft
        {
            x1 = x0 + dir * min_gap;
        } else {
            x0 = x1 - dir * min_gap;
        }
    }

    let shift = (left - x0.min(x1)).max(0.0) - (x0.max(x1) - right).max(0.0);
    x0 += shift;
    x1 += shift;
    let direction = if x1 >= x0 { 1. } else { -1. };
    let fighter_positions = [(0usize, x0, direction), (1usize, x1, -direction)];
    for (idx, x, facing) in fighter_positions {
        let combatant = &sim.combatants[idx];
        let player = &players[idx];
        let player_color = colors[idx];
        let knocked_back = combatant.state.knockback_immobile_seconds > 0;
        let downed = combatant.state.hp <= 0 || combatant.state.trauma_remaining_seconds > 0;
        let hands = Hands {
            primary: group(catalog, &combatant.sheet.offense.weapon.name),
            secondary: held_offhand(combatant, player, catalog),
            action: actions[idx],
            aim: Pos2::new(
                [x1, x0][idx],
                ground_y
                    - if super::incapacitated(&sim.combatants[1 - idx]) {
                        6.
                    } else if players[1 - idx].mounted {
                        87.
                    } else {
                        24.
                    },
            ),
        };
        draw_person(
            painter,
            Pos2::new(x, ground_y),
            facing,
            player_color,
            downed,
            knocked_back,
            hands,
            player.mounted,
        );
        if knocked_back && !downed {
            painter.text(
                Pos2::new(x, ground_y - 56.0),
                egui::Align2::CENTER_CENTER,
                "knocked down",
                egui::TextStyle::Small.resolve(ui.style()),
                Color32::from_rgb(230, 160, 90),
            );
        }
    }
}

fn draw_person(
    painter: &egui::Painter,
    base: Pos2,
    facing: f32,
    color: Color32,
    downed: bool,
    knocked_back: bool,
    hands: Hands,
    mounted: bool,
) {
    let head_color = color;
    let body_color = Color32::from_gray(230);
    let stroke = (2.0, body_color);

    if downed || knocked_back {
        let torso_start = Pos2::new(base.x - facing * 2.0, base.y - 4.0);
        let torso_end = Pos2::new(base.x + facing * 16.0, base.y - 4.0);
        let head = Pos2::new(base.x + facing * 22.0, base.y - 6.0);
        painter.line_segment([torso_start, torso_end], stroke);
        painter.line_segment(
            [torso_start, Pos2::new(base.x - facing * 6.0, base.y - 1.0)],
            stroke,
        );
        painter.line_segment(
            [torso_start, Pos2::new(base.x + facing * 4.0, base.y - 10.0)],
            stroke,
        );
        painter.circle_filled(head, 6.0, head_color);
        painter.line_segment(
            [torso_end, Pos2::new(base.x + facing * 10.0, base.y - 12.0)],
            stroke,
        );
        draw_weapons(
            painter,
            Pos2::new(base.x + facing * 6.0, base.y - 10.0),
            facing,
            hands,
        );
        return;
    }

    if mounted {
        draw_mounted_person(painter, base, facing, head_color, hands);
        return;
    }

    let head = Pos2::new(base.x, base.y - 34.0);
    let neck = Pos2::new(base.x, base.y - 26.0);
    let torso = Pos2::new(base.x, base.y - 14.0);
    painter.circle_filled(head, 6.5, head_color);
    painter.line_segment([neck, torso], stroke);
    painter.line_segment([torso, Pos2::new(base.x - 6.0, base.y - 2.0)], stroke);
    painter.line_segment([torso, Pos2::new(base.x + 6.0, base.y - 2.0)], stroke);
    let arm_start = Pos2::new(base.x, base.y - 22.0);
    let arm_end = Pos2::new(base.x + facing * 12.0, base.y - 18.0 - hands.lift());
    painter.line_segment([arm_start, arm_end], stroke);
    draw_weapons(painter, arm_end, facing, hands);
}

fn draw_mounted_person(
    painter: &egui::Painter,
    base: Pos2,
    facing: f32,
    rider_color: Color32,
    hands: Hands,
) {
    let scale = 3.0_f32;
    let pt = |dx: f32, dy: f32| Pos2::new(base.x + facing * dx * scale, base.y + dy * scale);

    let horse_line = Color32::from_rgb(205, 176, 136);
    let horse_accent = Color32::from_rgb(140, 113, 84);
    let outline = (2.2, horse_line);
    let leg_stroke = (2.3, horse_line);

    // Large line-art horse body outline with an explicit neck silhouette.
    let rump = pt(-21.0, -17.0);
    let croup = pt(-14.0, -21.2);
    let back_mid = pt(-6.0, -23.3);
    let withers = pt(1.5, -24.5);
    let neck_crest = pt(10.5, -29.0);
    let poll = pt(17.2, -30.2);
    let forehead = pt(21.0, -29.2);
    let nose_bridge = pt(27.0, -26.8);
    let muzzle_tip = pt(31.4, -23.6);
    let chin = pt(29.4, -19.8);
    let jaw = pt(23.0, -17.9);
    let throat_latch = pt(16.6, -19.6);
    let neck_base_front = pt(10.8, -21.8);
    let chest = pt(7.8, -17.7);
    let belly_front = pt(5.0, -14.0);
    let belly_mid = pt(-4.8, -13.2);
    let belly_rear = pt(-15.5, -14.2);

    painter.line_segment([rump, croup], outline);
    painter.line_segment([croup, back_mid], outline);
    painter.line_segment([back_mid, withers], outline);
    painter.line_segment([withers, neck_crest], outline);
    painter.line_segment([neck_crest, poll], outline);
    painter.line_segment([poll, forehead], outline);
    painter.line_segment([forehead, nose_bridge], outline);
    painter.line_segment([nose_bridge, muzzle_tip], outline);
    painter.line_segment([muzzle_tip, chin], outline);
    painter.line_segment([chin, jaw], outline);
    painter.line_segment([jaw, throat_latch], outline);
    painter.line_segment([throat_latch, neck_base_front], outline);
    painter.line_segment([neck_base_front, chest], outline);
    painter.line_segment([chest, belly_front], outline);
    painter.line_segment([belly_front, belly_mid], outline);
    painter.line_segment([belly_mid, belly_rear], outline);
    painter.line_segment([belly_rear, rump], outline);

    // Tail.
    painter.line_segment([pt(-20.8, -18.1), pt(-28.6, -27.8)], outline);
    painter.line_segment([pt(-20.2, -16.9), pt(-28.0, -22.1)], (1.6, horse_accent));

    // Head and face details.
    painter.line_segment([pt(19.3, -31.0), pt(20.8, -34.4)], outline);
    painter.line_segment([pt(16.8, -31.0), pt(17.3, -34.1)], outline);
    painter.line_segment([pt(25.8, -25.4), pt(29.3, -24.1)], (1.2, horse_line));
    painter.circle_filled(pt(24.2, -25.8), 1.25, Color32::from_rgb(38, 30, 24));
    painter.circle_filled(pt(30.2, -22.6), 0.95, Color32::from_rgb(66, 46, 32));

    // All hoof points are exactly on the ground line (base.y).
    let legs = [
        (
            -15.5_f32, -14.0_f32, -17.2_f32, -5.8_f32, -16.6_f32, 0.0_f32,
        ),
        (-7.5, -13.6, -6.8, -5.2, -7.4, 0.0),
        (4.5, -16.3, 6.5, -6.5, 6.1, 0.0),
        (9.6, -17.2, 12.4, -6.0, 11.8, 0.0),
    ];
    for (sx, sy, kx, ky, hx, hy) in legs {
        let hip = pt(sx, sy);
        let knee = pt(kx, ky);
        let hoof = pt(hx, hy);
        painter.line_segment([hip, knee], leg_stroke);
        painter.line_segment([knee, hoof], leg_stroke);
        painter.circle_filled(knee, 1.6, horse_accent);
        painter.line_segment(
            [
                Pos2::new(hoof.x - facing * 2.6, hoof.y),
                Pos2::new(hoof.x + facing * 2.6, hoof.y),
            ],
            (2.3, horse_accent),
        );
    }

    // Rider line art.
    let rider_stroke = (2.0, Color32::from_gray(232));
    let saddle = pt(-2.2, -24.2);
    let rider_hips = Pos2::new(saddle.x - facing * 1.5, saddle.y + 3.0);
    let rider_torso = Pos2::new(rider_hips.x - facing * 0.5, rider_hips.y - 12.0);
    let rider_neck = Pos2::new(rider_torso.x, rider_torso.y - 8.0);
    let rider_head = Pos2::new(rider_neck.x, rider_neck.y - 8.0);
    painter.circle_filled(rider_head, 6.5, rider_color);
    painter.line_segment([rider_neck, rider_torso], rider_stroke);
    painter.line_segment([rider_torso, rider_hips], rider_stroke);
    painter.line_segment(
        [
            rider_hips,
            Pos2::new(rider_hips.x - facing * 6.0, rider_hips.y + 4.5),
        ],
        rider_stroke,
    );
    painter.line_segment(
        [
            rider_hips,
            Pos2::new(rider_hips.x + facing * 5.0, rider_hips.y + 4.2),
        ],
        rider_stroke,
    );
    let arm_start = Pos2::new(rider_torso.x + facing * 0.8, rider_torso.y + 2.0);
    let arm_end = Pos2::new(
        arm_start.x + facing * 12.0,
        arm_start.y + 1.5 - hands.lift(),
    );
    painter.line_segment([arm_start, arm_end], rider_stroke);
    let weapon_anchor = arm_end;
    draw_weapons(painter, weapon_anchor, facing, hands);
}
#[derive(Clone, Copy)]
struct Hands {
    primary: WeaponGroup,
    secondary: Option<WeaponGroup>,
    action: ActionPose,
    aim: Pos2,
}
impl Hands {
    fn lift(self) -> f32 {
        if let Some(shot) = self.action.shot {
            5. + 3. * shot.draw()
        } else {
            self.action.spell.map_or(0., |s| s.lift * 12.)
        }
    }
}

fn draw_weapons(painter: &egui::Painter, hand: Pos2, facing: f32, hands: Hands) {
    if let Some(shot) = hands.action.shot {
        let pull = shot.draw();
        let pt = |x: f32, y: f32| hand + egui::vec2(x * facing, y);
        let tip = -4. - 2. * pull;
        let notch = -4. - 10. * pull;
        for side in [-1., 1.] {
            let limb = [hand, pt(-0.7, side * 6.), pt(tip, side * (12. - pull))];
            painter.add(egui::Shape::line(
                limb.to_vec(),
                (2.1, Color32::from_gray(221)),
            ));
            painter.line_segment([limb[2], pt(notch, 0.)], (1., Color32::from_gray(169)));
        }
        painter.line_segment([pt(-12., 2.), pt(notch, 0.)], (2., Color32::from_gray(218)));
        if let Some(spell) = hands.action.spell {
            spell.draw(painter, pt(notch, -3.), 11.);
        }
        let aim = hands.aim - egui::vec2(0., if shot.hit { 0. } else { 20. });
        shot.arrow(painter, pt(notch, 0.), pt(-14., 0.), aim, [16., 16.], 4.);
        return;
    }
    if let Some(weapon) = hands.secondary {
        let other_hand = hand + egui::vec2(-6.0 * facing, 3.0);
        painter.line_segment(
            [hand - egui::vec2(9.0 * facing, 4.0), other_hand],
            (1.5, Color32::from_gray(175)),
        );
        draw_weapon_icon(painter, other_hand, facing, weapon);
    }
    if let Some(spell) = hands.action.spell {
        painter.circle_filled(hand, 2.4, Color32::from_gray(226));
        spell.draw(painter, hand + egui::vec2(facing * 2., -5.), 11.);
    } else {
        draw_weapon_icon(painter, hand, facing, hands.primary);
    }
}

fn draw_weapon_icon(painter: &egui::Painter, pos: Pos2, facing: f32, icon: WeaponGroup) {
    let stroke = (2.0, Color32::from_gray(220));
    let accent = Color32::from_gray(170);
    match icon {
        WeaponGroup::LargeSwords => {
            let tip = Pos2::new(pos.x + facing * 12.0, pos.y - 10.0);
            let guard = Pos2::new(pos.x + facing * 3.0, pos.y - 2.0);
            painter.line_segment([pos, tip], stroke);
            painter.line_segment(
                [
                    Pos2::new(guard.x - facing * 3.0, guard.y + 2.0),
                    Pos2::new(guard.x + facing * 3.0, guard.y - 2.0),
                ],
                stroke,
            );
            painter.circle_filled(Pos2::new(pos.x - facing * 1.0, pos.y + 1.0), 1.5, accent);
        }
        WeaponGroup::SmallSwords => {
            let tip = Pos2::new(pos.x + facing * 8.0, pos.y - 6.0);
            let guard = Pos2::new(pos.x + facing * 2.0, pos.y - 1.0);
            painter.line_segment([pos, tip], stroke);
            painter.line_segment(
                [
                    Pos2::new(guard.x - facing * 2.0, guard.y + 1.5),
                    Pos2::new(guard.x + facing * 2.0, guard.y - 1.5),
                ],
                stroke,
            );
        }
        WeaponGroup::Axes => {
            let handle_end = Pos2::new(pos.x + facing * 8.0, pos.y - 6.0);
            painter.line_segment([pos, handle_end], stroke);
            let blade_top = Pos2::new(handle_end.x + facing * 3.0, handle_end.y - 3.0);
            let blade_bottom = Pos2::new(handle_end.x + facing * 3.0, handle_end.y + 3.0);
            painter.line_segment([handle_end, blade_top], stroke);
            painter.line_segment([handle_end, blade_bottom], stroke);
        }
        WeaponGroup::Spears => {
            let tip = Pos2::new(pos.x + facing * 16.0, pos.y - 10.0);
            let base = Pos2::new(pos.x + facing * 11.0, pos.y - 7.0);
            painter.line_segment([pos, tip], stroke);
            painter.line_segment([tip, Pos2::new(base.x, base.y + 3.0)], stroke);
            painter.line_segment([tip, Pos2::new(base.x, base.y - 3.0)], stroke);
        }
        WeaponGroup::Polearms => {
            let tip = Pos2::new(pos.x + facing * 18.0, pos.y - 12.0);
            let blade_back = Pos2::new(tip.x - facing * 4.0, tip.y + 2.0);
            let blade_low = Pos2::new(tip.x - facing * 2.0, tip.y + 7.0);
            painter.line_segment([pos, tip], stroke);
            painter.line_segment([tip, blade_back], stroke);
            painter.line_segment([blade_back, blade_low], stroke);
            painter.line_segment([blade_low, tip], stroke);
            painter.line_segment(
                [
                    blade_back,
                    Pos2::new(blade_back.x - facing * 3.0, blade_back.y - 2.0),
                ],
                stroke,
            );
        }
        WeaponGroup::Bows => {
            let grip = Pos2::new(pos.x + facing * 2.0, pos.y - 4.0);
            let top = Pos2::new(grip.x, grip.y - 8.0);
            let mid = Pos2::new(grip.x + facing * 4.0, grip.y);
            let bottom = Pos2::new(grip.x, grip.y + 8.0);
            painter.line_segment([pos, grip], stroke);
            painter.line_segment([top, mid], stroke);
            painter.line_segment([mid, bottom], stroke);
            painter.line_segment([top, bottom], (1.0, accent));
        }
        WeaponGroup::Crossbows => {
            let stock_end = Pos2::new(pos.x + facing * 10.0, pos.y - 2.0);
            let limb_center = Pos2::new(pos.x + facing * 6.0, pos.y - 4.0);
            painter.line_segment([pos, stock_end], stroke);
            painter.line_segment(
                [
                    Pos2::new(limb_center.x, limb_center.y - 4.0),
                    Pos2::new(limb_center.x, limb_center.y + 4.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(limb_center.x - facing * 3.0, limb_center.y - 4.0),
                    Pos2::new(limb_center.x - facing * 3.0, limb_center.y + 4.0),
                ],
                (1.0, accent),
            );
            painter.line_segment(
                [
                    Pos2::new(pos.x + facing * 5.0, pos.y - 4.0),
                    Pos2::new(pos.x + facing * 9.0, pos.y - 4.0),
                ],
                (1.0, accent),
            );
        }
        WeaponGroup::Blunt => {
            let end = Pos2::new(pos.x + facing * 8.0, pos.y - 6.0);
            painter.line_segment([pos, end], stroke);
            let head = Rect::from_center_size(end, egui::vec2(5.0, 5.0));
            painter.rect_filled(head, 1.0, accent);
        }
        WeaponGroup::Lashes => {
            let p1 = Pos2::new(pos.x + facing * 4.0, pos.y - 6.0);
            let p2 = Pos2::new(pos.x + facing * 8.0, pos.y - 2.0);
            let p3 = Pos2::new(pos.x + facing * 12.0, pos.y - 8.0);
            painter.line_segment([pos, p1], stroke);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
            painter.circle_filled(p3, 2.0, accent);
        }
        WeaponGroup::Basic => {
            let end = Pos2::new(pos.x + facing * 9.0, pos.y - 7.0);
            painter.line_segment([pos, end], stroke);
            painter.circle_filled(Pos2::new(end.x - facing * 1.0, end.y), 1.5, accent);
        }
        WeaponGroup::Double => {
            let end = Pos2::new(pos.x + facing * 14.0, pos.y - 10.0);
            painter.line_segment([pos, end], stroke);
            painter.line_segment([pos, Pos2::new(pos.x + facing * 2.5, pos.y - 4.0)], stroke);
            painter.line_segment([end, Pos2::new(end.x - facing * 2.5, end.y + 4.0)], stroke);
        }
        WeaponGroup::Ensnaring => {
            let end = Pos2::new(pos.x + facing * 10.0, pos.y - 6.0);
            painter.line_segment([pos, end], stroke);
            let ring = Rect::from_center_size(end, egui::vec2(6.0, 6.0));
            painter.rect_stroke(ring, 3.0, (1.0, accent));
            painter.line_segment(
                [
                    Pos2::new(ring.left(), ring.center().y),
                    Pos2::new(ring.right(), ring.center().y),
                ],
                (1.0, accent),
            );
        }
        WeaponGroup::Shields => {
            let rect = Rect::from_center_size(
                Pos2::new(pos.x + facing * 6.0, pos.y - 6.0),
                egui::vec2(8.0, 12.0),
            );
            painter.rect_filled(rect, 2.0, Color32::from_gray(180));
            painter.line_segment(
                [
                    Pos2::new(rect.center().x, rect.top() + 2.0),
                    Pos2::new(rect.center().x, rect.bottom() - 2.0),
                ],
                (1.0, Color32::from_gray(120)),
            );
        }
        WeaponGroup::Unarmed => {
            painter.circle_filled(pos, 2.5, Color32::from_gray(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn knockdown_draws_fighter_on_ground_in_both_directions() {
        for facing in [-1.0, 1.0] {
            for knocked_back in [false, true] {
                let context = egui::Context::default();
                let base = Pos2::new(100.0, 100.0);
                let output = context.run(egui::RawInput::default(), |ctx| {
                    let painter = ctx.layer_painter(egui::LayerId::background());
                    draw_person(
                        &painter,
                        base,
                        facing,
                        Color32::RED,
                        false,
                        knocked_back,
                        Hands {
                            primary: WeaponGroup::Unarmed,
                            secondary: None,
                            action: ActionPose::default(),
                            aim: base,
                        },
                        false,
                    );
                });
                let head = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Circle(circle) if circle.fill == Color32::RED => {
                            Some(circle.center)
                        }
                        _ => None,
                    })
                    .expect("fighter head should be drawn");
                assert_eq!(
                    head,
                    if knocked_back {
                        Pos2::new(base.x + facing * 22.0, base.y - 6.0)
                    } else {
                        Pos2::new(base.x, base.y - 34.0)
                    }
                );
            }
        }
    }

    #[test]
    fn fight_view_shows_retreat_and_keeps_both_fighters_on_screen() {
        let config = SimConfig::new(200.0, 1.0);
        let opening = fight_view_tiles(config, [5, 205]);
        assert_eq!(fight_view_tiles(config, [-10, 185]), opening);
        for positions in [[-295, -245], [600, 540], [-2_000, 2_000]] {
            let view = fight_view_tiles(config, positions);
            for x in positions {
                assert!(view.start < f64::from(x) && f64::from(x) < view.end);
            }
        }
    }
}
