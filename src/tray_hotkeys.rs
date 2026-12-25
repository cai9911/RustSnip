use crate::render::generate_app_icon_rgba;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    StartSnip,
    PinClipboard,
    ToggleHideAllPins,
    DisableAllClickThrough,
    CloseAllPins,
    ShowMainPanel,
    Quit,
}

pub struct TrayAndHotkeys {
    // Keep managers alive for the lifetime of the application
    _tray_icon: Option<TrayIcon>,
    _hotkey_manager: Option<GlobalHotKeyManager>,
    pub hotkey_status: String,
    pub tray_status: String,
}

impl TrayAndHotkeys {
    pub fn init(egui_ctx: egui::Context, queue: Arc<Mutex<VecDeque<AppCommand>>>) -> Self {
        let mut hk_msgs = Vec::new();
        let mut snip_hk_id = None;
        let mut pin_hk_id = None;
        let mut toggle_pins_hk_id = None;
        let mut rescue_passthrough_hk_id = None;

        let hotkey_manager = match GlobalHotKeyManager::new() {
            Ok(mgr) => {
                let hk_snip = HotKey::new(None, Code::F1);
                if mgr.register(hk_snip).is_ok() {
                    snip_hk_id = Some(hk_snip.id());
                    hk_msgs.push("F1 截屏".to_owned());
                } else {
                    hk_msgs.push("F1 被占用".to_owned());
                }

                let hk_pin = HotKey::new(None, Code::F3);
                if mgr.register(hk_pin).is_ok() {
                    pin_hk_id = Some(hk_pin.id());
                    hk_msgs.push("F3 贴图".to_owned());
                } else {
                    hk_msgs.push("F3 被占用".to_owned());
                }

                let hk_toggle = HotKey::new(Some(Modifiers::SHIFT), Code::F3);
                if mgr.register(hk_toggle).is_ok() {
                    toggle_pins_hk_id = Some(hk_toggle.id());
                    hk_msgs.push("Shift+F3 显隐贴图".to_owned());
                }

                let hk_rescue = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::F4);
                if mgr.register(hk_rescue).is_ok() {
                    rescue_passthrough_hk_id = Some(hk_rescue.id());
                }

                Some(mgr)
            }
            Err(e) => {
                hk_msgs.push(format!("快捷键初始化失败: {e}"));
                None
            }
        };

        let menu_snip = MenuItem::new("截屏 (F1)", true, None);
        let menu_pin = MenuItem::new("贴图剪贴板 (F3)", true, None);
        let menu_toggle_pins = MenuItem::new("隐藏/显示所有贴图 (Shift+F3)", true, None);
        let menu_rescue_click = MenuItem::new("取消所有贴图鼠标穿透 (Ctrl+Shift+F4)", true, None);
        let menu_close_pins = MenuItem::new("关闭所有贴图", true, None);
        let menu_panel = MenuItem::new("打开主面板 / 设置", true, None);
        let menu_quit = MenuItem::new("退出 RustSnip", true, None);

        let id_snip = menu_snip.id().clone();
        let id_pin = menu_pin.id().clone();
        let id_toggle_pins = menu_toggle_pins.id().clone();
        let id_rescue_click = menu_rescue_click.id().clone();
        let id_close_pins = menu_close_pins.id().clone();
        let id_panel = menu_panel.id().clone();
        let id_quit = menu_quit.id().clone();

        let tray_menu = Menu::new();
        let _ = tray_menu.append_items(&[
            &menu_snip,
            &menu_pin,
            &PredefinedMenuItem::separator(),
            &menu_toggle_pins,
            &menu_rescue_click,
            &menu_close_pins,
            &PredefinedMenuItem::separator(),
            &menu_panel,
            &PredefinedMenuItem::separator(),
            &menu_quit,
        ]);

        let (rgba, w, h) = generate_app_icon_rgba();
        let tray_icon = Icon::from_rgba(rgba, w, h)
            .ok()
            .and_then(|icon| {
                TrayIconBuilder::new()
                    .with_menu(Box::new(tray_menu))
                    .with_tooltip("RustSnip 截图与贴图工具 (F1 截屏 / F3 贴图)")
                    .with_icon(icon)
                    .build()
                    .ok()
            });

        let tray_status = if tray_icon.is_some() {
            "系统托盘已就绪".to_owned()
        } else {
            "系统托盘初始化失败".to_owned()
        };

        // Background event bridge thread -> pushes commands and wakes egui immediately
        std::thread::spawn(move || {
            let hk_rx = GlobalHotKeyEvent::receiver();
            let menu_rx = MenuEvent::receiver();
            let tray_rx = TrayIconEvent::receiver();

            loop {
                let mut pushed = false;

                while let Ok(ev) = hk_rx.try_recv() {
                    if ev.state == HotKeyState::Pressed {
                        let cmd = if Some(ev.id) == snip_hk_id {
                            Some(AppCommand::StartSnip)
                        } else if Some(ev.id) == pin_hk_id {
                            Some(AppCommand::PinClipboard)
                        } else if Some(ev.id) == toggle_pins_hk_id {
                            Some(AppCommand::ToggleHideAllPins)
                        } else if Some(ev.id) == rescue_passthrough_hk_id {
                            Some(AppCommand::DisableAllClickThrough)
                        } else {
                            None
                        };
                        if let Some(cmd) = cmd {
                            if let Ok(mut q) = queue.lock() {
                                q.push_back(cmd);
                                pushed = true;
                            }
                        }
                    }
                }

                while let Ok(ev) = menu_rx.try_recv() {
                    let cmd = if ev.id == id_snip {
                        Some(AppCommand::StartSnip)
                    } else if ev.id == id_pin {
                        Some(AppCommand::PinClipboard)
                    } else if ev.id == id_toggle_pins {
                        Some(AppCommand::ToggleHideAllPins)
                    } else if ev.id == id_rescue_click {
                        Some(AppCommand::DisableAllClickThrough)
                    } else if ev.id == id_close_pins {
                        Some(AppCommand::CloseAllPins)
                    } else if ev.id == id_panel {
                        Some(AppCommand::ShowMainPanel)
                    } else if ev.id == id_quit {
                        Some(AppCommand::Quit)
                    } else {
                        None
                    };
                    if let Some(cmd) = cmd {
                        if let Ok(mut q) = queue.lock() {
                            q.push_back(cmd);
                            pushed = true;
                        }
                    }
                }

                while let Ok(ev) = tray_rx.try_recv() {
                    match ev {
                        TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        } => {
                            if let Ok(mut q) = queue.lock() {
                                q.push_back(AppCommand::StartSnip);
                                pushed = true;
                            }
                        }
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } => {
                            if let Ok(mut q) = queue.lock() {
                                q.push_back(AppCommand::ShowMainPanel);
                                pushed = true;
                            }
                        }
                        _ => {}
                    }
                }

                if crate::platform::poll_activate_signal() {
                    if let Ok(mut q) = queue.lock() {
                        q.push_back(AppCommand::ShowMainPanel);
                        pushed = true;
                    }
                }

                if pushed {
                    egui_ctx.request_repaint();
                }

                std::thread::sleep(Duration::from_millis(25));
            }
        });

        Self {
            _tray_icon: tray_icon,
            _hotkey_manager: hotkey_manager,
            hotkey_status: hk_msgs.join(" | "),
            tray_status,
        }
    }
}
