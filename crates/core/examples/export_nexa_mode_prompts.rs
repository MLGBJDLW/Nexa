//! Export the exact bundled controller instructions without opening the
//! user's database, loading preferences or contacting a model provider.
#[path = "../src/nexa_mode.rs"]
mod nexa_mode;

use std::io::Write;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("Pass an output directory")?,
    );
    std::fs::create_dir_all(&out)?;
    let profiles = [
        (
            "live-desktop.md",
            nexa_mode::live(false, true, "") + nexa_mode::OPEN_ACTIONS,
        ),
        ("live-single-action.md", nexa_mode::live(false, false, "")),
        ("live-shared-tab.md", nexa_mode::live(true, false, "")),
        (
            "text-bar.md",
            nexa_mode::TEXT.to_owned() + nexa_mode::OPEN_ACTIONS,
        ),
    ];
    if profiles.iter().any(|(name, _)| out.join(name).exists()) {
        return Err("Choose a directory without earlier prompt exports".into());
    }
    for (name, prompt) in profiles {
        let mut file = std::fs::File::create_new(out.join(name))?;
        file.write_all(prompt.as_bytes())?;
        println!("{name} ({} bytes)", prompt.len());
    }
    Ok(())
}
