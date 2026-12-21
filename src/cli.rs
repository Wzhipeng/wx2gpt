use crate::desktop::worker;
use crate::gateway::{self, config};
use crate::platform::private_fs;
use crate::wechat::{self, checkpoint};
use crate::{codex, dot};

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage:
  wx2gpt                   start the menu bar app (macOS)
  wx2gpt init DIR          create a new private runtime dir with an empty config
  wx2gpt check DIR         validate DIR, config and the WeChat binding (offline)
  wx2gpt inventory         list local non-archived Codex conversations (terminal only)
  wx2gpt run DIR --live    run the gateway in the foreground (polls WeChat)
  wx2gpt share --desktop|--legacy --live FILE...   offer private files to your own WeChat
  wx2gpt dot-mcp DIR       stdio MCP server for a local Dot agent (gateway must run)
  wx2gpt dot-events        stdio MCP server with wx.requested events for the Mac app (opt-in)
  wx2gpt notify --stdin [--source LABEL] [--dry-run] | --check
                           send one filtered text from stdin to your own WeChat (opt-in)";

fn init(dir: &Path) -> Result<(), String> {
    private_fs::create_private_dir_new(dir).map_err(str::to_owned)?;
    private_fs::write_private_atomic(dir, config::CONFIG_NAME, config::EMPTY_CONFIG.as_bytes())
        .map_err(str::to_owned)?;
    println!("INIT_OK edit config.json, then run: wx2gpt check DIR");
    Ok(())
}

fn check(dir: &Path) -> Result<(), String> {
    let cfg = config::load(dir)?;
    let account = wechat::load_account().map_err(|e| format!("WeChat binding: {e}"))?;
    let state_present = std::fs::symlink_metadata(dir.join(checkpoint::STATE_NAME)).is_ok();
    checkpoint::CheckpointStore::open(dir, &account.bot, &account.owner, &account.initial_cursor)
        .map_err(|e| format!("state: {e}"))?;
    println!(
        "CHECK_OK routes={} dot={} binding=ok state={}",
        cfg.routes.len(),
        if cfg.dot_enabled { "on" } else { "off" },
        if state_present { "present" } else { "new" }
    );
    Ok(())
}

pub fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match argv.as_slice() {
        ["init", dir] => init(Path::new(dir)),
        ["check", dir] => check(Path::new(dir)),
        ["share", binding, "--live", files @ ..] => crate::share::run(binding, files),
        ["inventory"] => codex::inventory(),
        ["run", dir, "--live"] => gateway::run(Path::new(dir)),
        ["run", _] => Err("run only polls WeChat with an explicit --live flag".into()),
        ["dot-mcp", dir] => dot::mcp_main(Path::new(dir)),
        #[cfg(target_os = "macos")]
        ["dot-events"] => crate::desktop::ProfileStore::open()
            .map_err(str::to_owned)
            .and_then(|store| dot::events::mcp::main_in(store.dir())),
        // Started by the app's own connection helper: ends with the app.
        #[cfg(target_os = "macos")]
        ["dot-events", "--exit-with-app", pid] => match pid.parse::<u32>() {
            Ok(pid) => {
                crate::platform::lifeline::exit_with(pid);
                crate::desktop::ProfileStore::open()
                    .map_err(str::to_owned)
                    .and_then(|store| dot::events::mcp::main_in(store.dir()))
            }
            Err(_) => Err("invalid app process id".to_owned()),
        },
        #[cfg(target_os = "macos")]
        ["notify", rest @ ..] => return crate::notify::cli::main(rest),
        [worker::WORKER_ARG] => {
            let r = worker::worker_main();
            if let Err(error) = &r {
                println!("HEALTH {}", worker::failure_label(error));
            }
            r
        }
        #[cfg(target_os = "macos")]
        [] => crate::desktop::run(),
        ["help"] | ["--help"] | ["-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // dot-mcp and dot-events own stdout for MCP, so errors always go to stderr.
            eprintln!("ERROR {e}");
            ExitCode::from(1)
        }
    }
}
