mod backup;
mod gui;
mod hidpp;
mod hidraw;
mod mouse;
mod profile;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use mouse::{SWITCH_MECHANICAL, SWITCH_OPTICAL};
use profile::{hz_to_index, patch_onboard_sector};

#[derive(Parser)]
#[command(name = "gpx2-ctl", about = "Superlight 2-rust onboard DPI + poll rate")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    Status,
    Gui,
    Dump {
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    Set {
        #[arg(long)]
        dpi: Option<u16>,
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(["125", "250", "500", "1000", "2000", "4000", "8000"]))]
        rate: Option<String>,
        #[arg(long, value_parser = clap::builder::PossibleValuesParser::new([SWITCH_OPTICAL, SWITCH_MECHANICAL]))]
        switch: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    Profile {
        mode: ProfileMode,
    },
    /// Copy the live onboard profile to this PC.
    Backup,
    /// Write the last Save-on-this-PC backup back to the mouse.
    Restore,
}

#[derive(Clone, clap::ValueEnum)]
enum ProfileMode {
    Host,
    Onboard,
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.cmd.unwrap_or(Cmd::Gui) {
        Cmd::Status => cmd_status(),
        Cmd::Dump { out } => cmd_dump(out),
        Cmd::Set {
            dpi,
            rate,
            switch,
            dry_run,
        } => cmd_set(dpi, rate, switch, dry_run),
        Cmd::Profile { mode } => cmd_profile(mode),
        Cmd::Backup => cmd_backup(),
        Cmd::Restore => cmd_restore(),
        Cmd::Gui => gui::run().map_err(|e| anyhow::anyhow!("{e}")),
    };
    if let Err(err) = result {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

fn cmd_status() -> Result<()> {
    let info = mouse::snapshot()?;
    let batt = info
        .battery
        .as_ref()
        .map(|b| format!("{}%", b.percent))
        .unwrap_or_else(|| "?".into());
    println!("device:     {}  {}  {}", info.name, info.wpid, info.serial);
    println!("battery:    {batt}");
    println!("dpi:        {} x {}  lod={}", info.dpi, info.dpi_y, info.lod);
    println!(
        "poll:       {} Hz  (onboard byte0={})",
        info.rate_hz.map(|h| h.to_string()).unwrap_or_else(|| "?".into()),
        info.rate_index
    );
    if let Some(sw) = info.switches {
        println!(
            "switches:   LIGHTFORCE  {}  (0x8090 {:02x} {:02x})",
            sw.label, sw.status0, sw.status1
        );
    }
    println!("mode:       {}  format={}", info.mode, info.profile_fmt);
    Ok(())
}

fn cmd_dump(out: Option<PathBuf>) -> Result<()> {
    let info = mouse::snapshot()?;
    println!(
        "sector {}  poll={} Hz  dpi={}",
        info.sector_id,
        info.rate_hz.unwrap_or(0),
        info.dpi
    );
    for (i, slot) in info.slots.iter().enumerate() {
        let mark = if i == info.default_slot as usize {
            "  <- active"
        } else {
            ""
        };
        println!("  slot {}  {} x {}  lod={}{mark}", i + 1, slot.x, slot.y, slot.lod);
    }
    println!();
    println!("{}", hexdump(&info.sector));
    if let Some(path) = out {
        std::fs::write(&path, &info.sector)?;
        println!("\nwrote {}", path.display());
    }
    Ok(())
}

fn cmd_set(dpi: Option<u16>, rate: Option<String>, switch: Option<String>, dry_run: bool) -> Result<()> {
    let rate_hz = rate.as_deref().map(|s| s.parse::<u16>()).transpose()?;
    if dry_run {
        let info = mouse::snapshot()?;
        let rate_index = rate_hz.and_then(hz_to_index);
        let patched = patch_onboard_sector(&info.sector, dpi, rate_index)?;
        println!("dry-run CRC {:02x}{:02x}", patched[patched.len() - 2], patched[patched.len() - 1]);
        println!("{}", hexdump(&patched[..32.min(patched.len())]));
        return Ok(());
    }
    let after = mouse::apply_onboard(dpi, rate_hz, switch.as_deref())?;
    let extra = after
        .switches
        .as_ref()
        .map(|s| format!("  switches={}", s.label))
        .unwrap_or_default();
    println!(
        "applied  dpi={}  poll={} Hz  mode={}{extra}",
        after.dpi,
        after.rate_hz.unwrap_or(0),
        after.mode
    );
    Ok(())
}

fn cmd_profile(mode: ProfileMode) -> Result<()> {
    mouse::set_profile(matches!(mode, ProfileMode::Onboard))?;
    let name = match mode {
        ProfileMode::Host => "host",
        ProfileMode::Onboard => "onboard",
    };
    println!("device_mode: {name}");
    Ok(())
}

fn cmd_backup() -> Result<()> {
    let path = mouse::save_user_backup()?;
    println!("saved {}", path.display());
    Ok(())
}

fn cmd_restore() -> Result<()> {
    let after = mouse::restore_backup()?;
    println!(
        "restored  dpi={}  poll={} Hz  mode={}",
        after.dpi,
        after.rate_hz.unwrap_or(0),
        after.mode
    );
    Ok(())
}

fn hexdump(data: &[u8]) -> String {
    let mut lines = Vec::new();
    for (i, chunk) in data.chunks(16).enumerate() {
        let hext: String = chunk.iter().map(|b| format!("{b:02x} ")).collect();
        let ascii: String = chunk
            .iter()
            .map(|&b| if (32..127).contains(&b) { b as char } else { '.' })
            .collect();
        lines.push(format!("{:04x}  {hext:<48}  {ascii}", i * 16));
    }
    lines.join("\n")
}
