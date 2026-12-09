//! Dev tool: load a stage file from the disc and print what the readers find in it (counts only).
//!
//! `SVR_MELEE_ISO=<image.iso> cargo run -p svr-render3d --example dump_dat -- [GrIz.dat]`

use std::process::ExitCode;
use svr_render3d::gx::dlist::decode_pobj;
use svr_render3d::iso::GameFiles;
use svr_render3d::stage::StageFile;

fn main() -> ExitCode {
    let name = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("--"))
        .unwrap_or_else(|| "GrIz.dat".into());
    let materials = std::env::args().any(|a| a == "--materials");
    let joints = std::env::args().any(|a| a == "--joints");
    let Some(mut files) = GameFiles::from_env() else {
        eprintln!("set SVR_MELEE_ISO to your Melee NTSC 1.02 disc image");
        return ExitCode::FAILURE;
    };
    let mut run = || -> Result<(), Box<dyn std::error::Error>> {
        let stage = StageFile::load(&mut files, &name)?;
        let a = &stage.archive;
        println!("{name}: data block {} bytes, scale {}", a.len(), stage.scale);
        for (n, o) in &a.publics {
            println!("  public {n} @ {o:#x}");
        }
        for p in &stage.parts {
            if joints {
                for j in &p.tree.joints {
                    let tracks: Vec<u8> = p
                        .anims
                        .first()
                        .and_then(|s| s.get(j.index))
                        .and_then(Option::as_ref)
                        .map(|a| a.tracks.iter().map(|t| t.kind).collect())
                        .unwrap_or_default();
                    println!(
                        "    part {} joint {:>3} parent {:?} flags {:#x} trans {:?} dobjs {} spline {:?} tracks {tracks:?}",
                        p.index,
                        j.index,
                        j.parent,
                        j.flags,
                        j.trans,
                        j.dobjs.len(),
                        j.spline
                            .as_ref()
                            .map(|s| (s.kind, s.n, s.tension, s.total, s.seg.len()))
                    );
                }
            }
            let (mut pobjs, mut tris, mut verts, mut errs, mut env, mut tex) = (0, 0, 0, 0, 0, 0);
            for d in &p.tree.dobjs {
                tex += d.mobj.as_ref().map_or(0, |m| m.tobjs.len());
                for po in &d.pobjs {
                    pobjs += 1;
                    if !po.envelopes.is_empty() {
                        env += 1;
                    }
                    match decode_pobj(a, po) {
                        Ok(m) => {
                            verts += m.vertex_count();
                            tris += m.indices.len() / 3;
                        }
                        Err(e) => {
                            errs += 1;
                            eprintln!("    part {} pobj error: {e}", p.index);
                        }
                    }
                }
            }
            println!(
                "  part {:>2}: {:>4} joints, {:>4} dobjs, {:>4} pobjs ({env} skinned), {tex} textures, {verts} vertices, {tris} triangles, {errs} errors",
                p.index,
                p.tree.joints.len(),
                p.tree.dobjs.len(),
                pobjs
            );
            if materials {
                for d in &p.tree.dobjs {
                    let j = &p.tree.joints[d.joint];
                    let Some(m) = &d.mobj else { continue };
                    println!(
                        "      dobj {:>3} joint {:>3} jflags {:#010x} rm {:#010x} dif {:?} amb {:?} a {} pe {:?}",
                        d.index, d.joint, j.flags, m.render_mode, m.diffuse, m.ambient, m.alpha, m.pe
                    );
                    for t in &m.tobjs {
                        println!(
                            "          tobj id {} src {} flags {:#010x} fmt {} {}x{} wrap {} {} blend {} tev {:?}",
                            t.id,
                            t.src,
                            t.flags,
                            t.image.format,
                            t.image.width,
                            t.image.height,
                            t.wrap_s,
                            t.wrap_t,
                            t.blending,
                            t.tev
                        );
                    }
                }
            }
            let ends = |s: &Vec<Option<svr_render3d::hsd::aobj::AObj>>| {
                let n = s.iter().flatten().count();
                let end = s.iter().flatten().map(|a| a.end).fold(0.0f32, f32::max);
                let lp = s.iter().flatten().filter(|a| a.looping()).count();
                format!("{n} aobjs end {end} loop {lp}")
            };
            for (k, set) in p.anims.iter().enumerate() {
                println!("           anim set {k}: {}", ends(set));
            }
            for (k, set) in p.mat_anims.iter().enumerate() {
                let n: usize = set.iter().map(Vec::len).sum();
                let t: usize = set.iter().flatten().map(|m| m.tex.len()).sum();
                let end = set
                    .iter()
                    .flatten()
                    .flat_map(|m| m.aobj.iter().chain(m.tex.iter().flat_map(|t| t.aobj.iter())))
                    .map(|a| a.end)
                    .fold(0.0f32, f32::max);
                println!("           mat anim set {k}: {n} matanims, {t} texanims, end {end}");
            }
            for l in &p.lights {
                println!(
                    "           light {:?} flags {:#x} color {:?} pos {:?}",
                    l.kind, l.flags, l.color, l.position
                );
            }
            if let Some(f) = &p.fog {
                println!("           fog {f:?}");
            }
        }
        for pt in &stage.points {
            println!("  point {:>4} at {:?}", pt.kind, pt.pos);
        }
        println!(
            "  camera {:?}\n  blast {:?}",
            stage.camera_limits(),
            stage.blast_zones()
        );
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
