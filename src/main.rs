mod cli;
mod git;
mod metadata;
mod session;
mod sparse;
mod sync_cmd;

use anyhow::Result;
use cli::Cli;

fn main() -> Result<()> {
    let cli = Cli::parse_args();
    cli.run()
}
