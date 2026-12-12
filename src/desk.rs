//! Bluetooth side: finds the desk, keeps the connection alive, drives movements.
//!
//! The desk's own move-to-target is unreliable (see protocol.md), so moving to a
//! height is done here: send UP/DOWN every 200 ms (the desk's dead-man timer
//! stops it after ~250 ms of silence) and stop a little before the target to
//! absorb the deceleration, learning that margin from each move.

use crate::protocol::{self as p, Direction};
use anyhow::{Context, Result, anyhow, bail};
use bluer::{Adapter, AdapterEvent, Address, Device, DeviceEvent, DeviceProperty, Session};
use bluer::gatt::remote::Characteristic;
use futures::{StreamExt, pin_mut};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::time::{interval, sleep, timeout};

const TICK: Duration = Duration::from_millis(200);
/// Raw counts (0.1 mm): a move closer than this to its target is not started.
const TOLERANCE_RAW: u16 = 30;
/// Initial guess of how far the desk travels after STOP, in raw counts.
const DEFAULT_STOP_MARGIN: i32 = 60;
/// A move that runs longer than this is aborted.
const MAX_MOVE: Duration = Duration::from_secs(40);
/// A move during which the height doesn't change for this long is aborted.
const STALL: Duration = Duration::from_millis(1500);

#[derive(Debug)]
pub enum Command {
    /// Move by a signed distance in mm, relative to the current target if moving.
    Nudge(i32),
    /// Move to a memory slot.
    GotoPreset(usize),
    /// Store the current height in a memory slot.
    SavePreset(usize),
    Stop,
    Reconnect,
    Quit,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Link {
    #[default]
    Searching,
    Connecting(String),
    Connected(String),
    Error(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeskState {
    pub link: Link,
    pub height_raw: Option<u16>,
    pub presets: [Option<u16>; p::PRESET_SLOTS],
    /// Raw target of the move in progress.
    pub target: Option<u16>,
}

pub struct Desk {
    adapter: Adapter,
    address: Option<Address>,
    cmd_rx: mpsc::UnboundedReceiver<Command>,
    state: watch::Sender<DeskState>,
    stop_margin: i32,
}

struct Chars {
    control: Characteristic,
    dpg: Characteristic,
    height: Characteristic,
}

struct Motion {
    dir: Direction,
    target: u16,
    started: Instant,
    last_raw: u16,
    last_change: Instant,
}

/// After STOP, wait for the desk to settle to measure the overshoot.
struct Settling {
    dir: Direction,
    target: u16,
}

impl Desk {
    pub async fn new(
        address: Option<&str>,
        cmd_rx: mpsc::UnboundedReceiver<Command>,
        state: watch::Sender<DeskState>,
    ) -> Result<Self> {
        let session = Session::new().await.context("cannot reach BlueZ")?;
        let adapter = session.default_adapter().await.context("no Bluetooth adapter")?;
        adapter.set_powered(true).await?;
        let address = address
            .map(|a| a.parse().map_err(|_| anyhow!("invalid address in config: {a}")))
            .transpose()?;
        Ok(Self { adapter, address, cmd_rx, state, stop_margin: DEFAULT_STOP_MARGIN })
    }

    pub async fn run(mut self) {
        loop {
            self.set(|s| *s = DeskState { link: Link::Searching, ..Default::default() });
            let result = match self.find().await {
                Ok(dev) => self.session(dev).await,
                Err(e) => Err(e),
            };
            match result {
                Ok(()) => return, // Quit
                Err(e) => {
                    log::warn!("{e:#}");
                    self.set(|s| {
                        *s = DeskState { link: Link::Error(format!("{e:#}")), ..Default::default() }
                    });
                }
            }
            // Wait before retrying, unless the user asks for it.
            let retry = sleep(Duration::from_secs(10));
            pin_mut!(retry);
            loop {
                tokio::select! {
                    _ = &mut retry => break,
                    cmd = self.cmd_rx.recv() => match cmd {
                        None | Some(Command::Quit) => return,
                        Some(Command::Reconnect) => break,
                        Some(_) => {}
                    },
                }
            }
        }
    }

    fn set(&self, f: impl FnOnce(&mut DeskState)) {
        self.state.send_modify(f);
    }

    /// Configured address, else a known device advertising the LINAK service, else a scan.
    async fn find(&self) -> Result<Device> {
        if let Some(addr) = self.address {
            return Ok(self.adapter.device(addr)?);
        }
        for addr in self.adapter.device_addresses().await? {
            let dev = self.adapter.device(addr)?;
            if is_desk(&dev).await {
                return Ok(dev);
            }
        }
        log::info!("scanning for a LINAK desk…");
        let events = self.adapter.discover_devices().await?;
        pin_mut!(events);
        let found = timeout(Duration::from_secs(20), async {
            while let Some(ev) = events.next().await {
                if let AdapterEvent::DeviceAdded(addr) = ev {
                    let dev = self.adapter.device(addr)?;
                    if is_desk(&dev).await {
                        return Ok(dev);
                    }
                }
            }
            bail!("scan ended")
        })
        .await;
        found.unwrap_or_else(|_| bail!("no LINAK desk found"))
    }

    async fn session(&mut self, dev: Device) -> Result<()> {
        let name = dev.alias().await.unwrap_or_else(|_| dev.address().to_string());
        self.set(|s| s.link = Link::Connecting(name.clone()));
        if !dev.is_connected().await? {
            log::info!("connecting to {name} ({})", dev.address());
            // The desk accepts a single connection: a failure here usually means the
            // phone app holds it, or the desk is out of range / not paired.
            match timeout(Duration::from_secs(20), dev.connect()).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    log::warn!("connecting to {name}: {e}");
                    bail!("{name} busy (phone connected?) or out of range");
                }
                Err(_) => bail!("{name} busy (phone connected?) or out of range"),
            }
        }
        let result = self.connected(&dev, &name).await;
        if result.is_ok() {
            let _ = dev.disconnect().await;
        }
        result
    }

    async fn connected(&mut self, dev: &Device, name: &str) -> Result<()> {
        let chars = timeout(Duration::from_secs(15), find_chars(dev))
            .await
            .map_err(|_| anyhow!("GATT services not resolved"))??;

        let dev_events = dev.events().await?;
        let heights = chars.height.notify().await?;
        let dpg = chars.dpg.notify().await?;
        pin_mut!(dev_events, heights, dpg);

        let initial = p::parse_height_speed(&chars.height.read().await?);
        let mut presets = [None; p::PRESET_SLOTS];
        for (slot, preset) in presets.iter_mut().enumerate() {
            *preset = read_preset(&chars, &mut dpg, slot).await;
        }
        register_user(&chars, &mut dpg).await?;
        log::info!("connected to {name}: height {initial:?}, presets {presets:?}");
        self.set(|s| {
            s.link = Link::Connected(name.to_string());
            s.height_raw = initial.map(|h| h.raw);
            s.presets = presets;
        });

        let mut current = initial.map(|h| h.raw);
        let mut motion: Option<Motion> = None;
        let mut settling: Option<Settling> = None;
        let mut tick = interval(TICK);

        loop {
            tokio::select! {
                Some(data) = heights.next() => {
                    let Some(hs) = p::parse_height_speed(&data) else { continue };
                    current = Some(hs.raw);
                    self.set(|s| s.height_raw = Some(hs.raw));

                    if let Some(m) = motion.as_mut() {
                        if hs.raw != m.last_raw {
                            m.last_raw = hs.raw;
                            m.last_change = Instant::now();
                        }
                        let remaining = match m.dir {
                            Direction::Up => m.target as i32 - hs.raw as i32,
                            Direction::Down => hs.raw as i32 - m.target as i32,
                        };
                        if remaining <= self.stop_margin {
                            settling = Some(Settling { dir: m.dir, target: m.target });
                            motion = None;
                            self.halt(&chars).await?;
                        }
                    } else if hs.speed == 0
                        && let Some(st) = settling.take() {
                            self.learn(st, hs.raw);
                        }
                }
                Some(data) = dpg.next() => log::debug!("DPG notify {data:02x?}"),
                Some(ev) = dev_events.next() => {
                    log::debug!("device event {ev:?}");
                    if let DeviceEvent::PropertyChanged(DeviceProperty::Connected(false)) = ev {
                        bail!("{name} disconnected");
                    }
                }
                _ = tick.tick() => {
                    if let Some(m) = &motion {
                        let now = Instant::now();
                        if now - m.started > MAX_MOVE || now - m.last_change > STALL {
                            log::warn!("move aborted (timeout or stall)");
                            motion = None;
                            self.halt(&chars).await?;
                        } else {
                            log::trace!("tick {:?} at {}", m.dir, m.last_raw);
                            chars.control.write(&m.dir.command()).await?;
                        }
                    }
                }
                cmd = self.cmd_rx.recv() => {
                    let Some(cmd) = cmd else { return Ok(()) };
                    log::debug!("command {cmd:?}");
                    let target = match cmd {
                        Command::Quit => {
                            if motion.is_some() { self.halt(&chars).await?; }
                            return Ok(());
                        }
                        Command::Stop => {
                            motion = None;
                            self.halt(&chars).await?;
                            None
                        }
                        Command::Reconnect => bail!("reconnect requested"),
                        Command::GotoPreset(slot) => self.state.borrow().presets[slot],
                        Command::Nudge(mm) => {
                            let base = motion.as_ref().map(|m| m.target).or(current);
                            base.map(|b| (b as i32 + mm * 10).clamp(0, u16::MAX as i32) as u16)
                        }
                        Command::SavePreset(slot) => {
                            if let Some(raw) = current {
                                chars.dpg.write(&p::preset_write_request(slot, raw)).await?;
                                let stored = read_preset(&chars, &mut dpg, slot).await;
                                log::info!("preset {slot} saved: {stored:?}");
                                self.set(|s| s.presets[slot] = stored);
                            }
                            None
                        }
                    };
                    if let (Some(target), Some(cur)) = (target, current) {
                        settling = None;
                        motion = self.start(&chars, motion.take(), cur, target).await?;
                    }
                }
            }
            let target = motion.as_ref().map(|m| m.target);
            self.set(|s| s.target = target);
        }
    }

    async fn start(
        &self,
        chars: &Chars,
        previous: Option<Motion>,
        current: u16,
        target: u16,
    ) -> Result<Option<Motion>> {
        if current.abs_diff(target) < TOLERANCE_RAW {
            if previous.is_some() {
                self.halt(chars).await?;
            }
            return Ok(None);
        }
        let dir = if target > current { Direction::Up } else { Direction::Down };
        if let Some(prev) = previous {
            if prev.dir == dir {
                return Ok(Some(Motion { target, ..prev }));
            }
            self.halt(chars).await?;
        }
        log::info!("moving {dir:?} from {current} to {target}");
        chars.control.write(&dir.command()).await?;
        let now = Instant::now();
        Ok(Some(Motion { dir, target, started: now, last_raw: current, last_change: now }))
    }

    async fn halt(&self, chars: &Chars) -> Result<()> {
        chars.control.write(&p::CMD_STOP).await?;
        chars.control.write(&p::CMD_RELEASE).await?;
        Ok(())
    }

    /// Adjusts the stop margin by half the observed over/undershoot.
    fn learn(&mut self, st: Settling, final_raw: u16) {
        let overshoot = match st.dir {
            Direction::Up => final_raw as i32 - st.target as i32,
            Direction::Down => st.target as i32 - final_raw as i32,
        };
        self.stop_margin = (self.stop_margin + overshoot / 2).clamp(0, 300);
        log::info!("overshoot {overshoot} raw → stop margin {}", self.stop_margin);
    }
}

async fn is_desk(dev: &Device) -> bool {
    if let Ok(Some(uuids)) = dev.uuids().await
        && uuids.contains(&p::SERVICE) {
            return true;
        }
    matches!(dev.name().await, Ok(Some(n)) if n.to_ascii_lowercase().starts_with("desk"))
}

async fn find_chars(dev: &Device) -> Result<Chars> {
    while !dev.is_services_resolved().await? {
        sleep(Duration::from_millis(200)).await;
    }
    let (mut control, mut dpg, mut height) = (None, None, None);
    // The characteristics are spread over several 99fa… services (0001, 0010, 0020, 0030).
    for service in dev.services().await? {
        for c in service.characteristics().await? {
            match c.uuid().await? {
                u if u == p::CONTROL => control = Some(c),
                u if u == p::DPG => dpg = Some(c),
                u if u == p::HEIGHT => height = Some(c),
                u if u == p::ERROR => {}
                _ => {}
            }
        }
    }
    Ok(Chars {
        control: control.context("control characteristic missing")?,
        dpg: dpg.context("DPG characteristic missing")?,
        height: height.context("height characteristic missing")?,
    })
}

async fn read_preset(
    chars: &Chars,
    replies: &mut (impl futures::Stream<Item = Vec<u8>> + Unpin),
    slot: usize,
) -> Option<u16> {
    chars.dpg.write(&p::preset_read_request(slot)).await.ok()?;
    p::parse_preset_payload(&dpg_reply(replies).await?)
}

/// Marks our user id as valid on the desk, without which it ignores UP/DOWN.
async fn register_user(
    chars: &Chars,
    replies: &mut (impl futures::Stream<Item = Vec<u8>> + Unpin),
) -> Result<()> {
    let Some(id) = dpg_query(chars, replies, p::DPG_USER_ID).await else {
        log::warn!("no reply to the user id query");
        return Ok(());
    };
    log::debug!("user id {id:02x?}");
    if let Some(fix) = p::user_id_fix(&id) {
        chars.dpg.write(&p::dpg_write_request(p::DPG_USER_ID, &fix)).await?;
        let after = dpg_query(chars, replies, p::DPG_USER_ID).await;
        log::info!("user id registered: {after:02x?}");
    }
    Ok(())
}

/// Sends a DPG query and returns the payload of the next non-empty reply.
async fn dpg_query(
    chars: &Chars,
    replies: &mut (impl futures::Stream<Item = Vec<u8>> + Unpin),
    subcmd: u8,
) -> Option<Vec<u8>> {
    chars.dpg.write(&p::dpg_read_request(subcmd)).await.ok()?;
    dpg_reply(replies).await
}

async fn dpg_reply(replies: &mut (impl futures::Stream<Item = Vec<u8>> + Unpin)) -> Option<Vec<u8>> {
    timeout(Duration::from_secs(2), async {
        while let Some(data) = replies.next().await {
            log::trace!("DPG reply {data:02x?}");
            if let Some(payload) = p::parse_dpg_reply(&data)
                && !payload.is_empty()
            {
                return Some(payload.to_vec());
            }
        }
        None
    })
    .await
    .ok()?
}
