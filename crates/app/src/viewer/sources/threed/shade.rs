//! What is laid over the stage: the fighters' shadows, and the mirror image in Fountain of
//! Dreams' water (`lbShadow_8000F38C`, `HSD_ShadowStartRender`, `grIzumi`'s mirror camera). Both
//! are pictures drawn off screen first ([`Canvas`]).

use super::fighters::FighterGpu;
use eframe::glow;
use glam::{Mat4, Vec3};
use svr_render3d::camera::look_at;
use svr_render3d::model::Pass;
use svr_render3d_gl::{Canvas, Flat, Frame as GlFrame, MAX_SHADOWS, Projector, Style};

/// Where a fighter's shadow is drawn from: its camera bone, how far around it the picture
/// reaches, and how high the fighter stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caster {
    pub at: Vec3,
    pub reach: f32,
    pub height: f32,
}

/// The pictures' sizes in pixels. The game's are 256 square and 80 × 60; the shadows' edges
/// would show their pixels in a picture bigger than the game's.
const SHADOW_SIZE: i32 = 512;
const MIRROR_SIZE: (i32, i32) = (320, 240);
const WHITE: [f32; 3] = [1.0; 3];

/// The off-screen pictures, made when first needed.
#[derive(Default)]
pub struct ShadeGpu {
    shadows: Vec<Canvas>,
    mirror: Option<Canvas>,
    /// Making one failed: do without from then on.
    failed: bool,
}

impl ShadeGpu {
    pub fn take(&mut self) -> Vec<Canvas> {
        self.failed = true;
        let shadows = std::mem::take(&mut self.shadows);
        shadows.into_iter().chain(self.mirror.take()).collect()
    }

    fn make(&mut self, gl: &glow::Context, size: (i32, i32)) -> Option<Canvas> {
        if self.failed {
            return None;
        }
        Canvas::new(gl, size.0, size.1)
            .inspect_err(|e| {
                eprintln!("3D view: no shadows or mirror image: {e}");
                self.failed = true;
            })
            .ok()
    }

    /// Draw the shadows' pictures: each fighter in `shade` on white, seen from the light at `to`.
    /// Gives what each one was seen through.
    pub fn draw_shadows(
        &mut self,
        gl: &glow::Context,
        fighters: &FighterGpu,
        to: Vec3,
        shade: f32,
        lit: &Style,
    ) -> Vec<(Mat4, f32)> {
        let mut out = Vec::new();
        for (k, c) in fighters.casters().take(MAX_SHADOWS) {
            if self.shadows.len() <= out.len() {
                let Some(c) = self.make(gl, (SHADOW_SIZE, SHADOW_SIZE)) else {
                    break;
                };
                self.shadows.push(c);
            }
            let Some(canvas) = self.shadows.get(out.len()) else {
                break;
            };
            let (view, view_proj) = light_camera(&c, to);
            let frame = GlFrame {
                view_proj,
                view,
                height: SHADOW_SIZE as f32,
            };
            let style = Style {
                flat: Flat::Shape([shade; 3]),
                fog: None,
                shadows: &[],
                mirror: None,
                ..*lit
            };
            let outer = canvas.begin(gl, WHITE);
            for pass in [Pass::Opaque, Pass::Edge] {
                fighters.paint_shape(gl, &frame, pass, &style, k);
            }
            canvas.end(gl, outer);
            out.push((view_proj, c.height));
        }
        out
    }

    /// The shadows as `drawn` by [`ShadeGpu::draw_shadows`].
    pub fn shadows(&self, drawn: &[(Mat4, f32)]) -> Vec<Projector<'_>> {
        let each = self.shadows.iter().zip(drawn);
        // (the game samples 0.45 of the picture to each side of its middle)
        each.map(|(c, &(m, height))| Projector::new(c, m, 0.45, height))
            .collect()
    }

    /// Draw the mirror image: `paint` draws the scene as the camera under the water sees it.
    pub fn draw_mirror(&mut self, gl: &glow::Context, view: &Mirrored, paint: impl FnOnce(&GlFrame)) {
        if self.mirror.is_none() {
            self.mirror = self.make(gl, MIRROR_SIZE);
        }
        let Some(canvas) = &self.mirror else { return };
        let outer = canvas.begin(gl, WHITE);
        paint(&GlFrame {
            view_proj: view.view_proj,
            view: view.view,
            height: MIRROR_SIZE.1 as f32,
        });
        canvas.end(gl, outer);
    }

    pub fn mirror(&self, view: &Mirrored) -> Option<Projector<'_>> {
        let c = self.mirror.as_ref()?;
        Some(Projector::new(c, view.view_proj, 0.49, 0.0))
    }
}

/// What the camera under the water sees the scene through.
#[derive(Clone, Copy)]
pub struct Mirrored {
    pub view: Mat4,
    pub view_proj: Mat4,
}

impl Mirrored {
    /// The camera from `eye` to `target` as deep under the water as it is above it.
    pub fn new(eye: Vec3, target: Vec3, projection: Mat4) -> Mirrored {
        let down = |v: Vec3| Vec3::new(v.x, -v.y, v.z);
        let view = look_at(down(eye), down(target), Vec3::Y);
        Mirrored {
            view,
            view_proj: projection * view,
        }
    }
}

/// How far away the light's camera stands, and how far it sees.
const LIGHT_DISTANCE: f32 = 100.0;
const LIGHT_DEPTH: f32 = 5000.0;

/// The camera a fighter's shadow is seen by: from the light, without perspective, `reach`
/// around the fighter.
fn light_camera(c: &Caster, to: Vec3) -> (Mat4, Mat4) {
    let up = if to.x * to.x + to.z * to.z > 1e-6 {
        Vec3::Y
    } else {
        Vec3::NEG_Z
    };
    let view = look_at(c.at + to * LIGHT_DISTANCE, c.at, up);
    let r = c.reach.max(1.0);
    let flat = Mat4::from_scale(Vec3::new(1.0 / r, 1.0 / r, -1.0 / LIGHT_DEPTH));
    (view, flat * view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_sees_the_fighter_in_the_middle() {
        let c = Caster {
            at: Vec3::new(20.0, 10.0, 0.0),
            reach: 18.0,
            height: 0.0,
        };
        for to in [Vec3::Y, Vec3::new(0.5, 1.0, 0.3).normalize()] {
            let (_, m) = light_camera(&c, to);
            assert!(m.project_point3(c.at).truncate().length() < 1e-5);
            // along the light everything lands on the same place
            let below = m.project_point3(c.at - to * 10.0);
            assert!(below.truncate().length() < 1e-5 && below.z.abs() < 1.0);
            // and what is to the side is as far to the side
            let side = to.cross(Vec3::Z).normalize() * 9.0;
            let at = m.project_point3(c.at + side).truncate().length();
            assert!((at - 0.5).abs() < 1e-5, "{at}");
        }
    }

    #[test]
    fn the_mirrored_camera_sees_a_point_where_its_mirror_image_is() {
        use svr_render3d::camera::perspective;
        let (eye, target) = (Vec3::new(3.0, 40.0, 200.0), Vec3::new(1.0, 10.0, 0.0));
        let p = perspective(0.5, 1.2, 1.0, 1000.0);
        let above = p * look_at(eye, target, Vec3::Y);
        let m = Mirrored::new(eye, target, p);
        // on the water both see a point upside down from each other
        let (a, b) = (
            above.project_point3(Vec3::new(5.0, 0.0, 7.0)),
            m.view_proj.project_point3(Vec3::new(5.0, 0.0, 7.0)),
        );
        assert!((a.x - b.x).abs() < 1e-5 && (a.y + b.y).abs() < 1e-5, "{a} {b}");
    }
}
