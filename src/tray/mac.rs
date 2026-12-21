//! macOS: menu bar icon with a menu (clicking the icon opens it, as is usual
//! on macOS). AppKit objects belong to the main thread, so this lives there:
//! `create` is called while the app window is being set up, and the UI calls
//! the setters from its own (main) thread.

use super::TrayCommand;
use crate::hooks::{HookEvent, emit};
use std::cell::RefCell;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

struct Tray {
    icon: TrayIcon,
    /// Clicker / record / play.
    items: [MenuItem; 3],
    tooltip: String,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

const IDS: [(&str, TrayCommand); 5] = [
    ("show", TrayCommand::Show),
    ("clicker", TrayCommand::ToggleClicker),
    ("record", TrayCommand::ToggleRecord),
    ("play", TrayCommand::TogglePlay),
    ("quit", TrayCommand::Quit),
];

/// Create the menu bar icon. Call on the main thread once the app is running.
pub fn create() {
    let item = |id: &str, text: &str| MenuItem::with_id(id, text, true, None);
    let items = [
        item("clicker", "Start clicking"),
        item("record", "Start recording"),
        item("play", "Play recording"),
    ];
    let menu = Menu::new();
    let _ = menu.append(&item("show", "Show VibeClicker"));
    let _ = menu.append(&PredefinedMenuItem::separator());
    for i in &items {
        let _ = menu.append(i);
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item("quit", "Quit VibeClicker"));

    MenuEvent::set_event_handler(Some(|e: MenuEvent| {
        if let Some((_, cmd)) = IDS.iter().find(|(id, _)| e.id == *id) {
            emit(HookEvent::Tray(*cmd));
        }
    }));

    let icon = Icon::from_rgba(include_bytes!("../../assets/icon-64.rgba").to_vec(), 64, 64).ok();
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("VibeClicker");
    if let Some(icon) = icon {
        builder = builder.with_icon(icon);
    }
    if let Ok(icon) = builder.build() {
        TRAY.with(|t| {
            *t.borrow_mut() = Some(Tray {
                icon,
                items,
                tooltip: "VibeClicker".into(),
            })
        });
    }
}

/// Update the hover text, e.g. "VibeClicker — Clicking".
pub fn set_tooltip(text: &str) {
    TRAY.with(|t| {
        if let Some(tray) = t.borrow_mut().as_mut()
            && tray.tooltip != text
        {
            tray.tooltip = text.to_owned();
            let _ = tray.icon.set_tooltip(Some(text));
        }
    });
}

/// Set the labels of the clicker / record / play menu items ("action\tkey";
/// an empty label greys the item out).
pub fn set_menu_labels(labels: [String; 3]) {
    TRAY.with(|t| {
        if let Some(tray) = t.borrow().as_ref() {
            for (item, label) in tray.items.iter().zip(labels) {
                item.set_enabled(!label.is_empty());
                if !label.is_empty() {
                    let text = match label.split_once('\t') {
                        Some((action, key)) => format!("{action}   ({key})"),
                        None => label,
                    };
                    if item.text() != text {
                        item.set_text(text);
                    }
                }
            }
        }
    });
}

/// Remove the icon (on quit).
pub fn remove() {
    TRAY.with(|t| t.borrow_mut().take());
}
