//! Articulated billboard figures and first-person equipment share the same weapon art.
use super::{
    WeaponGroup,
    actions::{ActionPose, SpellGlow},
};
use eframe::egui::{self, Color32, Painter, Pos2, Shape, Stroke, Vec2};

const INK: u32 = 0x23262c;
const IRON: u32 = 0x48535b;
const STEEL: u32 = 0x88979a;
const LIGHT: u32 = 0xbdc4bc;
const EDGE: u32 = 0xe5dcca;
const BRASS: u32 = 0xad8654;
const GOLD: u32 = 0xe2bf85;
const GLOVE: u32 = 0x4c3731;

fn color(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// A small repeating patina follows each articulated part through a swing.
pub(super) fn material(ctx: &egui::Context) -> egui::TextureHandle {
    let mut pixels = Vec::with_capacity(64 * 64);
    for y in 0..64u32 {
        for x in 0..64u32 {
            let noise = (x * 19 + y * 37 + (x * y ^ (y + 7) * 13)) % 29;
            let brushing = (x / 3 + y / 8) % 11;
            let wear = if (x + y * 3) % 61 == 1 && (x / 9 + y / 11) % 3 == 0 {
                22
            } else {
                0
            };
            let tone = (201 + noise + brushing + wear).min(255) as u8;
            pixels.push(Color32::from_rgb(
                tone,
                tone.saturating_sub(3),
                tone.saturating_sub(8),
            ));
        }
    }
    ctx.load_texture(
        "armour patina",
        egui::ColorImage {
            size: [64, 64],
            pixels,
        },
        egui::TextureOptions::NEAREST_REPEAT,
    )
}

pub(super) struct Art<'a> {
    painter: &'a Painter,
    material: egui::TextureId,
    origin: Pos2,
    right: Vec2,
    down: Vec2,
}

impl<'a> Art<'a> {
    pub(super) fn new(
        painter: &'a Painter,
        material: egui::TextureId,
        origin: Pos2,
        scale: f32,
    ) -> Self {
        Self {
            painter,
            material,
            origin,
            right: egui::vec2(scale, 0.),
            down: egui::vec2(0., scale),
        }
    }
    pub(super) fn pt(&self, x: f32, y: f32) -> Pos2 {
        self.origin + self.right * x + self.down * y
    }
    pub(super) fn pose(&self, x: f32, y: f32, sx: f32, sy: f32, rotation: f32) -> Self {
        let (s, c) = rotation.sin_cos();
        Self {
            painter: self.painter,
            material: self.material,
            origin: self.pt(x, y),
            right: (self.right * c + self.down * s) * sx,
            down: (self.down * c - self.right * s) * sy,
        }
    }
    fn poly(&self, c: u32, points: &[(f32, f32)]) {
        let base = color(c);
        let mut mesh = egui::Mesh::with_texture(self.material);
        let (min, max) = points
            .iter()
            .map(|(x, y)| x * 0.8 + y * 0.34)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p), hi.max(p))
            });
        for &(x, y) in points {
            let shade = 1.30 - 0.53 * (x * 0.8 + y * 0.34 - min) / (max - min).max(0.01);
            let lit = Color32::from_rgb(
                (f32::from(base.r()) * shade) as u8,
                (f32::from(base.g()) * shade) as u8,
                (f32::from(base.b()) * shade) as u8,
            );
            mesh.vertices.push(egui::epaint::Vertex {
                pos: self.pt(x, y),
                uv: egui::pos2(x / 20., y / 20.),
                color: lit,
            });
        }
        for i in 2..points.len() as u32 {
            mesh.add_triangle(0, i - 1, i);
        }
        self.painter.add(Shape::mesh(mesh));
    }
    fn line(&self, c: u32, width: f32, points: &[(f32, f32)]) {
        self.painter.add(Shape::line(
            points.iter().map(|&(x, y)| self.pt(x, y)).collect(),
            Stroke::new((self.right.length() * width).max(0.46), color(c)),
        ));
    }
    fn plate(&self, points: &[(f32, f32)], c: u32) {
        self.poly(c, points);
        let mut edge: Vec<_> = points.iter().map(|&(x, y)| self.pt(x, y)).collect();
        edge.push(edge[0]);
        self.painter.add(Shape::line(
            edge,
            Stroke::new((self.right.length() * 0.39).max(0.45), color(INK)),
        ));
    }
}

fn shaft(a: &Art, length: f32) {
    a.plate(
        &[(-1.6, 24.), (-1.6, -length), (1.8, -length), (1.8, 24.)],
        0x795238,
    );
    a.line(0xc3945e, 0.65, &[(-0.9, -length), (-0.9, 24.)]);
    for y in [-17., -14., -11., -8., 8., 11., 14.] {
        a.line(0x382a27, 1.2, &[(-1.5, y), (1.7, y - 1.0)]);
    }
}

pub(super) fn weapon(a: &Art, group: WeaponGroup) {
    use WeaponGroup::*;
    match group {
        LargeSwords | SmallSwords | Double => {
            let blade = a.pose(
                0.,
                -8.,
                1.,
                if group == SmallSwords { 0.71 } else { 1.0 },
                0.,
            );
            blade.plate(
                &[
                    (-3.4, 0.),
                    (-3., -34.),
                    (-2.0, -50.),
                    (0.3, -62.),
                    (2.4, -51.),
                    (3.5, -2.),
                    (2.8, 0.),
                ],
                STEEL,
            );
            blade.poly(
                0xc8d4ce,
                &[
                    (-3.4, 0.),
                    (-3., -34.),
                    (-2., -50.),
                    (0.3, -62.),
                    (-0.15, -40.),
                    (-0.55, 0.),
                ],
            );
            blade.poly(
                0x586a73,
                &[
                    (-0.55, 0.),
                    (-0.15, -40.),
                    (0.3, -62.),
                    (1.5, -46.),
                    (1.7, 0.),
                ],
            );
            blade.line(EDGE, 0.55, &[(-2.9, -3.), (-2.4, -40.), (0.3, -61.)]);
            blade.line(
                0xece2b8,
                0.56,
                &[(0., -4.), (-1.2, -6.), (0., -9.), (1.1, -6.), (0., -4.)],
            );
            a.plate(&[(-2.25, -7.), (2.15, -7.), (2., 9.), (-2., 9.)], GLOVE);
            for y in [-4., -1., 2., 5.] {
                a.line(0xb08b67, 0.8, &[(-2., y), (2., y - 1.8)]);
            }
            a.plate(
                &[
                    (-10., -5.),
                    (-8.8, -8.),
                    (-3.5, -10.),
                    (3.5, -10.),
                    (9.2, -8.),
                    (10.2, -5.),
                    (7., -6.),
                    (0., -7.6),
                    (-7., -6.),
                ],
                BRASS,
            );
            a.line(
                GOLD,
                0.85,
                &[(-9.2, -6.9), (-3.4, -9.3), (3., -9.3), (9., -7.)],
            );
            a.plate(
                &[(-2.2, 8.), (2.2, 8.), (3.2, 11.), (0., 14.), (-3.3, 11.)],
                BRASS,
            );
        }
        Axes | Polearms | Spears => {
            let top = if group == Axes { 32. } else { 54. };
            shaft(a, top);
            let head = a.pose(0., -top, 1., 1., 0.);
            head.plate(
                &[(-2.2, 7.), (-1.8, -4.), (0., -19.), (2., -4.), (2.4, 7.)],
                STEEL,
            );
            head.poly(LIGHT, &[(-1.9, 4.), (-1.6, -4.), (0., -19.), (0.1, 4.)]);
            if group != Spears {
                head.plate(
                    &[
                        (-1., -4.),
                        (-7., -6.),
                        (-13., -11.),
                        (-14., -4.),
                        (-12., 3.),
                        (-8., 7.),
                        (-4., 4.),
                        (-1., 3.),
                    ],
                    STEEL,
                );
                head.poly(
                    LIGHT,
                    &[
                        (-13., -11.),
                        (-14., -4.),
                        (-12., 3.),
                        (-8., 7.),
                        (-9., 2.),
                        (-11., -4.),
                    ],
                );
                head.poly(IRON, &[(-9., -4.), (-2., -2.), (-1., 2.), (-6., 3.)]);
                head.plate(
                    &[
                        (1., -4.),
                        (5., -5.),
                        (9., -2.),
                        (11., 1.),
                        (5., 0.),
                        (1., 2.),
                    ],
                    IRON,
                );
            }
            for y in [4., 7., 10.] {
                head.line(BRASS, 1., &[(-2., y), (2., y)]);
            }
        }
        Bows | Crossbows => {
            if group == Crossbows {
                shaft(a, 37.);
            }
            let b = if group == Crossbows {
                a.pose(0., -30., 0.75, 0.75, 1.5)
            } else {
                a.pose(0., 0., 1., 1., 0.)
            };
            let limbs = [
                (1., -39.),
                (-4.5, -27.),
                (-7., -10.),
                (-6., 7.),
                (-3., 23.),
                (4., 38.),
            ];
            b.line(INK, 3.9, &limbs);
            b.line(0xb48a57, 2.3, &limbs);
            b.line(LIGHT, 0.6, &[(1., -39.), (4., 38.)]);
            b.line(0x4a352c, 3.8, &[(-6.5, -5.), (-6., 6.)]);
        }
        Blunt | Basic => {
            shaft(a, 34.);
            a.plate(
                &[
                    (-2., -31.),
                    (-6., -34.),
                    (-7., -42.),
                    (-4., -47.),
                    (3., -47.),
                    (7., -42.),
                    (5., -34.),
                    (2., -31.),
                ],
                IRON,
            );
            a.poly(
                STEEL,
                &[
                    (-4., -46.),
                    (-1., -45.),
                    (-2., -33.),
                    (-5., -36.),
                    (-6., -42.),
                ],
            );
            a.line(LIGHT, 1.0, &[(1., -46.), (3., -42.), (1.5, -34.)]);
        }
        Shields => shield(a),
        Lashes | Ensnaring => {
            shaft(a, 15.);
            a.line(
                0xb6946c,
                1.7,
                &[
                    (0., -15.),
                    (-8., -26.),
                    (-16., -29.),
                    (-23., -23.),
                    (-26., -9.),
                    (-25., 5.),
                ],
            );
            if group == Ensnaring {
                a.line(
                    BRASS,
                    1.,
                    &[(-25., 4.), (-20., 12.), (-16., 4.), (-16., -28.)],
                );
            }
        }
        Unarmed => {}
    }
}

fn shield(a: &Art) {
    a.plate(
        &[
            (-12., -14.),
            (0., -17.),
            (12., -14.),
            (11., 2.),
            (7., 10.),
            (0., 17.),
            (-8., 10.),
            (-11., 2.),
        ],
        BRASS,
    );
    a.poly(
        0x425c62,
        &[
            (-10., -12.),
            (0., -15.),
            (10., -12.),
            (9., 2.),
            (6., 9.),
            (0., 14.),
            (-6., 9.),
            (-9., 2.),
        ],
    );
    a.poly(
        0x2f454a,
        &[(0., -15.), (10., -12.), (9., 2.), (6., 9.), (0., 14.)],
    );
    a.poly(
        GOLD,
        &[
            (0., -10.),
            (2., -2.),
            (6., 0.),
            (2., 2.),
            (0., 10.),
            (-2., 2.),
            (-6., 0.),
            (-2., -2.),
        ],
    );
}

// The same articulated stave and nocking point are used at both camera distances.
fn drawn_bow(a: &Art, pull: f32, nock: Pos2) {
    let tip = 7. + 4. * pull;
    let height = 39. - 2.5 * pull;
    for side in [-1., 1.] {
        let limb = [
            (0., 0.),
            (-0.8, side * 10.),
            (1.5, side * 24.),
            (tip, side * height),
        ];
        a.line(INK, 3.9, &limb);
        a.line(0xc79c69, 2.4, &limb);
        a.line(
            BRASS,
            1.4,
            &[(tip - 1., side * (height - 2.)), (tip, side * height)],
        );
        a.painter.line_segment(
            [a.pt(tip, side * height), nock],
            Stroke::new((a.right.length() * 0.55).max(0.55), color(LIGHT)),
        );
    }
    a.line(GLOVE, 4., &[(0., -4.), (0., 4.)]);
}

fn nock_x(pull: f32) -> f32 {
    7. + 21. * pull
}

// Raised wrists expose the sleeve behind the vambrace in first person.
fn sleeve(a: &Art) {
    a.plate(
        &[(18., 37.), (29., 27.), (116., 108.), (83., 132.)],
        0x423b39,
    );
    a.poly(
        0x544740,
        &[(19., 37.), (22., 34.), (90., 119.), (83., 132.)],
    );
}

pub(super) fn first_person_bow(a: &Art, action: ActionPose, aim: Pos2, foe_scale: f32) {
    let shot = action.shot;
    let pull = shot.map_or(0., |s| s.draw());
    let target = if shot.is_some_and(|s| !s.hit) {
        aim + egui::vec2(32. * foe_scale, -12. * foe_scale)
    } else {
        aim
    };
    let rest = a.pt(nock_x(0.), 0.);
    let full = a.origin + (a.origin - target).normalized() * (a.right.length() * 25.);
    let nock = rest.lerp(full, pull);
    drawn_bow(a, pull, nock);
    if let Some(shot) = shot {
        shot.arrow(
            a.painter,
            nock,
            full,
            target,
            [
                (a.right.length() * 29.).min(full.distance(target) * 0.9),
                (foe_scale * 9.).max(5.),
            ],
            a.right.length() * 1.8,
        );
    }
    let support = a.pose(0., 1., -0.57, 0.57, 0.15);
    sleeve(&support);
    gauntlet(&support);
    let hand = rest.lerp(full, shot.map_or(0., |s| s.draw_hand()));
    let grip = Art { origin: hand, ..*a }.pose(1.4, 1., 0.62, 0.62, -0.34);
    sleeve(&grip);
    gauntlet(&grip);
    if let Some(spell) = action.spell {
        spell.draw(a.painter, hand, a.right.length() * 7.);
    }
}

pub(super) fn casting_hand(a: &Art, glow: SpellGlow) {
    sleeve(a);
    // Spread the steel-tipped fingers around the gathering light.
    for (x, y, dx) in [
        (-4., -12., -5.),
        (-1.8, -16., -2.6),
        (1.2, -17.5, 0.4),
        (4.2, -14., 2.),
    ] {
        let finger = [(x, 0.), (x + dx * 0.65, y * 0.54), (x + dx, y)];
        a.line(INK, 2.9, &finger);
        a.line(STEEL, 1.9, &finger);
    }
    gauntlet(a);
    glow.draw(a.painter, a.pt(-1., -17.), a.right.length() * 9.5);
}

pub(super) fn gauntlet(a: &Art) {
    a.plate(
        &[
            (1., 8.),
            (8., 5.),
            (15., 10.),
            (31., 34.),
            (17., 43.),
            (6., 23.),
        ],
        GLOVE,
    );
    a.plate(
        &[
            (4., 14.),
            (13., 9.),
            (20., 14.),
            (30., 32.),
            (18., 38.),
            (10., 25.),
        ],
        IRON,
    );
    a.poly(
        0x718183,
        &[
            (6., 15.),
            (12., 12.),
            (19., 16.),
            (24., 29.),
            (19., 33.),
            (12., 23.),
        ],
    );
    a.line(BRASS, 1.5, &[(9., 23.), (17., 20.), (22., 18.)]);
    a.plate(
        &[
            (-3., 8.),
            (4., 3.),
            (13., 5.),
            (17., 10.),
            (12., 15.),
            (4., 17.),
            (-1., 13.),
        ],
        STEEL,
    );
    a.line(LIGHT, 1., &[(-1., 10.), (5., 7.), (12., 8.), (15., 10.)]);
    a.plate(
        &[
            (-5., -5.),
            (2., -8.),
            (8., -5.),
            (10., 1.),
            (9., 8.),
            (3., 12.),
            (-4., 8.),
            (-6., 3.),
        ],
        GLOVE,
    );
    for i in 0..4 {
        let y = i as f32 * 2.85 - 5.5;
        let x = (i as f32 - 1.0).abs() * 0.7;
        a.plate(
            &[
                (-5. + x, y + 0.8),
                (-3. + x, y - 0.4),
                (2.8 + x, y - 0.1),
                (4.3 + x, y + 1.2),
                (3.4 + x, y + 2.6),
                (-3.8 + x, y + 2.4),
            ],
            if i == 3 { IRON } else { STEEL },
        );
        a.line(LIGHT, 0.5, &[(-3.5 + x, y + 0.4), (1.6 + x, y + 0.4)]);
    }
    a.plate(
        &[
            (1., -6.),
            (3., -8.),
            (6.2, -7.),
            (9., -3.),
            (8., 1.),
            (5., 1.),
            (3., -2.),
        ],
        STEEL,
    );
    a.line(LIGHT, 0.6, &[(2., -6.), (4., -7.), (6., -5.)]);
}

fn boot(a: &Art, step: f32) {
    let b = a.pose(0., step, 1., 1., 0.);
    b.plate(
        &[
            (-5., -37.),
            (5., -36.),
            (4., -20.),
            (2.8, -5.),
            (-4., -4.),
            (-6., -21.),
        ],
        0x493e3a,
    );
    b.plate(
        &[
            (-5., -27.),
            (-1., -30.),
            (4., -27.),
            (3., -19.),
            (0., -16.),
            (-5., -19.),
        ],
        STEEL,
    );
    b.poly(IRON, &[(-4., -18.), (1., -17.), (2., -6.), (-3., -5.)]);
    b.plate(
        &[
            (-4., -7.),
            (3., -7.),
            (6., -2.),
            (5., 0.),
            (-7., 0.),
            (-8., -2.),
        ],
        0x493c34,
    );
    b.line(0xa19179, 1., &[(-6., -1.7), (3., -1.7)]);
}

fn horse(a: &Art) {
    for x in [-10., 10.] {
        boot(&a.pose(x, 0., 0.83, 1., 0.), 0.);
    }
    a.plate(
        &[
            (-14., -42.),
            (-9., -51.),
            (8., -51.),
            (15., -42.),
            (12., -22.),
            (0., -18.),
            (-10., -22.),
        ],
        0x694938,
    );
    a.plate(
        &[
            (-9., -52.),
            (-9., -63.),
            (-4., -57.),
            (4., -57.),
            (8., -63.),
            (9., -51.),
            (7., -39.),
            (4., -32.),
            (-4., -32.),
            (-8., -41.),
        ],
        0x91684d,
    );
    a.poly(
        0xc0a887,
        &[(-2., -55.), (2., -55.), (1., -38.), (-1., -34.)],
    );
    a.line(INK, 1.6, &[(-7., -49.), (-4., -48.)]);
    a.line(INK, 1.6, &[(4., -48.), (7., -49.)]);
    a.line(BRASS, 1.3, &[(-6., -38.), (0., -36.), (6., -38.)]);
}

pub(super) struct Loadout {
    pub hands: [WeaponGroup; 2],
    pub has_offhand: bool,
    pub shield: bool,
    pub mounted: bool,
    pub cloth: u32,
}

pub(super) fn opponent(
    a: &Art,
    kit: &Loadout,
    swing: [f32; 2],
    stride: f32,
    action: ActionPose,
    incoming: Pos2,
) {
    if kit.mounted {
        horse(a);
    }
    let b = a.pose(0., if kit.mounted { -29. } else { 0. }, 1., 1., 0.);
    for side in [-1., 1.] {
        boot(
            &b.pose(side * 8., 0., side, 1., side * 0.06),
            stride * side * 2.5,
        );
    }
    b.plate(
        &[
            (-12., -53.),
            (12., -53.),
            (14., -33.),
            (5., -26.),
            (-13., -31.),
        ],
        0x494e50,
    );
    b.plate(
        &[(-8., -51.), (7., -51.), (8., -31.), (1., -26.), (-6., -30.)],
        kit.cloth,
    );
    b.line(BRASS, 1.2, &[(-6., -31.), (1., -27.), (6., -31.)]);
    b.plate(
        &[
            (-15., -74.),
            (-9., -81.),
            (8., -81.),
            (15., -74.),
            (11., -52.),
            (3., -46.),
            (-10., -51.),
        ],
        IRON,
    );
    b.poly(
        STEEL,
        &[
            (-12., -73.),
            (-7., -78.),
            (-1., -72.),
            (-2., -54.),
            (-9., -57.),
        ],
    );
    b.poly(
        0x687579,
        &[
            (-1., -72.),
            (8., -77.),
            (12., -72.),
            (9., -56.),
            (-2., -52.),
        ],
    );
    b.line(LIGHT, 1.1, &[(-10., -73.), (-2., -69.), (8., -73.)]);
    b.plate(
        &[(-10., -52.), (10., -54.), (10., -49.), (-9., -47.)],
        GLOVE,
    );
    b.poly(GOLD, &[(-2., -53.), (2., -53.), (2., -49.), (-2., -49.)]);
    // Cheek plates, aventail, eye slit and nasal form the helmet silhouette.
    b.plate(
        &[
            (-9., -88.),
            (-4., -96.),
            (3., -98.),
            (9., -90.),
            (10., -81.),
            (5., -75.),
            (-3., -74.),
            (-9., -80.),
        ],
        IRON,
    );
    b.poly(STEEL, &[(-8., -88.), (-4., -94.), (2., -97.), (3., -88.)]);
    b.poly(0x64737a, &[(2., -97.), (7., -92.), (9., -87.), (3., -88.)]);
    b.poly(
        0x211e23,
        &[(-8., -86.), (8., -87.), (6., -82.), (-6., -81.)],
    );
    b.line(GOLD, 1.1, &[(-8., -87.), (1., -88.), (8., -87.)]);
    b.poly(LIGHT, &[(-1., -88.), (1., -88.), (2., -80.), (0., -79.)]);
    b.poly(
        0x69767a,
        &[(-7., -82.), (-2., -80.), (0., -76.), (-5., -78.)],
    );
    // Pierced visor, temple rivets and articulated fauld catch the torchlight.
    for side in [-1., 1.] {
        let cheek = b.pose(0., 0., side, 1., 0.);
        for i in 0..3 {
            let x = 2.8 + i as f32 * 1.25;
            cheek.line(INK, 0.62, &[(x, -81.8), (x - 0.3, -79.3)]);
        }
        cheek.line(GOLD, 0.7, &[(6.3, -88.8), (6.9, -88.8)]);
        cheek.line(0x56666b, 0.65, &[(3., -68.), (3.8, -60.), (4.8, -57.)]);
        cheek.line(LIGHT, 0.44, &[(4., -67.), (4.7, -60.), (5.3, -58.)]);
        for row in 0..3 {
            let y = -48. + row as f32 * 3.2;
            cheek.poly(
                0x6c787c,
                &[(8., y), (11., y - 0.5), (12., y + 1.2), (8., y + 1.7)],
            );
        }
    }
    // Embroidered device on the fighter's surcoat.
    b.line(0xc09c65, 0.75, &[(-2., -44.), (1., -40.), (4., -44.)]);
    b.line(0xc09c65, 0.75, &[(-2., -40.), (1., -36.), (4., -40.)]);
    let bow =
        action.shot.is_some() || (kit.hands[0] == WeaponGroup::Bows && action.spell.is_none());
    let pull = action.shot.map_or(0., |s| s.draw());
    let bow_art = b.pose(-14., -65. - 3. * pull, 0.72, 0.72, -0.08);
    if bow {
        drawn_bow(&bow_art, pull, bow_art.pt(nock_x(pull), 0.));
        if let Some(shot) = action.shot {
            let width = a.painter.clip_rect().width();
            let target = incoming + egui::vec2(if shot.hit { 0. } else { width * 0.39 }, 0.);
            shot.arrow(
                a.painter,
                bow_art.pt(nock_x(pull), 0.),
                bow_art.pt(nock_x(1.), 0.),
                target,
                [
                    (bow_art.right.length() * 13.).max(3.),
                    (width * 0.10).clamp(18., 100.),
                ],
                width * 0.014,
            );
        }
    }
    for hand in 0..2 {
        let side = if hand == 0 { -1. } else { 1. };
        let arm = b.pose(side * 13., -74., side, 1., 0.);
        let reach = swing[hand];
        let spell = action.spell.filter(|_| hand == usize::from(bow));
        let fist = if bow && hand == 0 {
            (1., 9. - 3. * pull)
        } else if bow {
            (
                -27. + nock_x(pull) * 0.72,
                9. - 3. * pull - nock_x(pull) * 0.058,
            )
        } else if let Some(glow) = spell {
            (6. + 3. * glow.lift, 16. - 22. * glow.lift)
        } else {
            (6. + 7. * reach, 16. - 11. * reach)
        };
        arm.plate(
            &[
                (-4., 0.),
                (4., 0.),
                (9., 12.),
                (7., 19.),
                (2., 17.),
                (-2., 11.),
            ],
            0x51595a,
        );
        arm.plate(
            &[
                (-6., -1.),
                (-3., -6.),
                (2., -7.),
                (6., -4.),
                (7., 2.),
                (2., 5.),
                (-5., 4.),
            ],
            STEEL,
        );
        arm.line(LIGHT, 0.9, &[(-4., -2.), (-2., -5.), (2., -5.)]);
        arm.line(IRON, 5., &[(6., 16.), fist]);
        arm.line(0xa0aaac, 0.85, &[(0., 1.6), (4., 1.), (6., -0.2)]);
        arm.line(0x65757b, 1.6, &[(4., 6.), (6.8, 12.)]);
        let grip = arm.pose(fist.0, fist.1, 0.7, 0.7, 0.24 - reach * 1.7);
        if !bow && spell.is_none() && (hand == 0 || kit.has_offhand) {
            weapon(&grip, kit.hands[hand]);
        }
        grip.plate(
            &[
                (-3., -3.),
                (2., -4.),
                (4., -1.),
                (3., 4.),
                (-3., 4.),
                (-4., 1.),
            ],
            0x756858,
        );
        if let Some(glow) = spell {
            glow.draw(
                b.painter,
                grip.pt(1., -6.),
                (grip.right.length() * 14.).max(4.),
            );
        }
        if hand == 1 && kit.shield && !bow {
            shield(&grip.pose(0., 1., 1.7, 1.7, 0.));
        }
    }
}
