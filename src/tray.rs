//! Tray icon (StatusNotifierItem). Clicks are sent to the UI over a channel.

use std::sync::mpsc::Sender;

use ksni::blocking::{Handle, TrayMethods};

pub enum TrayCmd {
    Show,
    Quit,
}

#[derive(Debug)]
pub struct Tray {
    tx: Sender<TrayCmd>,
    pub status: String, // shown as the tooltip
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "movui".into()
    }
    fn title(&self) -> String {
        "MovUI".into()
    }
    fn icon_name(&self) -> String {
        "folder".into()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "MovUI".into(),
            description: self.status.clone(),
            ..Default::default()
        }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayCmd::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "Show".into(),
                activate: Box::new(|t: &mut Self| drop(t.tx.send(TrayCmd::Show))),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self| drop(t.tx.send(TrayCmd::Quit))),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Starts the tray icon. Returns None (and logs why) if there is no tray host.
pub fn spawn(tx: Sender<TrayCmd>) -> Option<Handle<Tray>> {
    match (Tray {
        tx,
        status: "Idle".into(),
    })
    .spawn()
    {
        Ok(handle) => Some(handle),
        Err(e) => {
            log::warn!("System tray unavailable: {e}");
            None
        }
    }
}
