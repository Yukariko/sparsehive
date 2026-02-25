mod cli;
mod error;
mod git;
mod metadata;
mod session;
mod sparse;
mod symlink;
mod sync_cmd;
mod tui;

use cli::Cli;
use error::SparsehiveError;

fn main() {
    let cli = Cli::parse_args();
    if let Err(e) = cli.run() {
        let spe = SparsehiveError::from(e);
        eprintln!("오류: {spe}");
        std::process::exit(spe.exit_code());
    }
}
