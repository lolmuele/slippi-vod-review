//! Dev tool: print a fighter data file's action table (`SBM_FighterData` +0x0C, as HSDLib
//! describes it): per entry its index, animation symbol, animation offset and size in the
//! fighter's `PlXxAJ.dat`, and flags.
//!
//! `SVR_MELEE_ISO=<image.iso> cargo run -p svr-render3d --example dump_actions -- [PlFx.dat]`

use std::process::ExitCode;
use svr_render3d::fighter::FighterData;
use svr_render3d::iso::GameFiles;

fn main() -> ExitCode {
    let name = std::env::args().nth(1).unwrap_or_else(|| "PlFx.dat".into());
    let Some(mut files) = GameFiles::from_env() else {
        eprintln!("set SVR_MELEE_ISO to your Melee NTSC 1.02 disc image");
        return ExitCode::FAILURE;
    };
    let data = match FighterData::load(&mut files, &name) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let a = &data.archive;
    let Ok(Some(table)) = a.ptr(data.root() + 0x0c) else {
        eprintln!("no action table");
        return ExitCode::FAILURE;
    };
    let n = a.extent(table) / 0x18;
    println!("{name}: {} action table entries", n);
    for i in 0..n as u32 {
        let e = table + i * 0x18;
        let sym = match a.ptr(e) {
            Ok(Some(s)) => a.string(s),
            _ => String::new(),
        };
        let off = a.u32(e + 4).unwrap_or(0);
        let size = a.u32(e + 8).unwrap_or(0);
        let flags = a.u32(e + 0x10).unwrap_or(0);
        println!("{i:4} {i:#05x} off {off:#08x} size {size:#07x} flags {flags:#010x} {sym}");
    }
    ExitCode::SUCCESS
}
