//! Dev tool: load a stage file from the disc and print what the readers find in it (counts only).
//!
//! `SVR_MELEE_ISO=<image.iso> cargo run -p svr-render3d --example dump_dat -- [GrIz.dat]`

use std::process::ExitCode;
use svr_render3d::gx::dlist::decode_pobj;
use svr_render3d::iso::GameFiles;
use svr_render3d::stage::StageFile;

fn main() -> ExitCode {
    let name = std::env::args().nth(1).unwrap_or_else(|| "GrIz.dat".into());
    let Some(mut files) = GameFiles::from_env() else {
        eprintln!("set SVR_MELEE_ISO to your Melee NTSC 1.02 disc image");
        return ExitCode::FAILURE;
    };
    let mut run = || -> Result<(), Box<dyn std::error::Error>> {
        let bytes = files.read(&name)?;
        let stage = StageFile::parse(&bytes)?;
        let a = &stage.archive;
        println!(
            "{name}: {} bytes, data {}, scale {}",
            bytes.len(),
            a.len(),
            stage.scale
        );
        for (n, o) in &a.publics {
            println!("  public {n} @ {o:#x}");
        }
        for p in &stage.parts {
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
        }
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
