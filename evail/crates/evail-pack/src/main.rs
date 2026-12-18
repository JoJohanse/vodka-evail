//! Evail: links the trainer (built into this program, as into Z-ROX.exe) the way the Z-ROX
//! injector does, but ahead of time, and writes what larp needs to load it into the game itself
//! before the game's first instruction runs: `evail.bin`.
//!
//! The section the trainer lives in must sit where it was linked for (its jumps to and from the
//! game are 32-bit and its link block names game addresses), and which address is free is only
//! known in the running larp. So the trainer is linked for several places after the image, and
//! larp takes the first one free.
//!
//! `evail-pack <game_scarlett_master.exe> <out evail.bin>`
//!
//! The file, little-endian: `EVAILPK1`, a u32 count, then for each place: u32 section RVA, u32
//! size of image, u32 timestamp, u64 preferred image base, u32 hook RVA, u32 hook length, the
//! hook's bytes before and after, u32 count of 64-bit pointers in the section (their RVAs, u32
//! each, rebased by larp when the game is not at its preferred base), u32 section length and the
//! section.

use zrox_layout::game::SUPPORTED;
use zrox_patch::pe::Pe;

const SECTION: &str = ".zrox";
/// Places after the image (64 KiB boundaries) the trainer is linked for, in the order larp tries
/// them: right after it, then further out (all well within a 32-bit jump of the game's code).
const AFTER_IMAGE: [u32; 5] = [0, 0x0100_0000, 0x0400_0000, 0x1000_0000, 0x3000_0000];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: evail-pack <game_scarlett_master.exe> <out evail.bin>");
        std::process::exit(2);
    }
    match run(&args[1], &args[2]) {
        Ok(msg) => println!("{msg}"),
        Err(e) => {
            eprintln!("evail-pack: {e}");
            std::process::exit(1);
        }
    }
}

/// The game file: `game` itself, or the game_scarlett_master.exe in it when `game` is a folder
/// (2026-12-18, GitHub issue #3: the game's folder gave only "Access is denied").
fn game_file(game: &std::path::Path) -> Result<std::path::PathBuf, String> {
    const NAME: &str = "game_scarlett_master.exe";
    if !game.is_dir() {
        return Ok(game.to_path_buf());
    }
    let file = game.join(NAME);
    if file.is_file() {
        return Ok(file);
    }
    Err(format!("{} is a folder without {NAME} in it: give the {NAME} from your own game dump (build 1.0.2.1), or the folder it is in", game.display()))
}

fn run(game: &str, out: &str) -> Result<String, String> {
    let dll = zrox_patch::easy::default_mod().ok_or("this evail-pack carries no trainer (build the trainer first)")?;
    let config = zrox_patch::config_text(&zrox_patch::easy::default_config()?).map_err(|e| e.0)?;
    let game = game_file(std::path::Path::new(game))?;
    let exe = std::fs::read(&game).map_err(|e| format!("cannot read {}: {e}", game.display()))?;
    let pe = Pe::parse(&exe).map_err(|e| e.0)?;
    let end = pe.size_of_image.next_multiple_of(0x1_0000);
    let mut file = b"EVAILPK1".to_vec();
    file.extend_from_slice(&(AFTER_IMAGE.len() as u32).to_le_bytes());
    let mut sizes = Vec::new();
    for gap in AFTER_IMAGE {
        let inputs = [zrox_patch::ModInput { name: "evail".into(), dll, config: config.clone() }];
        let (linked, report) = zrox_patch::patch_mods_at(&exe, &inputs, &SUPPORTED, Some(end + gap)).map_err(|e| e.0)?;
        let out_pe = Pe::parse(&linked).map_err(|e| e.0)?;
        let sec = out_pe.sections.iter().find(|s| s.name() == SECTION).ok_or("the linked file has no .zrox section")?;
        if sec.virtual_address != end + gap {
            return Err(format!("linked at {:#x}, not at {:#x}", sec.virtual_address, end + gap));
        }
        let raw = linked
            .get(sec.raw_offset as usize..(sec.raw_offset + sec.raw_size) as usize)
            .ok_or("the .zrox section runs past the file")?;
        let mut section = raw.to_vec();
        section.resize(sec.virtual_size.max(sec.raw_size) as usize, 0);
        let hook_len = report.trampoline.map_or(5, |t| (t.relocated as usize).max(5));
        let hook_old = pe.bytes(&exe, report.hook_site, hook_len).map_err(|e| e.0)?.to_vec();
        let hook_new = out_pe.bytes(&linked, report.hook_site, hook_len).map_err(|e| e.0)?.to_vec();
        let put = |file: &mut Vec<u8>, v: u32| file.extend_from_slice(&v.to_le_bytes());
        put(&mut file, sec.virtual_address);
        put(&mut file, pe.size_of_image);
        put(&mut file, pe.timestamp);
        file.extend_from_slice(&pe.image_base.to_le_bytes());
        put(&mut file, report.hook_site);
        put(&mut file, hook_len as u32);
        file.extend_from_slice(&hook_old);
        file.extend_from_slice(&hook_new);
        put(&mut file, report.new_relocs.len() as u32);
        for &r in &report.new_relocs {
            put(&mut file, r);
        }
        put(&mut file, section.len() as u32);
        file.extend_from_slice(&section);
        sizes.push(format!("{:#x} ({} KiB)", sec.virtual_address, section.len() / 1024));
    }
    std::fs::write(out, &file).map_err(|e| format!("cannot write {out}: {e}"))?;
    Ok(format!("wrote {out}: {} bytes, the trainer linked at {}", file.len(), sizes.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::game_file;

    #[test]
    fn a_folder_means_the_game_file_in_it() {
        let dir = std::env::temp_dir().join(format!("evail-pack-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(game_file(&dir).unwrap_err().contains("without game_scarlett_master.exe"));
        let exe = dir.join("game_scarlett_master.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        assert_eq!(game_file(&dir).unwrap(), exe);
        assert_eq!(game_file(&exe).unwrap(), exe, "a file stays itself");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}