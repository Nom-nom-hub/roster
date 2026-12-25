use std::path::PathBuf;

/// Local Roster service entry point.
///
/// Usage: roster-service --folder <company folder>
/// or set ROSTER_COMPANY_FOLDER. It binds only to 127.0.0.1 on a port it picks,
/// writes service.json in the company folder and requires that file's token.
fn main() {
    let mut folder: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--folder" {
            folder = args.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--folder=") {
            folder = Some(PathBuf::from(rest));
        }
    }
    let folder = folder
        .or_else(|| std::env::var("ROSTER_COMPANY_FOLDER").ok().map(PathBuf::from))
        .unwrap_or_else(|| {
            eprintln!("roster-service: give --folder <company folder>");
            std::process::exit(2);
        });
    if let Err(error) = roster_service::run(folder) {
        eprintln!("roster-service: {error}");
        std::process::exit(1);
    }
}
