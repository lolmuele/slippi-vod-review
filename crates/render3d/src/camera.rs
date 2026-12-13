//! The 3D view's camera: where it looks from and at, turned and zoomed by the user; a simple
//! framing camera for dev tools. The game's own match camera is [`crate::gamecam`].

use glam::{Mat4, Vec3};

/// An axis-aligned box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    /// The box around `xyz` (3 floats a point); `None` without points or with only non-finite ones.
    pub fn of_points(xyz: &[f32]) -> Option<Bounds> {
        let mut b: Option<Bounds> = None;
        for p in xyz.as_chunks::<3>().0 {
            let v = Vec3::new(p[0], p[1], p[2]);
            if !v.is_finite() {
                continue;
            }
            b = Some(match b {
                Some(b) => Bounds {
                    min: b.min.min(v),
                    max: b.max.max(v),
                },
                None => Bounds { min: v, max: v },
            });
        }
        b
    }

    /// The box around the middle `keep` share of the points on each axis (0.9 drops the lowest
    /// and highest 5 %), so a far-off backdrop doesn't shrink what's in front.
    pub fn trimmed(xyz: &[f32], keep: f32) -> Option<Bounds> {
        let mut axes: [Vec<f32>; 3] = Default::default();
        for p in xyz.as_chunks::<3>().0 {
            if p.iter().all(|c| c.is_finite()) {
                for (a, c) in axes.iter_mut().zip(p) {
                    a.push(*c);
                }
            }
        }
        if axes[0].is_empty() {
            return None;
        }
        let cut = ((1.0 - keep.clamp(0.0, 1.0)) / 2.0 * axes[0].len() as f32) as usize;
        let mut lo = [0.0; 3];
        let mut hi = [0.0; 3];
        for (i, a) in axes.iter_mut().enumerate() {
            a.sort_by(f32::total_cmp);
            let last = a.len() - 1;
            lo[i] = a[cut.min(last)];
            hi[i] = a[last.saturating_sub(cut).max(cut.min(last))];
        }
        Some(Bounds {
            min: Vec3::from(lo),
            max: Vec3::from(hi),
        })
    }

    /// What a framing camera should show of a set of meshes (`xyz` per mesh). A stage is many
    /// small meshes around its middle and a few huge ones (sky domes, tunnels, far backdrops), so:
    /// the meshes no bigger than four times the median mesh (each mesh one vote, however many
    /// vertices it has), then the middle 90 % of their vertices on each axis.
    pub fn focus<'a>(meshes: impl IntoIterator<Item = &'a [f32]> + Clone) -> Option<Bounds> {
        let boxes: Vec<(&[f32], Bounds)> = meshes
            .into_iter()
            .filter_map(|m| Bounds::of_points(m).map(|b| (m, b)))
            .collect();
        let mut sizes: Vec<f32> = boxes.iter().map(|(_, b)| b.size().max_element()).collect();
        sizes.sort_by(f32::total_cmp);
        let median = *sizes.get(sizes.len() / 2)?;
        let limit = median * 4.0;
        let kept: Vec<f32> = boxes
            .iter()
            .filter(|(_, b)| b.size().max_element() <= limit)
            .flat_map(|(m, _)| m.iter().copied())
            .collect();
        Bounds::trimmed(&kept, 0.9)
    }

    pub fn union(self, o: Bounds) -> Bounds {
        Bounds {
            min: self.min.min(o.min),
            max: self.max.max(o.max),
        }
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }
}

/// What a camera that follows the fighters looks at: each frame's box around the fighters'
/// positions (`[x, y]`, at least [`FOLLOW_MIN`] big, a margin around them), averaged over the
/// frames given (the caller passes the last few, so the camera moves smoothly and stays a pure
/// function of the frame). `None` when no frame has a fighter.
pub fn follow<'a>(frames: impl IntoIterator<Item = &'a [[f32; 2]]>) -> Option<Bounds> {
    let (mut sum_min, mut sum_max, mut n) = (Vec3::ZERO, Vec3::ZERO, 0.0f32);
    for f in frames {
        let Some((c, half)) = frame_box(f, FOLLOW_MIN, FOLLOW_MARGIN) else {
            continue;
        };
        sum_min += c - half;
        sum_max += c + half;
        n += 1.0;
    }
    (n > 0.0).then(|| Bounds {
        min: sum_min / n,
        max: sum_max / n,
    })
}

/// One frame's box around the fighters (`[x, y]`): its middle and half size, at least `min` big,
/// `margin` around them. Fighters stand on their position, so the box reaches up from it.
fn frame_box(f: &[[f32; 2]], min: Vec3, margin: Vec3) -> Option<(Vec3, Vec3)> {
    let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for p in f.iter().filter(|p| p[0].is_finite() && p[1].is_finite()) {
        lo = lo.min(Vec3::new(p[0], p[1], 0.0));
        hi = hi.max(Vec3::new(p[0], p[1], 0.0));
    }
    if !lo.is_finite() {
        return None;
    }
    let (lo, hi) = (lo - margin, hi + margin + Vec3::new(0.0, 10.0, 0.0));
    Some(((lo + hi) * 0.5, ((hi - lo) * 0.5).max(min * 0.5)))
}

/// The smallest box [`follow`] frames (tuned so that close fighters look about as big as in the
/// game in Dolphin, 6.6 stage polish), and the margin around the fighters (world units).
pub const FOLLOW_MIN: Vec3 = Vec3::new(112.0, 64.0, 20.0);
pub const FOLLOW_MARGIN: Vec3 = Vec3::new(12.0, 8.0, 10.0);

/// A camera turning around a target. Melee's world is y up, and its stages face +z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    /// Turn about y (radians; 0 looks along -z from in front).
    pub yaw: f32,
    /// Tilt (radians; positive looks down).
    pub pitch: f32,
    pub distance: f32,
    /// Vertical field of view (radians).
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

impl Camera {
    pub const FOV_Y: f32 = 0.6;
    pub const PITCH: f32 = 0.15;

    /// A camera that shows all of `focus` in a viewport of `aspect` (width / height), with
    /// near and far planes that keep all of `scene` (which holds `focus`).
    pub fn framing(focus: &Bounds, scene: &Bounds, aspect: f32) -> Camera {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        let half = focus.size() * 0.5;
        let t = (Self::FOV_Y * 0.5).tan();
        // far enough that the box's front face fits both ways, with a margin
        let fit = (half.y / t).max(half.x / (t * aspect)) * 1.1 + half.z;
        let mut c = Camera {
            target: focus.center(),
            yaw: 0.0,
            pitch: Self::PITCH,
            distance: fit.max(1.0),
            fov_y: Self::FOV_Y,
            near: 1.0,
            far: 1000.0,
        };
        c.fit_planes(scene);
        c
    }

    /// A camera at `eye` looking at `target` with a vertical field of view of `fov_y` radians,
    /// its near and far planes around `scene`.
    pub fn looking(eye: Vec3, target: Vec3, fov_y: f32, scene: &Bounds) -> Camera {
        let off = eye - target;
        let distance = off.length();
        let (yaw, pitch) = if distance > 1e-6 && off.is_finite() {
            (off.x.atan2(off.z), (off.y / distance).clamp(-1.0, 1.0).asin())
        } else {
            (0.0, Self::PITCH)
        };
        let mut c = Camera {
            target: if target.is_finite() { target } else { Vec3::ZERO },
            yaw,
            pitch,
            distance: if distance.is_finite() {
                distance.max(0.1)
            } else {
                100.0
            },
            fov_y: if fov_y.is_finite() {
                fov_y.clamp(0.01, 3.0)
            } else {
                Self::FOV_Y
            },
            near: 1.0,
            far: 1000.0,
        };
        c.fit_planes(scene);
        c
    }

    /// Near and far planes around `scene` from where the camera is now.
    pub fn fit_planes(&mut self, scene: &Bounds) {
        let radius = scene.size().length() * 0.5;
        let d = (scene.center() - self.eye()).length();
        self.far = (d + radius) * 1.05 + 1.0;
        self.near = (d - radius).max(self.far * 1e-4).max(0.1);
    }

    pub fn eye(&self) -> Vec3 {
        let dir = Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.cos() * self.pitch.cos(),
        );
        self.target + dir * self.distance
    }

    pub fn view(&self) -> Mat4 {
        look_at(self.eye(), self.target, Vec3::Y)
    }

    /// OpenGL clip space (depth -1..1).
    pub fn projection(&self, aspect: f32) -> Mat4 {
        perspective(self.fov_y, aspect.max(1e-3), self.near, self.far)
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    /// Turn by a drag of `dx`, `dy` radians; the tilt stays short of straight up or down.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx;
        self.pitch = (self.pitch + dy).clamp(-1.5, 1.5);
    }

    /// Move closer (`factor` < 1) or away.
    pub fn zoom(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.distance = (self.distance * factor).max(0.1);
        }
    }
}

/// A right-handed view matrix: the camera at `eye` looking at `target`, `up` roughly up.
pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    let f = (target - eye).normalize_or(Vec3::NEG_Z);
    let s = f.cross(up).normalize_or(Vec3::X);
    let u = s.cross(f);
    Mat4::from_cols(
        glam::Vec4::new(s.x, u.x, -f.x, 0.0),
        glam::Vec4::new(s.y, u.y, -f.y, 0.0),
        glam::Vec4::new(s.z, u.z, -f.z, 0.0),
        glam::Vec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    )
}

/// A right-handed perspective projection into OpenGL's clip space (depth -1..1).
pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y * 0.5).tan();
    let nf = 1.0 / (near - far);
    Mat4::from_cols(
        glam::Vec4::new(f / aspect, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, f, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, (far + near) * nf, -1.0),
        glam::Vec4::new(0.0, 0.0, 2.0 * far * near * nf, 0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_and_projection_conventions() {
        let v = look_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        assert_eq!(v.transform_point3(Vec3::ZERO), Vec3::new(0.0, 0.0, -10.0));
        assert_eq!(v.transform_point3(Vec3::X).x, 1.0);
        let p = perspective(1.0, 1.0, 1.0, 100.0);
        assert!((p.project_point3(Vec3::new(0.0, 0.0, -1.0)).z + 1.0).abs() < 1e-5);
        assert!((p.project_point3(Vec3::new(0.0, 0.0, -100.0)).z - 1.0).abs() < 1e-5);
    }

    #[test]
    fn bounds_and_trimming() {
        let pts = [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, f32::NAN, 0.0, 0.0];
        let b = Bounds::of_points(&pts).unwrap();
        assert_eq!((b.min, b.max), (Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)));
        assert!(Bounds::of_points(&[]).is_none());
        // 98 points in 0..1 and two far away: trimming drops the far ones
        let mut v = Vec::new();
        for i in 0..98 {
            let x = i as f32 / 97.0;
            v.extend_from_slice(&[x, x, x]);
        }
        v.extend_from_slice(&[1000.0, 1000.0, 1000.0, -1000.0, -1000.0, -1000.0]);
        let t = Bounds::trimmed(&v, 0.9).unwrap();
        assert!(t.max.x <= 1.0 && t.min.x >= 0.0, "{t:?}");
        assert_eq!(Bounds::trimmed(&v, 1.0).unwrap().max.x, 1000.0);
        assert!(Bounds::trimmed(&[], 0.9).is_none());
    }

    #[test]
    fn focus_leaves_out_backdrops() {
        let cube = |c: f32, r: f32| -> Vec<f32> {
            let mut v = Vec::new();
            for x in [-r, r] {
                for y in [-r, r] {
                    for z in [-r, r] {
                        v.extend_from_slice(&[c + x, y, z]);
                    }
                }
            }
            v
        };
        let stage = cube(0.0, 10.0);
        let platform = cube(20.0, 2.0);
        let sky = cube(0.0, 1000.0);
        // the sky has more vertices than the rest, but it is one mesh of three
        let big_sky: Vec<f32> = sky.iter().cycle().take(sky.len() * 10).copied().collect();
        let f = Bounds::focus([&stage[..], &platform[..], &big_sky[..]]).unwrap();
        assert!(f.max.x <= 22.0 && f.min.x >= -10.0, "{f:?}");
        // one mesh: itself
        let f = Bounds::focus([&sky[..]]).unwrap();
        assert_eq!(f.max.x, 1000.0);
        assert!(Bounds::focus(std::iter::empty::<&[f32]>()).is_none());
    }

    #[test]
    fn framed_box_is_on_screen() {
        let focus = Bounds {
            min: Vec3::new(-100.0, -20.0, -10.0),
            max: Vec3::new(100.0, 60.0, 10.0),
        };
        let scene = focus.union(Bounds {
            min: Vec3::splat(-2000.0),
            max: Vec3::splat(2000.0),
        });
        for aspect in [16.0 / 9.0, 0.5] {
            let c = Camera::framing(&focus, &scene, aspect);
            let vp = c.view_projection(aspect);
            for x in [focus.min.x, focus.max.x] {
                for y in [focus.min.y, focus.max.y] {
                    for z in [focus.min.z, focus.max.z] {
                        let p = vp.project_point3(Vec3::new(x, y, z));
                        assert!(p.x.abs() <= 1.0 && p.y.abs() <= 1.0, "{p} at {aspect}");
                        assert!(p.z > -1.0 && p.z < 1.0);
                    }
                }
            }
            // and it isn't tiny: the box spans most of one direction
            let l = vp.project_point3(Vec3::new(focus.min.x, 0.0, 0.0));
            let r = vp.project_point3(Vec3::new(focus.max.x, 0.0, 0.0));
            assert!(r.x - l.x > 1.0, "{l} {r}");
        }
    }

    #[test]
    fn orbit_and_zoom_keep_the_target() {
        let b = Bounds {
            min: Vec3::splat(-1.0),
            max: Vec3::splat(1.0),
        };
        let mut c = Camera::framing(&b, &b, 1.0);
        let d = c.distance;
        c.orbit(0.5, 10.0);
        assert!(c.pitch <= 1.5);
        c.zoom(0.5);
        assert!((c.eye() - c.target).length() - d * 0.5 < 1e-3);
        c.zoom(f32::NAN);
        c.zoom(-1.0);
        assert!(c.distance > 0.0);
    }

    #[test]
    fn follow_boxes_the_fighters_and_averages_frames() {
        assert_eq!(follow([&[][..]]), None);
        let one = follow([&[[0.0, 0.0], [100.0, 20.0]][..]]).unwrap();
        assert!(one.min.x <= -12.0 && one.max.x >= 112.0);
        assert!(one.min.y <= -8.0 && one.max.y >= 38.0);
        // close together: the minimum size, centred on them
        let near = follow([&[[10.0, 0.0], [12.0, 0.0]][..]]).unwrap();
        assert!((near.size().x - FOLLOW_MIN.x).abs() < 1e-4);
        assert!((near.center().x - 11.0).abs() < 1e-4);
        // two frames: the average of their boxes
        let a = [[0.0, 0.0]];
        let b = [[40.0, 0.0]];
        let avg = follow([&a[..], &b[..]]).unwrap();
        assert!((avg.center().x - 20.0).abs() < 1e-4);
    }

    #[test]
    fn looking_reproduces_eye_and_target() {
        let scene = Bounds {
            min: Vec3::splat(-500.0),
            max: Vec3::splat(500.0),
        };
        let eye = Vec3::new(30.0, 60.0, 250.0);
        let target = Vec3::new(10.0, 20.0, 0.0);
        let c = Camera::looking(eye, target, 0.5, &scene);
        assert!((c.eye() - eye).length() < 1e-3, "{:?}", c.eye());
        assert_eq!(c.target, target);
        let odd = Camera::looking(Vec3::NAN, Vec3::ZERO, f32::NAN, &scene);
        assert!(odd.eye().is_finite() && odd.fov_y.is_finite());
    }
}
