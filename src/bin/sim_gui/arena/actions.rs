//! Presentation of resolved bow attacks and the engine's spell lifecycle.
use super::{ease, sim};
use eframe::egui::{self, Color32, Painter, Pos2, Shape, Stroke, Vec2};

#[derive(Default)]
pub(super) struct Casting {
    started: Option<f64>,
    end: Option<(f64, bool)>,
}

impl Casting {
    pub fn event(&mut self, kind: &sim::SpellEventKind, now: f64) {
        use sim::SpellEventKind::*;
        match kind {
            CastStarted => {
                self.started = Some(now);
                self.end = None;
            }
            CastCompleted => {
                // Give instant spells a visible gathering gesture before the flash.
                let release = self.started.map_or(now, |start| now.max(start + 0.25));
                self.end = Some((release, true));
            }
            CastFailed | CastCancelled | CastInterrupted | ChannelStopped => {
                self.end = Some((now, false))
            }
            _ => {}
        }
    }

    pub fn pose(&self, active: bool, now: f64) -> Option<SpellGlow> {
        let age = (now - self.started.unwrap_or(now - 1.)).max(0.) as f32;
        let mut lift = 0.25 + 0.75 * ease((age / 0.25).min(1.));
        let mut burst = 0.;
        let mut faded = false;
        if let Some((end, success)) = self.end {
            let t = ((now - end) / 0.65).max(0.) as f32;
            if t < 1. {
                burst = if success { t } else { 0. };
                faded = !success;
                if !active {
                    lift *= 1. - ease(t);
                }
            } else if !active {
                return None;
            }
        } else if !active {
            return None;
        }
        Some(SpellGlow {
            lift,
            burst,
            faded,
            angle: (now % 64.) as f32 * 3.5,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct SpellGlow {
    pub lift: f32,
    burst: f32,
    faded: bool,
    angle: f32,
}

impl SpellGlow {
    pub fn draw(self, painter: &Painter, center: Pos2, radius: f32) {
        let energy = self.lift;
        let radius = radius * (0.58 + 0.42 * energy + 1.25 * self.burst);
        let (r, g, b) = if self.faded {
            (169, 155, 192)
        } else {
            (92, 222, 250)
        };
        let tint = |a: f32| Color32::from_rgba_unmultiplied(r, g, b, (a * energy) as u8);
        painter.circle_filled(center, radius, tint(31.));
        painter.circle_filled(center, radius * 0.60, tint(55.));
        let core = radius * (0.15 + 0.07 * (self.angle * 2.).sin());
        painter.circle_filled(center, core.max(1.), tint(255.));
        let at = |angle: f32, distance: f32| center + Vec2::angled(angle) * (distance * radius);
        for i in 0..5 {
            let a = self.angle + i as f32 * std::f32::consts::TAU / 5.;
            let points = [at(a, 0.74), at(a + 0.25, 0.91), at(a + 0.49, 0.88)];
            painter.add(Shape::line(
                points.to_vec(),
                Stroke::new((radius * 0.043).max(1.), tint(223.)),
            ));
            let spark = at(-a, 0.53 + 0.19 * (a * 2.).sin());
            painter.circle_filled(spark, (radius * 0.054).max(0.9), tint(238.));
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct BowShot {
    pub start: f64,
    pub hit: bool,
}

#[derive(Clone, Copy)]
pub(super) struct ShotPose {
    phase: f32,
    pub hit: bool,
}

const SHOT_SECONDS: f64 = 1.10;
const IMPACT_PHASE: f32 = 0.93;

impl BowShot {
    pub fn impact_at(self) -> f64 {
        self.start + SHOT_SECONDS * f64::from(IMPACT_PHASE)
    }
    pub fn pose(self, now: f64) -> Option<ShotPose> {
        let phase = ((now - self.start) / SHOT_SECONDS) as f32;
        (phase < 1.).then_some(ShotPose {
            phase: phase.max(0.),
            hit: self.hit,
        })
    }
}

impl ShotPose {
    pub fn draw(self) -> f32 {
        if self.phase < 0.46 {
            ease(self.phase / 0.46)
        } else {
            1. - ease(((self.phase - 0.46) / 0.085).min(1.))
        }
    }

    pub fn raise(self) -> f32 {
        if self.phase < 0.46 {
            self.draw()
        } else {
            1. - ease(((self.phase - IMPACT_PHASE) / (1. - IMPACT_PHASE)).clamp(0., 1.))
        }
    }

    pub fn draw_hand(self) -> f32 {
        if self.phase < 0.46 {
            self.draw()
        } else {
            1. - ease(((self.phase - 0.54) / 0.32).clamp(0., 1.))
        }
    }

    // The loose arrow starts at the fully drawn string. Its projected length
    // shrinks away from the viewer and grows when fired back at the camera.
    pub fn arrow(
        self,
        painter: &Painter,
        nock: Pos2,
        released_from: Pos2,
        target: Pos2,
        length: [f32; 2],
        arc: f32,
    ) {
        if self.phase >= IMPACT_PHASE {
            return;
        }
        let t = ((self.phase - 0.46) / (IMPACT_PHASE - 0.46)).clamp(0., 1.);
        let origin = if t > 0. { released_from } else { nock };
        let direction = (target - origin).normalized();
        let start = origin + direction * length[0];
        let mut tip = start.lerp(target, t);
        tip.y -= arc * 4. * t * (1. - t);
        let mut tangent = target - start;
        tangent.y -= arc * 4. * (1. - 2. * t);
        let axis = if t > 0. && tangent.length() > 1. {
            tangent.normalized()
        } else {
            direction
        };
        let size = egui::lerp(length[0]..=length[1], t);
        let tail = tip - axis * size;
        let across = egui::vec2(-axis.y, axis.x);
        let width = (size * 0.035).clamp(1.1, 4.2);
        painter.line_segment([tail, tip], (width + 1.5, Color32::from_rgb(56, 42, 32)));
        painter.line_segment([tail, tip], (width, Color32::from_rgb(222, 183, 116)));
        let head = tip - axis * (width * 3.6);
        painter.add(Shape::convex_polygon(
            vec![
                tip,
                head + across * (width * 1.5),
                head - across * (width * 1.5),
            ],
            Color32::from_rgb(218, 228, 225),
            Stroke::NONE,
        ));
        for side in [-1., 1.] {
            painter.line_segment(
                [
                    tail + across * (width * 2. * side),
                    tail + axis * (width * 4.),
                ],
                (width, Color32::from_rgb(218, 192, 155)),
            );
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct ActionPose {
    pub spell: Option<SpellGlow>,
    pub shot: Option<ShotPose>,
}
