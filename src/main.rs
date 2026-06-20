mod cleaner;
mod model;
mod scan;
mod tui;
mod util;

use clap::Parser;
use humansize::{format_size, BINARY};

use model::Batch;
use tui::ScanMode;

#[derive(Parser, Debug)]
#[command(
    name = "mac-cleaner",
    about = "Interactive disk-cleanup scanner for macOS"
)]
struct Cli {
    /// Print what would be cleaned without deleting/trashing anything.
    #[arg(long)]
    dry_run: bool,

    /// Print results as plain text instead of launching the interactive TUI (used during development).
    #[arg(long)]
    plain: bool,

    /// Standalone mode: only scan ~/Downloads for duplicate files, skipping every other category.
    #[arg(long)]
    downloads_duplicates: bool,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let home =
        dirs::home_dir().ok_or_else(|| anyhow::anyhow!("could not determine home directory"))?;
    let mode = if cli.downloads_duplicates {
        ScanMode::DownloadsDuplicatesOnly
    } else {
        ScanMode::Full
    };

    if cli.plain {
        let mut batches: Vec<Batch> = match mode {
            ScanMode::Full => {
                let mut batches: Vec<Batch> = Vec::new();
                batches.extend(scan::scan_cache_logs(&home));
                batches.extend(scan::scan_dev_clutter(&home));

                let claimed: std::collections::HashSet<std::path::PathBuf> = batches
                    .iter()
                    .flat_map(|b| b.items.iter().map(|c| c.path.clone()))
                    .collect();
                batches.extend(scan::scan_large_files(&home, &claimed));
                batches.extend(scan::scan_duplicates(&home));
                batches
            }
            ScanMode::DownloadsDuplicatesOnly => scan::scan_downloads_duplicates(&home),
        };

        batches.sort_by_key(|b| std::cmp::Reverse(b.total_size()));

        if batches.is_empty() {
            let msg = match mode {
                ScanMode::DownloadsDuplicatesOnly => "No duplicate files found in ~/Downloads.",
                ScanMode::Full => {
                    "No cleanup candidates found — your home directory is already clean!"
                }
            };
            println!("{msg}");
            return Ok(());
        }

        let total: u64 = batches.iter().map(|b| b.total_size()).sum();
        println!(
            "Found {} cleanup candidates, {} total\n",
            batches.len(),
            format_size(total, BINARY)
        );
        for b in &batches {
            print!("  {:>10}  {}", format_size(b.total_size(), BINARY), b.label);
            if let Some(note) = &b.note {
                print!("  [{note}]");
            }
            println!();
        }
        return Ok(());
    }

    tui::run(&home, cli.dry_run, mode)
}
