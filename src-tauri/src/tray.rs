use crate::{
    commands::{switch_dns_blocking, AppState},
    config::DnsSettings,
    platform,
};
use serde::Serialize;
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager,
};

const TRAY_ID: &str = "dns-switcher-status";
const PROFILE_PREFIX: &str = "dns-profile:";

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SwitchNotice {
    success: bool,
    message: String,
}

pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let menu = build_menu(app)?;
    let icon = app
        .default_window_icon()
        .cloned()
        .expect("Tauri 应用图标未配置");

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .icon_as_template(false)
        .tooltip("moler")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(handle_menu_event)
        .build(app)?;

    Ok(())
}

pub fn refresh_menu(app: &AppHandle) {
    let result = (|| -> tauri::Result<()> {
        let menu = build_menu(app)?;
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            tray.set_menu(Some(menu))?;
        }
        Ok(())
    })();

    if let Err(error) = result {
        eprintln!("更新菜单栏 DNS 菜单失败: {error}");
    }
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let state = app.state::<AppState>();
    let configs = state
        .store
        .lock()
        .map_err(|_| tauri::Error::Anyhow(anyhow::anyhow!("配置状态异常")))?
        .configs
        .clone();

    let (service_name, current_dns) = current_dns_state();
    let menu = Menu::new(app)?;
    append_item(app, &menu, "dns-menu-title", "DNS 快捷切换", false)?;

    let status = match (service_name.as_deref(), current_dns.is_empty()) {
        (Some(service), false) => format!("{service} · {}", current_dns.join("  ")),
        (Some(service), true) => format!("{service} · 自动获取"),
        (None, _) => "当前网络服务不可用".to_owned(),
    };
    append_item(app, &menu, "dns-menu-status", status, false)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    if configs.is_empty() {
        append_item(app, &menu, "dns-menu-empty", "暂无 DNS 配置", false)?;
    } else {
        for config in configs {
            let is_current =
                !current_dns.is_empty() && dns_key(&config.servers) == dns_key(&current_dns);
            let mark = if is_current { "✓ " } else { "" };
            let servers = config.servers.join("  ·  ");
            let label = if servers.is_empty() {
                format!("{mark}{}", config.name)
            } else {
                format!("{mark}{}    {servers}", config.name)
            };
            append_item(
                app,
                &menu,
                format!("{PROFILE_PREFIX}{}", config.name),
                label,
                true,
            )?;
        }
    }

    menu.append(&PredefinedMenuItem::separator(app)?)?;
    append_item(app, &menu, "dns-menu-refresh", "刷新状态", true)?;
    append_item(app, &menu, "dns-menu-open", "打开 moler", true)?;
    append_item(app, &menu, "dns-menu-quit", "退出 moler", true)?;
    Ok(menu)
}

fn append_item<I: ToString, S: AsRef<str>>(
    app: &AppHandle,
    menu: &Menu<tauri::Wry>,
    id: I,
    text: S,
    enabled: bool,
) -> tauri::Result<()> {
    let item = MenuItem::with_id(app, id.to_string(), text, enabled, None::<&str>)?;
    menu.append(&item)
}

fn current_dns_state() -> (Option<String>, Vec<String>) {
    let Ok((services, selected_service)) = platform::list_network_services() else {
        return (None, Vec::new());
    };
    let Some(service_name) = selected_service.or_else(|| {
        services
            .iter()
            .find(|service| service.active)
            .map(|service| service.name.clone())
    }) else {
        return (None, Vec::new());
    };

    let current_dns = match platform::get_dns_settings(&service_name) {
        Ok(DnsSettings::Manual(servers)) => servers,
        Ok(DnsSettings::Automatic) | Err(_) => Vec::new(),
    };
    (Some(service_name), current_dns)
}

fn dns_key(servers: &[String]) -> String {
    let mut servers: Vec<String> = servers
        .iter()
        .map(|server| server.trim().to_lowercase())
        .filter(|server| !server.is_empty())
        .collect();
    servers.sort();
    servers.dedup();
    servers.join(",")
}

fn handle_menu_event(app: &AppHandle, event: tauri::menu::MenuEvent) {
    let id = event.id().as_ref();
    match id {
        "dns-menu-open" => show_main_window(app),
        "dns-menu-refresh" => refresh_menu(app),
        "dns-menu-quit" => app.exit(0),
        _ => {
            let Some(name) = id.strip_prefix(PROFILE_PREFIX) else {
                return;
            };
            let app = app.clone();
            let name = name.to_owned();
            tauri::async_runtime::spawn_blocking(move || {
                let result = switch_profile(&app, name.clone());
                let notice = match result {
                    Ok(()) => SwitchNotice {
                        success: true,
                        message: format!("已切换到 {name}"),
                    },
                    Err(error) => SwitchNotice {
                        success: false,
                        message: error,
                    },
                };
                let _ = app.emit("tray-switch-result", notice);
                refresh_menu(&app);
            });
        }
    }
}

fn switch_profile(app: &AppHandle, name: String) -> Result<(), String> {
    let (services, selected_service) = platform::list_network_services()?;
    let service = selected_service
        .or_else(|| {
            services
                .iter()
                .find(|service| service.active)
                .map(|service| service.name.clone())
        })
        .ok_or_else(|| "没有可用的网络服务，无法快捷切换 DNS".to_owned())?;
    let state = app.state::<AppState>().inner().clone();
    switch_dns_blocking(state, name, vec![service]).map(|_| ())
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
