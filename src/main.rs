mod config;
mod desk;
mod protocol;
mod tray;

use anyhow::Result;
use desk::{Command, Desk, DeskState};
use ksni::TrayMethods;
use std::time::Duration;
use tokio::sync::{mpsc, watch};

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let config = config::load();
    log::info!("config: {}", config::path().display());

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (state_tx, mut state_rx) = watch::channel(DeskState::default());

    let desk = Desk::new(config.address.as_deref(), cmd_rx, state_tx).await?;
    let desk_task = tokio::spawn(desk.run());

    // At login the session may start us before the panel publishes the
    // StatusNotifierWatcher: wait for it instead of exiting.
    let handle = tray::DeskTray::new(config, cmd_tx.clone())
        .assume_sni_available(true)
        .spawn()
        .await?;

    // Push desk state to the tray, at most ~10 times per second.
    tokio::spawn(async move {
        while state_rx.changed().await.is_ok() {
            let state = state_rx.borrow_and_update().clone();
            if handle.update(|t| t.state = state).await.is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });

    // Ctrl-C / SIGTERM: stop the desk before exiting.
    let quit_tx = cmd_tx.clone();
    tokio::spawn(async move {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
        let _ = quit_tx.send(Command::Quit);
        exit_soon();
    });

    desk_task.await?;
    Ok(())
}

/// Exits even if the desk task is busy (scanning, connecting) and can't see `Quit`.
pub fn exit_soon() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        std::process::exit(0);
    });
}
