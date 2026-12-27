//! `teamctl`：工具中立的 Agent Team 控制平面。

mod adapter;
mod auto_pr;
mod branch;
mod cli;
mod config;
mod gates;
mod git;
mod github;
mod process;
mod requirement;
mod review;
mod state;
mod task;
mod ui;

fn main() {
    if let Err(error) = cli::run() {
        eprintln!("错误: {error:#}");
        std::process::exit(1);
    }
}
