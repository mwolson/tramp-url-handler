use std::collections::HashSet;
use std::env;
use std::process::{Command, ExitCode};

use clap::Parser;
use tramp_url_handler::{
    build_elisp, build_emacsclient_command, find_emacsclient, install_os_handler, parse_tramp_url,
    read_ssh_config_aliases,
};

#[derive(Parser)]
#[command(
    name = "tramp-open",
    version,
    about = "Open a tramp:// URL in Emacs (Client)."
)]
struct Cli {
    /// tramp:// URL to open
    #[arg(required_unless_present = "install_handler")]
    url: Option<String>,

    /// Print the resolved Emacs TRAMP path and exit
    #[arg(long)]
    print_tramp: bool,

    /// Print the generated Emacs Lisp dispatch form and exit
    #[arg(long)]
    print_elisp: bool,

    /// Print the emacsclient command without executing it
    #[arg(long)]
    dry_run: bool,

    /// Register the OS-level tramp:// URL scheme handler
    #[arg(long)]
    install_handler: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    if cli.install_handler {
        return match install_os_handler() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("tramp-open: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let raw_url = cli.url.as_deref().unwrap_or_default();
    let resolve_aliases = env::var("TRAMP_OPEN_RESOLVE_SSH_ALIAS")
        .map(|v| v != "0")
        .unwrap_or(true);
    let aliases: HashSet<String> = if resolve_aliases {
        read_ssh_config_aliases(None)
    } else {
        HashSet::new()
    };
    let method_override = env::var("TRAMP_OPEN_METHOD").ok().filter(|s| !s.is_empty());
    let dispatch_fn = env::var("TRAMP_OPEN_DISPATCH_FN")
        .ok()
        .filter(|s| !s.is_empty());

    let target = match parse_tramp_url(raw_url, Some(&aliases), method_override.as_deref()) {
        Ok(t) => t,
        Err(err) => {
            eprintln!("tramp-open: {err}");
            return ExitCode::from(2);
        }
    };

    let elisp = match build_elisp(&target, dispatch_fn.as_deref()) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("tramp-open: {err}");
            return ExitCode::from(2);
        }
    };

    if cli.print_tramp {
        println!("{}", target.tramp_path());
        return ExitCode::SUCCESS;
    }

    if cli.print_elisp {
        println!("{elisp}");
        return ExitCode::SUCCESS;
    }

    let emacsclient = match find_emacsclient() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("tramp-open: {err}");
            return ExitCode::from(127);
        }
    };

    let cmd = match build_emacsclient_command(&target, &emacsclient, dispatch_fn.as_deref()) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("tramp-open: {err}");
            return ExitCode::from(2);
        }
    };

    if cli.dry_run {
        println!("{}", cmd.join(" "));
        return ExitCode::SUCCESS;
    }

    match Command::new(&cmd[0]).args(&cmd[1..]).status() {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(err) => {
            eprintln!("tramp-open: failed to run {}: {err}", cmd[0]);
            ExitCode::from(127)
        }
    }
}
