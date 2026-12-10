//! Low-resolution raycast of a vaulted stone gallery. Each ray uses a common forward
//! axis, so its intersection distance is also the depth used to project the fighters.
use eframe::egui::{self, Color32, TextureHandle, TextureOptions};

const HALF_WIDTH: f32 = 3.75;
pub(super) const BAY: f32 = 5.4;
const RIB: f32 = 0.32;
const TEX: usize = 128;

type Rgb = [f32; 3];

fn shade(c: Rgb, light: f32) -> Rgb {
    c.map(|v| v * light)
}

fn hash(x: u32, y: u32) -> u32 {
    let n = x
        .wrapping_mul(374761393)
        .wrapping_add(y.wrapping_mul(668265263));
    let n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    n ^ (n >> 16)
}

struct Stone(Vec<f32>);

impl Default for Stone {
    fn default() -> Self {
        let mut texels = Vec::with_capacity(TEX * TEX);
        for y in 0..TEX as u32 {
            for x in 0..TEX as u32 {
                let row = y / 24;
                let col_x = (x + (row % 2) * 31) % TEX as u32;
                let col = col_x / 64;
                let (u, v) = (col_x % 64, y % 24);
                let grain = (hash(x, y) % 9) as f32 + (hash(x / 4, y / 3) % 8) as f32;
                let mut value = 0.78 + ((hash(col, row) % 24) as f32 + grain) / 100.0;
                if u < 2 || v < 2 {
                    value *= 0.50;
                } else if u == 2 || v == 2 {
                    value += 0.18;
                } else if u > 61 || v > 21 {
                    value *= 0.86;
                }
                if (x / 3 + y / 2 + hash(col, row) % 49) % 51 == 0 {
                    value *= 0.91;
                }
                texels.push(value);
            }
        }
        Self(texels)
    }
}

impl Stone {
    fn at(&self, u: f32, v: f32) -> f32 {
        let x = (u * 48.0).floor() as i32 as usize & (TEX - 1);
        let y = (v * 48.0).floor() as i32 as usize & (TEX - 1);
        self.0[y * TEX + x]
    }
}

#[derive(Default)]
pub(super) struct Hall {
    texture: Option<TextureHandle>,
    key: Option<([usize; 2], i32, i32, i32)>,
    stone: Stone,
}

pub(super) fn focal(w: f32, h: f32) -> f32 {
    (h * 0.88).min(w * 0.92)
}
pub(super) const HORIZON: f32 = 0.46;

impl Hall {
    pub(super) fn draw(
        &mut self,
        painter: &egui::Painter,
        rect: egui::Rect,
        z: f32,
        eye: f32,
        far: f32,
    ) {
        let resolution = (rect.width() / 480.0).max(rect.height() / 300.0).max(1.0);
        let size = [
            (rect.width() / resolution).round().max(1.0) as usize,
            (rect.height() / resolution).round().max(1.0) as usize,
        ];
        // Sub-pixel camera changes can reuse the uploaded frame.
        let key = (
            size,
            (z.rem_euclid(BAY) * 48.0).round() as i32,
            (eye * 64.0).round() as i32,
            (far * 32.0).round() as i32,
        );
        if self.key != Some(key) {
            let image = self.render(
                size,
                key.1 as f32 / 48.0,
                key.2 as f32 / 64.0,
                key.3 as f32 / 32.0,
            );
            if let Some(texture) = &mut self.texture {
                texture.set(image, TextureOptions::NEAREST);
            } else {
                self.texture = Some(painter.ctx().load_texture(
                    "arena gallery",
                    image,
                    TextureOptions::NEAREST,
                ));
            }
            self.key = Some(key);
        }
        painter.image(
            self.texture.as_ref().unwrap().id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)),
            Color32::WHITE,
        );
    }

    fn render(&self, size: [usize; 2], z: f32, eye: f32, far: f32) -> egui::ColorImage {
        let [w, h] = size;
        let f = focal(w as f32, h as f32);
        let mut pixels = vec![Color32::BLACK; w * h];
        for y in 0..h {
            let dy = (h as f32 * HORIZON - y as f32 - 0.5) / f;
            for x in 0..w {
                let dx = (x as f32 + 0.5 - w as f32 * 0.5) / f;
                let side = dx.abs().max(0.00001);
                let mut depth = far;
                let mut surface = Surface::End;
                let mut nearest = |d: f32, which| {
                    if d > 0.0 && d < depth {
                        depth = d;
                        surface = which;
                    }
                };
                nearest(HALF_WIDTH / side, Surface::Wall);
                if dy < 0.0 {
                    nearest(-eye / dy, Surface::Floor);
                }
                // Two pitched sections on each side form a six-sided barrel vault.
                for (height, slope) in [(5.8, 0.29), (7.22, 0.98)] {
                    nearest((height - eye) / (dy + slope * side), Surface::Vault);
                }
                let (mut px, mut py, mut pz) = (dx * depth, eye + dy * depth, z + depth);
                let mut rib_face = false;
                {
                    // Raised transverse arch. Test the near face of the last bay
                    // before the hit, then the jamb/soffit on the inside of the band.
                    let face_z = ((pz) / BAY).floor() * BAY;
                    let t = face_z - z;
                    let ax = side * t;
                    let ay = eye + dy * t;
                    if t > 0.0
                        && (ax > HALF_WIDTH - 0.28
                            || ay > 5.53 - 0.29 * ax
                            || ay > 6.90 - 0.98 * ax)
                    {
                        depth = t;
                        px = dx * t;
                        py = ay;
                        pz = face_z;
                        surface = Surface::Rib;
                        rib_face = true;
                    } else {
                        let t = ((HALF_WIDTH - 0.28) / side)
                            .min(positive_div(5.53 - eye, dy + 0.29 * side))
                            .min(positive_div(6.90 - eye, dy + 0.98 * side));
                        if t < depth && (z + t).rem_euclid(BAY) < RIB {
                            depth = t;
                            px = dx * t;
                            py = eye + dy * t;
                            pz = z + t;
                            surface = Surface::Rib;
                        }
                    }
                }
                let u = pz.rem_euclid(BAY);
                let lamp_z = (u - 1.28).abs();
                let lamp_x = (HALF_WIDTH - px.abs()).abs();
                let lamp_y = py - 2.10;
                let fire = 1.0
                    / (1.0
                        + 1.4 * lamp_z * lamp_z
                        + 1.15 * lamp_y * lamp_y
                        + 0.85 * lamp_x * lamp_x);
                let mut rgb = match surface {
                    Surface::Wall => self.wall(u, py, pz),
                    Surface::Floor => self.floor(px, pz),
                    Surface::Vault => shade([48., 54., 61.], self.stone.at(pz, px * 1.3)),
                    Surface::End => self.gate(px, py),
                    Surface::Rib => {
                        let band = if py < 3.5 { py } else { px.abs() * 1.35 + 3.5 };
                        let joint = (band * 2.1).rem_euclid(1.);
                        let stone =
                            self.stone.at(pz + px, py) * if joint < 0.065 { 0.68 } else { 1.0 };
                        shade(
                            if rib_face {
                                [102., 101., 99.]
                            } else {
                                [64., 70., 75.]
                            },
                            stone,
                        )
                    }
                };
                let fog = 1.0 / (1.0 + depth * 0.026);
                let vignette = (1.0 - 0.15 * dx * dx - 0.10 * dy * dy).max(0.64);
                for (i, warmth) in [1.45, 0.65, 0.14].into_iter().enumerate() {
                    rgb[i] = (rgb[i] * (0.91 + fire * warmth) * fog
                        + [27., 33., 43.][i] * (1.0 - fog))
                        * vignette;
                }
                pixels[y * w + x] = Color32::from_rgb(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8);
            }
        }
        egui::ColorImage { size, pixels }
    }

    fn floor(&self, x: f32, z: f32) -> Rgb {
        let a = x.abs();
        let grain = self.stone.at(x * 1.35, z * (256.0 / 48.0 / BAY));
        if a > 1.10 {
            return shade([95., 93., 90.], grain);
        }
        if (0.93..0.98).contains(&a) || (1.055..1.085).contains(&a) {
            return shade([150., 119., 72.], grain);
        }
        let length = (z * (4.0 / BAY)).rem_euclid(1.0);
        let diamond = (length - 0.5).abs() * 2.0 + a * 1.45;
        let line = (diamond - 0.87).abs() < 0.034 || (diamond - 0.99).abs() < 0.024;
        let star =
            (length - 0.5).abs() * 6.0 + a * 0.48 < 0.22 || a * 3.3 + (length - 0.5).abs() < 0.16;
        shade(
            if line || star {
                [150., 128., 83.]
            } else if a > 0.99 {
                [42., 43., 43.]
            } else {
                [52., 74., 76.]
            },
            grain,
        )
    }

    fn wall(&self, u: f32, y: f32, z: f32) -> Rgb {
        let grain = self.stone.at(z, y);
        if y < 0.29 || (2.97..3.12).contains(&y) {
            return shade(
                [99., 96., 88.],
                grain * if (y * 24.).fract() < 0.32 { 0.73 } else { 1.0 },
            );
        }
        let window = (u - 3.65).abs();
        let arch = y + (window * 0.84).max(0.0);
        if window < 0.85 && y > 0.53 && arch < 2.95 {
            if window > 0.69 || y < 0.68 || arch > 2.76 {
                return shade([127., 118., 102.], grain);
            }
            if window < 0.045 || (y - 1.55).abs() < 0.05 {
                return [61., 60., 62.];
            }
            return shade([28., 42., 52.], 0.67 + y * 0.16);
        }
        let torch = u - 1.28;
        if torch.abs() < 0.17 && (1.59..2.40).contains(&y) {
            if y > 2.05 {
                let t = (y - 2.05) / 0.35;
                if (torch - 0.034 * t).abs() < 0.11 * (1. - t) {
                    return if torch.abs() < 0.035 && t < 0.57 {
                        [255., 245., 184.]
                    } else {
                        [255., 155., 53.]
                    };
                }
            } else if torch.abs() < 0.035 || (y > 1.98 && torch.abs() < 0.14) {
                return [92., 66., 42.];
            }
        }
        shade([83., 86., 88.], grain)
    }

    fn gate(&self, x: f32, y: f32) -> Rgb {
        let a = x.abs();
        let grain = self.stone.at(x, y);
        let arch = y + 0.73 * a;
        if a < 1.7 && arch < 3.92 {
            if a > 1.43 || arch > 3.63 {
                return shade([146., 135., 111.], grain);
            }
            // Raised portcullis with tapered teeth and a recessed lintel.
            let tooth = (x * 3.5 + 0.5).rem_euclid(1.0) - 0.5;
            if (arch > 3.12 && arch < 3.23)
                || (arch > 2.91 + tooth.abs() * 1.3 && tooth.abs() < 0.13)
            {
                return shade([47., 53., 57.], if tooth < 0. { 1.2 } else { 0.82 });
            }
            // The far doorway opens onto the last light outside the gallery.
            let ridge = 0.84 + 0.35 * (x * 3.3 + 0.4).sin() + 0.13 * (x * 6.0).sin();
            if y < ridge {
                return shade([45., 57., 65.], 0.81 + (y * 0.22));
            }
            if y < 1.1 + 0.40 * (x * 2.2).sin() {
                return [93., 85., 85.];
            }
            if (x - 0.45).powi(2) + (y - 1.52).powi(2) < 0.12 {
                return [255., 217., 149.];
            }
            let cloud = (y * 12. + (x * 2.4).sin() * 0.7 + (x * 5.3).sin() * 0.28)
                .sin()
                .max(0.)
                .powi(4);
            return [
                218. - y * 16. + cloud * 12.,
                151. - y * 12. + cloud * 9.,
                111. + y * 5. + cloud * 5.,
            ];
        }
        if (2.00..2.68).contains(&a) && y < 3.45 && y > 1.36 + (a - 2.34).abs() * 0.85 {
            let border = (a - 2.34).abs() > 0.276;
            let sigil = ((a - 2.34).abs() * 1.55 + (y - 2.48).abs() - 0.28).abs() < 0.052;
            return shade(
                if border || sigil {
                    [195., 154., 80.]
                } else {
                    [127., 51., 45.]
                },
                0.90 + 0.10 * (x * 25.).sin(),
            );
        }
        shade([83., 87., 93.], grain)
    }
}

fn positive_div(n: f32, d: f32) -> f32 {
    if d > 0.0 { n / d } else { f32::INFINITY }
}

#[derive(Clone, Copy)]
enum Surface {
    Floor,
    Wall,
    End,
    Vault,
    Rib,
}
