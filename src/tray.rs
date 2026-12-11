//! System tray icon (StatusNotifierItem, shown by GNOME's AppIndicator extension).
//!
//! - click: menu with the current height, the memory slots (click = go), ±1/±5 cm
//!   steps, and "save current height";
//! - mouse wheel over the icon: moves the desk by `scroll_step_mm` per notch;
//! - middle click: stops a move in progress.

use crate::config::Config;
use crate::desk::{Command, DeskState, Link};
use crate::protocol::{self as p, raw_to_mm};
use ksni::menu::{StandardItem, SubMenu};
use ksni::{Icon, MenuItem, Orientation, ToolTip};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

/// Wheel events closer than this are ignored, so a touchpad flick isn't 20 steps.
const SCROLL_THROTTLE: Duration = Duration::from_millis(120);

pub struct DeskTray {
    pub state: DeskState,
    pub config: Config,
    pub tx: UnboundedSender<Command>,
    last_scroll: Instant,
}

impl DeskTray {
    pub fn new(config: Config, tx: UnboundedSender<Command>) -> Self {
        Self { state: DeskState::default(), config, tx, last_scroll: Instant::now() }
    }

    fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    fn cm(&self, raw: u16) -> String {
        let mm = raw_to_mm(raw, self.config.height_offset_mm);
        format!("{}.{} cm", mm / 10, mm % 10)
    }

    fn connected(&self) -> bool {
        matches!(self.state.link, Link::Connected(_))
    }

    fn status_line(&self) -> String {
        match (&self.state.link, self.state.height_raw) {
            (Link::Connected(_), Some(raw)) => match self.state.target {
                Some(t) => format!("Height: {}  →  {}", self.cm(raw), self.cm(t)),
                None => format!("Height: {}", self.cm(raw)),
            },
            (Link::Connected(name), None) => format!("{name}: height unknown"),
            (Link::Connecting(name), _) => format!("Connecting to {name}…"),
            (Link::Searching, _) => "Searching for the desk…".into(),
            (Link::Error(e), _) => format!("Disconnected: {e}"),
        }
    }
}

fn item(label: impl Into<String>, enabled: bool, f: impl Fn(&mut DeskTray) + Send + 'static) -> MenuItem<DeskTray> {
    StandardItem { label: label.into(), enabled, activate: Box::new(f), ..Default::default() }.into()
}

fn label(text: impl Into<String>) -> MenuItem<DeskTray> {
    StandardItem { label: text.into(), enabled: false, ..Default::default() }.into()
}

impl ksni::Tray for DeskTray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        env!("CARGO_PKG_NAME").into()
    }

    fn title(&self) -> String {
        "LINAK desk".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![desk_icon(32, self.connected())]
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: "LINAK desk".into(), description: self.status_line(), ..Default::default() }
    }

    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.send(Command::Stop);
    }

    fn scroll(&mut self, delta: i32, orientation: Orientation) {
        let step = self.config.scroll_step_mm as i32;
        if orientation != Orientation::Vertical || delta == 0 || step == 0 || !self.connected() {
            return;
        }
        let now = Instant::now();
        if now - self.last_scroll < SCROLL_THROTTLE {
            return;
        }
        self.last_scroll = now;
        // StatusNotifierItem convention: positive delta = wheel up.
        self.send(Command::Nudge(if delta > 0 { step } else { -step }));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let on = self.connected();
        let moving = self.state.target.is_some();
        let mut menu = vec![label(self.status_line()), MenuItem::Separator];

        // Memory slots: click to go there.
        for slot in 0..p::PRESET_SLOTS {
            let name = &self.config.preset_names[slot];
            let entry = match self.state.presets[slot] {
                Some(raw) => {
                    let mark = if self.state.target == Some(raw) {
                        "→ "
                    } else if self.state.height_raw.is_some_and(|h| h.abs_diff(raw) < 50) {
                        "● "
                    } else {
                        ""
                    };
                    item(format!("{mark}{name} — {}", self.cm(raw)), on, move |t: &mut DeskTray| {
                        t.send(Command::GotoPreset(slot))
                    })
                }
                None => label(format!("{name} — empty")),
            };
            menu.push(entry);
        }
        menu.push(MenuItem::Separator);

        if moving {
            menu.push(item("■ Stop", true, |t: &mut DeskTray| t.send(Command::Stop)));
        }
        for (text, mm) in [("▲ Up 5 cm", 50), ("▲ Up 1 cm", 10), ("▼ Down 1 cm", -10), ("▼ Down 5 cm", -50)] {
            menu.push(item(text, on, move |t: &mut DeskTray| t.send(Command::Nudge(mm))));
        }
        menu.push(MenuItem::Separator);

        let save: Vec<MenuItem<Self>> = (0..p::PRESET_SLOTS)
            .map(|slot| {
                let current = self.state.presets[slot].map(|r| self.cm(r)).unwrap_or_else(|| "empty".into());
                item(format!("{} (currently {current})", self.config.preset_names[slot]), on, move |t: &mut DeskTray| {
                    t.send(Command::SavePreset(slot))
                })
            })
            .collect();
        menu.push(
            SubMenu {
                label: match self.state.height_raw {
                    Some(raw) if on => format!("Save {} to", self.cm(raw)),
                    _ => "Save height to".into(),
                },
                enabled: on && !moving,
                submenu: save,
                ..Default::default()
            }
            .into(),
        );
        menu.push(MenuItem::Separator);

        if !on {
            menu.push(item("Reconnect", true, |t: &mut DeskTray| t.send(Command::Reconnect)));
        }
        menu.push(item("Quit", true, |t: &mut DeskTray| {
            t.send(Command::Quit);
            crate::exit_soon();
        }));
        menu
    }
}

/// A small desk silhouette (top + two legs), white, dimmed when disconnected.
fn desk_icon(size: i32, connected: bool) -> Icon {
    let s = size as f32;
    let alpha: u8 = if connected { 0xff } else { 0x70 };
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            let top = (0.28..0.40).contains(&fy) && (0.06..0.94).contains(&fx);
            let legs = (0.40..0.90).contains(&fy)
                && ((0.16..0.28).contains(&fx) || (0.72..0.84).contains(&fx));
            let feet = (0.84..0.90).contains(&fy)
                && ((0.08..0.36).contains(&fx) || (0.64..0.92).contains(&fx));
            let a = if top || legs || feet { alpha } else { 0 };
            data.extend_from_slice(&[a, 0xff, 0xff, 0xff]); // ARGB
        }
    }
    Icon { width: size, height: size, data }
}
