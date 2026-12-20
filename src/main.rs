//! Gateway from a paired WeChat account to local Codex conversations.

mod cli;
mod codex;
mod desktop;
mod dot;
mod gateway;
mod platform;
mod redaction;
mod share;
mod wechat;

fn main() -> std::process::ExitCode {
    cli::run()
}
