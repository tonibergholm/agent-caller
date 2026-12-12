mod bind;
mod config;
mod daemon;
mod demo;
mod hook_shim;
mod hook_token;
mod hooks_install;
mod identity;
mod local_socket;
mod pair;
mod paths;
mod push;
mod secrets;
mod service;
mod status;
mod tls;
mod writer_lock;

use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "acd", version, about = "agent-caller daemon")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create tokens, machine id and default config.
    Init {
        #[arg(long)]
        force: bool,
    },
    /// Run the daemon in the foreground.
    Run,
    /// Show sources, agents and open requests of the local daemon.
    Status {
        /// Share counts and source states without names, paths or prompts.
        #[arg(long)]
        redacted: bool,
    },
    /// Ask a harmless sample question in connected inboxes.
    Demo,
    /// Token management.
    Token {
        #[command(subcommand)]
        cmd: TokenCmd,
    },
    /// TLS key management.
    Tls {
        #[command(subcommand)]
        cmd: TlsCmd,
    },
    /// Print a pairing line for a client app.
    Pair {
        #[arg(long)]
        host: Option<String>,
    },
    /// Install or remove acd's Claude Code or Codex hooks.
    Hooks {
        #[command(subcommand)]
        cmd: HooksCmd,
    },
    /// Wake-up pushes for registered phones (off unless `[push]` is set).
    #[command(long_about = PUSH_HELP)]
    Push {
        #[command(subcommand)]
        cmd: PushCmd,
    },
    /// Install acd as a launchd agent or systemd user service.
    Service {
        #[command(subcommand)]
        cmd: ServiceCmd,
    },
}

/// `acd push --help`. The relay spec is
/// docs/superpowers/specs/2026-11-03-relay-push-design.md.
const PUSH_HELP: &str = "Wake-up pushes for registered phones.

Off by default. To turn it on, add to config.toml and restart acd:

  [push]
  relay = \"https://relay.example.net\"   # https only
  ca_file = \"/etc/ssl/certs/ca-certificates.crt\"   # optional

`relay` is the base URL of an acd-relay. `ca_file` is a PEM file; the relay's
certificate must chain to a certificate in it, so it can be a CA bundle or the
relay's own pinned certificate. Without it acd tries the usual system bundle
locations and turns push off if none exists. Any other key, a non-https URL
or an unusable CA file turns push off (see `acd status`).

When a request opens, acd sends each registered device one wake that carries
no request, agent or machine text. Devices register themselves over acd/1
(`push.register`); the registrations are handles kept in push.json (0600).";

#[derive(Subcommand)]
enum PushCmd {
    /// List the registered devices (read from push.json; never prints handles).
    List,
}

#[derive(Subcommand)]
enum ServiceCmd {
    Install {
        /// Print the service definition instead of installing it.
        #[arg(long)]
        print: bool,
        /// Replace a service file that acd did not write (a backup is kept).
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum HooksCmd {
    Install {
        target: hooks_install::Target,
        #[arg(long)]
        allow_tracked: bool,
        #[arg(long)]
        allow_unknown_git: bool,
    },
    Uninstall {
        target: hooks_install::Target,
    },
    /// Report the install records and any unresolved interrupted command.
    Status,
}

#[derive(Subcommand)]
enum TlsCmd {
    /// Replace the TLS key and certificate.
    Rotate,
}

#[derive(Subcommand)]
enum TokenCmd {
    /// Replace a token. Running daemons close sessions that used the old one.
    Rotate {
        which: TokenKind,
        #[arg(long)]
        allow_tracked: bool,
        #[arg(long)]
        allow_unknown_git: bool,
        #[arg(long)]
        force: bool,
        /// Hook token only: stop accepting the old token at once instead of
        /// retaining it. Use when it may have leaked. Claude sessions that
        /// still use it lose acd until restarted.
        #[arg(long)]
        revoke: bool,
    },
}

#[derive(clap::ValueEnum, Clone, Copy)]
enum TokenKind {
    Client,
    Hook,
}

/// Targets that log WebSocket frames, including `hello.token`, at debug and
/// trace level.
const FRAME_LOGGING_TARGETS: [&str; 3] = ["tungstenite", "tokio_tungstenite", "axum::extract::ws"];

/// Caps frame-logging targets at `info`, whatever `RUST_LOG` says, so tokens
/// never reach the logs (spec §7.1).
fn below_frame_logging(meta: &tracing::Metadata<'_>) -> bool {
    let target = meta.target();
    let frames = FRAME_LOGGING_TARGETS.iter().any(|p| {
        target
            .strip_prefix(p)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    });
    !frames || *meta.level() <= tracing::Level::INFO
}

fn main() {
    // The hook shim runs before logging starts, so it never writes log
    // lines to the agent's stderr.
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "hook") {
        std::process::exit(hook_shim::main(&args[2..]));
    }
    let cli = Cli::parse();
    // Keep tracing and the usual error chain out of shareable reports.
    if matches!(cli.cmd, Cmd::Status { redacted: true }) {
        if let Err(e) = real_main(cli) {
            eprintln!("acd: {}", status::safe_error(&e));
            std::process::exit(1);
        }
        return;
    }
    use tracing_subscriber::prelude::*;
    let env =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(env)
        .with(tracing_subscriber::filter::filter_fn(below_frame_logging))
        .init();
    if let Err(e) = real_main(cli) {
        eprintln!("acd: {e:#}");
        std::process::exit(1);
    }
}

fn real_main(cli: Cli) -> Result<()> {
    let dir = paths::config_dir()?;
    match cli.cmd {
        Cmd::Init { force } => init(&dir, force),
        Cmd::Demo => demo::run(&dir),
        Cmd::Token {
            cmd:
                TokenCmd::Rotate {
                    which,
                    allow_tracked,
                    allow_unknown_git,
                    force,
                    revoke,
                },
        } => {
            if !dir.is_dir() {
                bail!("{} not initialized; run `acd init`", dir.display());
            }
            // A hook revocation answers a leaked token: only the store it saves
            // is checked first. `hook_token::rotate` runs the full preflight
            // after the save, so a loose journal cannot keep the old token alive.
            if revoke && matches!(which, TokenKind::Hook) {
                preflight_hook_store(&dir)?;
            } else {
                preflight(&dir)?;
            }
            match which {
                TokenKind::Client => {
                    if revoke {
                        bail!("--revoke applies to the hook token only; a client rotation already drops the old token");
                    }
                    let token = secrets::new_token();
                    secrets::write_secret(&dir.join("client.token"), &token)?;
                    // Spec 4.8: registrations go with the token, also while no daemon runs.
                    push::forget_registrations(&dir)?;
                    println!("{token}");
                    Ok(())
                }
                TokenKind::Hook => {
                    let flags = hooks_install::Flags {
                        allow_tracked,
                        allow_unknown_git,
                    };
                    // Built lazily: a revocation saves the store before it reads the config.
                    let (store, report) = hook_token::rotate(
                        &dir,
                        || hooks_install::Ctx::from_env(&dir),
                        flags,
                        force,
                        revoke,
                        chrono::Utc::now().timestamp_millis(),
                    )?;
                    for path in &report.updated {
                        println!("Updated {}", path.display());
                    }
                    if !report.failed.is_empty() {
                        for (path, why) in &report.failed {
                            eprintln!("could not update {}: {why}", path.display());
                        }
                        if revoke {
                            bail!(
                                "the old hook token is revoked (a running daemon stops accepting it within about 2 s), but the Claude settings above were not updated: fix the file(s) and run `acd hooks install claude`"
                            );
                        }
                        bail!(
                            "hook token rotation incomplete: fix the file(s) and run `acd hooks install claude`"
                        );
                    }
                    if revoke {
                        println!(
                            "Hook token rotated to generation {} and the old token revoked; a running daemon stops accepting it within about 2 s. Running Claude sessions that use the old token lose acd until restarted.",
                            store.generation
                        );
                        return Ok(());
                    }
                    println!(
                        "Hook token rotated to generation {}. The previous token stays valid until every Claude session started before now has exited or used the new token, at most 30 days.",
                        store.generation
                    );
                    Ok(())
                }
            }
        }
        Cmd::Tls {
            cmd: TlsCmd::Rotate,
        } => {
            if !dir.is_dir() {
                bail!("{} not initialized; run `acd init`", dir.display());
            }
            preflight_prerequisites(&dir)?;
            tls::rotate(&dir)?;
            println!(
                "TLS key replaced. Re-pair every app with `acd pair`. If you rotated because the key may be compromised, also run `acd token rotate client`."
            );
            Ok(())
        }
        Cmd::Push { cmd } => {
            if !dir.is_dir() {
                bail!("{} not initialized; run `acd init`", dir.display());
            }
            let cfg = config::Config::load(&dir)?;
            match cmd {
                PushCmd::List => push::list(&dir, &cfg, &mut std::io::stdout().lock())?,
            }
            Ok(())
        }
        Cmd::Pair { host } => {
            if !dir.is_dir() {
                bail!("{} not initialized; run `acd init`", dir.display());
            }
            tokio::runtime::Runtime::new()?.block_on(pair::print(&dir, host))
        }
        Cmd::Hooks { cmd } => {
            if !dir.is_dir() {
                bail!("{} not initialized; run `acd init`", dir.display());
            }
            preflight(&dir)?;
            let ctx = hooks_install::Ctx::from_env(&dir)?;
            match cmd {
                HooksCmd::Install {
                    target,
                    allow_tracked,
                    allow_unknown_git,
                } => {
                    // The token sat in a settings file: say to rotate it after the migration.
                    let had_legacy = matches!(target, hooks_install::Target::Claude)
                        && !hooks_install::legacy_warnings(&dir).is_empty();
                    let r = hooks_install::install(
                        &ctx,
                        target,
                        hooks_install::Flags {
                            allow_tracked,
                            allow_unknown_git,
                        },
                    )?;
                    if let Some(n) = &r.recovery_note {
                        eprintln!("note: {n}");
                    }
                    if r.suspicious > 0 {
                        eprintln!(
                            "warning: {} unexpected entries in {} carry the acd marker; acd left them alone",
                            r.suspicious,
                            r.path.display()
                        );
                    }
                    println!("Installed acd hooks in {}", r.path.display());
                    if let Some(b) = r.backup {
                        println!("Backup: {}", b.display());
                    }
                    match target {
                        hooks_install::Target::Claude => {
                            println!(
                                "Claude reads hooks when a session starts: restart running sessions or run /clear in them."
                            );
                            println!(
                                "Claude's hooks run `acd hook claude`, which talks to acd over the owner-only socket {}. No token is stored in the settings file. When acd is not running, the hook prints nothing and Claude shows its own prompt.",
                                ctx.config_dir.join("hook.sock").display()
                            );
                            // Other recorded destinations may still hold the legacy http hook.
                            for w in hooks_install::legacy_warnings(&dir) {
                                eprintln!("warning: {w}");
                            }
                            if had_legacy {
                                println!(
                                    "The old http hook stored the hook token in a settings file. Once your Claude sessions have restarted, run `acd token rotate hook --revoke` so that copy stops working (without --revoke it stays valid for up to 30 days)."
                                );
                            }
                        }
                        hooks_install::Target::Codex => println!(
                            "Codex may ask you to review these hooks the first time it runs them. Codex sessions that share Codex's background app-server can be answered from the inbox only when acd can tell which herdr pane they run in; otherwise their prompts are shown read-only."
                        ),
                    }
                }
                HooksCmd::Status => {
                    print!("{}", hooks_install::status(&ctx)?);
                    if let Some(w) = status::hook_port_warning(&dir, ctx.hook_port) {
                        eprintln!("warning: {w}");
                    }
                }
                HooksCmd::Uninstall { target } => {
                    let r = hooks_install::uninstall(&ctx, target)?;
                    if let Some(n) = &r.recovery_note {
                        eprintln!("note: {n}");
                    }
                    if r.removed_file {
                        println!("Removed {} (acd created it)", r.path.display());
                    } else {
                        println!("Removed acd hooks from {}", r.path.display());
                    }
                }
            }
            Ok(())
        }
        Cmd::Service {
            cmd: ServiceCmd::Install { print, force },
        } => {
            if !dir.is_dir() {
                bail!("{} not initialized; run `acd init`", dir.display());
            }
            preflight(&dir)?;
            let home =
                std::path::PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
            let exe = service::invoked_exe()?;
            let dir = std::fs::canonicalize(&dir)?;
            println!(
                "{}",
                service::install(&home, &exe, &dir, print, force, service::runner().as_ref())?
            );
            Ok(())
        }
        Cmd::Run => {
            let rt = tokio::runtime::Runtime::new()?;
            let result = rt.block_on(daemon::run(&dir));
            // Report a failure first: a panic in a task that is still ending
            // must not hide the error that stopped the daemon.
            if let Err(e) = &result {
                eprintln!("acd: {e:#}");
            }
            // Blocking tasks (registry scans, path resolution) must not
            // delay the exit.
            rt.shutdown_timeout(std::time::Duration::from_millis(500));
            if result.is_err() {
                std::process::exit(1);
            }
            Ok(())
        }
        Cmd::Status { redacted } => tokio::runtime::Runtime::new()?.block_on(status::status(&dir, redacted)),
    }
}

/// Checks file modes before the daemon reads anything.
pub(crate) fn preflight(dir: &Path) -> Result<()> {
    preflight_prerequisites(dir)?;
    tls::load(dir).context("TLS bundle is invalid or unsafe; run `acd init` to repair it")?;
    Ok(())
}

/// What `hook_token::load` and `save` need: the directory and the store (or
/// the legacy token file it migrates from), owner-only.
fn preflight_hook_store(dir: &Path) -> Result<()> {
    secrets::check_mode(dir, 0o700)?;
    for f in [hook_token::STORE_FILE, hook_token::LEGACY_FILE] {
        let p = dir.join(f);
        if p.symlink_metadata().is_ok() {
            secrets::check_mode(&p, 0o600)?;
        }
    }
    Ok(())
}

fn preflight_prerequisites(dir: &Path) -> Result<()> {
    secrets::check_mode(dir, 0o700)?;
    for f in [
        "client.token",
        "hook.token",
        "hook-tokens.json",
        "hooks-installed.json",
        "hooks-journal.json",
        "t3.token",
        "config.toml",
    ] {
        let p = dir.join(f);
        if p.symlink_metadata().is_ok() {
            secrets::check_mode(&p, 0o600)?;
        }
    }
    Ok(())
}

fn init(dir: &Path, force: bool) -> Result<()> {
    secrets::ensure_private_dir(dir)?;
    let mut created = Vec::new();
    let mut repaired = Vec::new();
    for file in [
        "client.token",
        "t3.token",
        "machine-id",
        "config.toml",
        hook_token::STORE_FILE,
    ] {
        let p = dir.join(file);
        if p.symlink_metadata().is_ok() && secrets::repair_mode(&p, 0o600)? {
            repaired.push(file);
        }
    }
    let had_tls = dir.join("tls.pem").exists();
    let mut client = None;
    let file = "client.token";
    let path = dir.join(file);
    if force || path.symlink_metadata().is_err() {
        let token = secrets::new_token();
        secrets::write_secret(&path, &token)?;
        created.push(file);
        client = Some(token);
    }
    if hook_token::ensure(dir, force)? {
        created.push(hook_token::STORE_FILE);
    }
    let id_path = dir.join("machine-id");
    let id = match identity::machine_id(dir) {
        Ok(id) => id,
        Err(_) if id_path.symlink_metadata().is_err() || identity::machine_id_is_empty(dir) => {
            created.push("machine-id");
            identity::create_machine_id(dir)?
        }
        Err(e) => return Err(e),
    };
    let cfg_path = dir.join("config.toml");
    if cfg_path.symlink_metadata().is_err() {
        let mut cfg = config::Config::default();
        cfg.hook_port = config::random_free_port(cfg.port)?;
        secrets::write_secret(&cfg_path, &toml::to_string(&cfg)?)?;
        created.push("config.toml");
    }
    tls::ensure(dir)?;
    if !had_tls {
        created.push("tls.pem");
    }
    println!("Initialized acd in {}", dir.display());
    println!("created: {}", created.join(", "));
    if !repaired.is_empty() {
        println!("repaired: {}", repaired.join(", "));
    }
    println!("machine id: {id}");
    if let Some(client) = client {
        println!("client token (keep private): {client}");
        println!("Run `acd pair` to connect a remote inbox.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn preflight_rejects_a_t3_token_looser_than_0600() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let token = dir.path().join("t3.token");
        std::fs::write(&token, "token").unwrap();
        std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o640)).unwrap();
        let err = preflight(dir.path()).unwrap_err().to_string();
        assert!(err.contains("t3.token"), "{err}");
    }
}
