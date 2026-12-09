//! Joint matrices for a pose. For now the bind pose: each joint's own scale, rotation and
//! translation as the file has them, concatenated down the tree.
//!
//! Plain `f32` maths (glam), not the GameCube's bit-exact float behaviour (see the decision log).

use crate::anim::{Srt, rest_pose};
use crate::hsd::scene::{JObj, JointTree};
use glam::{Mat4, Vec3, Vec4};

/// A joint's local matrix: translate * rotZ * rotY * rotX * scale (HSD's Euler order).
pub fn local_matrix(j: &JObj) -> Mat4 {
    srt_matrix(&Srt {
        scale: j.scale,
        rot: j.rot,
        trans: j.trans,
    })
}

/// [`local_matrix`] for animated values.
pub fn srt_matrix(s: &Srt) -> Mat4 {
    let [rx, ry, rz] = s.rot;
    Mat4::from_translation(Vec3::from(s.trans))
        * Mat4::from_rotation_z(rz)
        * Mat4::from_rotation_y(ry)
        * Mat4::from_rotation_x(rx)
        * Mat4::from_scale(Vec3::from(s.scale))
}

/// HSD's 3x4 row-major `Mtx` (translation in column 3) as a 4x4.
pub fn mtx34(m: &[f32; 12]) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(m[0], m[4], m[8], 0.0),
        Vec4::new(m[1], m[5], m[9], 0.0),
        Vec4::new(m[2], m[6], m[10], 0.0),
        Vec4::new(m[3], m[7], m[11], 1.0),
    )
}

/// Every joint's world matrix in the bind pose, the tree placed by `root` (the stage's scale, a
/// fighter's position). A copy drawn through an instance joint sits where the instance is: the
/// instance's matrix times the inverse of the instanced root's, times the copied joint's.
///
/// Not yet: HSD's parent-scale compensation for non-"classical" scale (joints under a
/// non-uniformly scaled parent can come out sheared), billboards (they need the view).
pub fn bind_pose(tree: &JointTree, root: Mat4) -> Vec<Mat4> {
    pose(tree, &rest_pose(tree), root)
}

/// Every joint's world matrix for the joint values `srt` (one per joint, e.g. from
/// [`crate::anim::FigaTree::pose`]; joints past its end keep their rest values).
pub fn pose(tree: &JointTree, srt: &[Srt], root: Mat4) -> Vec<Mat4> {
    let mut world: Vec<Mat4> = Vec::with_capacity(tree.joints.len());
    for (i, j) in tree.joints.iter().enumerate() {
        // (indices that don't point back in the list are a damaged tree: such a joint is left at
        // the root instead of panicking)
        let earlier = |k: usize| if k < i { world.get(k).copied() } else { None };
        let m = match j.instance {
            Some(inst) => match (earlier(inst.joint), earlier(inst.template), earlier(inst.source)) {
                (Some(at), Some(tmpl), Some(src)) => at * tmpl.inverse() * src,
                _ => root,
            },
            None => {
                let local = srt.get(i).map_or_else(|| local_matrix(j), srt_matrix);
                j.parent.and_then(earlier).unwrap_or(root) * local
            }
        };
        world.push(m);
    }
    world
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::scene::Instance;

    fn joint(index: usize, parent: Option<usize>, trans: [f32; 3]) -> JObj {
        JObj {
            offset: index as u32 * 0x40,
            index,
            parent,
            flags: 0,
            rot: [0.0; 3],
            scale: [1.0; 3],
            trans,
            inv_bind: None,
            children: Vec::new(),
            dobjs: Vec::new(),
            spline: None,
            instance: None,
        }
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-5
    }

    #[test]
    fn local_matrix_is_scale_then_x_y_z_then_translate() {
        let mut j = joint(0, None, [1.0, 2.0, 3.0]);
        j.scale = [2.0, 2.0, 2.0];
        j.rot = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
        // (1,0,0) scaled to (2,0,0), turned a quarter about z to (0,2,0), moved
        let p = local_matrix(&j).transform_point3(Vec3::X);
        assert!(close(p, Vec3::new(1.0, 4.0, 3.0)), "{p}");
        // x first, then y: (0,1,0) about x by 90 -> (0,0,1), about y by 90 -> (1,0,0)
        let mut j = joint(0, None, [0.0; 3]);
        j.rot = [std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2, 0.0];
        let p = local_matrix(&j).transform_point3(Vec3::Y);
        assert!(close(p, Vec3::X), "{p}");
    }

    #[test]
    fn hsd_mtx_rows() {
        let m = mtx34(&[1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 6.0, 0.0, 0.0, 1.0, 7.0]);
        assert_eq!(m.transform_point3(Vec3::ZERO), Vec3::new(5.0, 6.0, 7.0));
    }

    #[test]
    fn concatenates_down_the_tree_and_places_copies() {
        let mut joints = vec![
            joint(0, None, [10.0, 0.0, 0.0]),
            joint(1, Some(0), [0.0, 1.0, 0.0]), // the instanced subtree's root
            joint(2, Some(1), [0.0, 0.0, 1.0]),
            joint(3, Some(0), [0.0, 5.0, 0.0]), // the instance joint
        ];
        let inst = Instance {
            joint: 3,
            template: 1,
            source: 1,
        };
        let mut c1 = joint(4, Some(3), [0.0; 3]);
        c1.instance = Some(inst);
        let mut c2 = joint(5, Some(4), [0.0; 3]);
        c2.instance = Some(Instance { source: 2, ..inst });
        joints.push(c1);
        joints.push(c2);
        let tree = JointTree {
            joints,
            dobjs: Vec::new(),
        };
        let w = bind_pose(&tree, Mat4::from_scale(Vec3::splat(2.0)));
        let at = |i: usize| w[i].transform_point3(Vec3::ZERO);
        assert!(close(at(2), Vec3::new(20.0, 2.0, 2.0)));
        assert!(close(at(4), at(3)));
        assert!(close(at(5), at(3) + Vec3::new(0.0, 0.0, 2.0)));
    }

    #[test]
    fn bad_indices_dont_panic() {
        let mut j = joint(0, Some(7), [1.0, 0.0, 0.0]);
        j.instance = None;
        let mut c = joint(1, Some(0), [0.0; 3]);
        c.instance = Some(Instance {
            joint: 9,
            template: 1,
            source: 0,
        });
        let tree = JointTree {
            joints: vec![j, c],
            dobjs: Vec::new(),
        };
        assert_eq!(bind_pose(&tree, Mat4::IDENTITY).len(), 2);
    }
}
