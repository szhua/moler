use crate::{
    config::{validate_servers, ConfigStore, DnsConfig, DnsSettings},
    platform::{self, NetworkService, PortInfo},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Mutex<ConfigStore>>,
    pub config_path: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    configs: Vec<DnsConfig>,
    services: Vec<NetworkService>,
    selected_service: Option<String>,
    current_dns: Vec<String>,
    backup_services: Vec<String>,
    service_error: Option<String>,
}

async fn run_blocking<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| format!("后台任务失败: {error}"))?
}

#[tauri::command]
pub async fn get_bootstrap(state: State<'_, AppState>) -> Result<Bootstrap, String> {
    run_blocking({
        let state = state.inner().clone();
        move || {
            let (services, selected_service, service_error) =
                match platform::list_network_services() {
                    Ok((services, selected_service)) => (services, selected_service, None),
                    Err(error) => (Vec::new(), None, Some(error)),
                };
            let current_dns = selected_service
                .as_deref()
                .and_then(|service| platform::get_dns_settings(service).ok())
                .and_then(|settings| match settings {
                    DnsSettings::Manual(servers) => Some(servers),
                    DnsSettings::Automatic => Some(Vec::new()),
                })
                .unwrap_or_default();
            let current_key = dns_key(&current_dns);
            let store = state.store.lock().map_err(|_| "配置状态异常".to_owned())?;
            let mut configs = store.configs.clone();
            for config in &mut configs {
                config.is_current =
                    !current_key.is_empty() && dns_key(&config.servers) == current_key;
            }
            let backup_services = store
                .backup
                .as_ref()
                .map(|backup| backup.keys().cloned().collect())
                .unwrap_or_default();
            Ok(Bootstrap {
                configs,
                services,
                selected_service,
                current_dns,
                backup_services,
                service_error,
            })
        }
    })
    .await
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

fn save_store(state: &AppState, store: &ConfigStore) -> Result<(), String> {
    store
        .save(&state.config_path)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_config(
    name: String,
    servers: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ConfigStore, String> {
    let store = run_blocking({
        let state = state.inner().clone();
        move || {
            let name = name.trim().to_owned();
            if name.is_empty() || name.chars().count() > 50 {
                return Err("配置名称需为 1 到 50 个字符".into());
            }
            let servers = validate_servers(&servers)?;
            let mut store = state.store.lock().map_err(|_| "配置状态异常".to_owned())?;
            if store
                .configs
                .iter()
                .any(|item| item.name.eq_ignore_ascii_case(&name))
            {
                return Err("已有同名配置".into());
            }
            store.configs.push(DnsConfig {
                name,
                servers,
                is_default: false,
                is_current: false,
            });
            save_store(&state, &store)?;
            Ok(store.clone())
        }
    })
    .await?;
    crate::tray::refresh_menu(&app);
    Ok(store)
}

#[tauri::command]
pub async fn update_config(
    name: String,
    new_name: String,
    servers: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ConfigStore, String> {
    let store = run_blocking({
        let state = state.inner().clone();
        move || {
            let name = name.trim().to_owned();
            let new_name = new_name.trim().to_owned();
            if new_name.is_empty() || new_name.chars().count() > 50 {
                return Err("配置名称需为 1 到 50 个字符".into());
            }
            let servers = validate_servers(&servers)?;
            let mut store = state.store.lock().map_err(|_| "配置状态异常".to_owned())?;
            let Some(index) = store
                .configs
                .iter()
                .position(|item| item.name.eq_ignore_ascii_case(&name))
            else {
                return Err("未找到该 DNS 配置".into());
            };
            if store.configs.iter().enumerate().any(|(other_index, item)| {
                other_index != index && item.name.eq_ignore_ascii_case(&new_name)
            }) {
                return Err("已有同名配置".into());
            }
            store.configs[index].name = new_name;
            store.configs[index].servers = servers;
            save_store(&state, &store)?;
            Ok(store.clone())
        }
    })
    .await?;
    crate::tray::refresh_menu(&app);
    Ok(store)
}

#[tauri::command]
pub async fn delete_config(
    name: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ConfigStore, String> {
    let store = run_blocking({
        let state = state.inner().clone();
        move || {
            let mut store = state.store.lock().map_err(|_| "配置状态异常".to_owned())?;
            let original_len = store.configs.len();
            store
                .configs
                .retain(|config| !config.name.eq_ignore_ascii_case(&name));
            if store.configs.len() == original_len {
                return Err("未找到该 DNS 配置".into());
            }
            save_store(&state, &store)?;
            Ok(store.clone())
        }
    })
    .await?;
    crate::tray::refresh_menu(&app);
    Ok(store)
}

#[tauri::command]
pub async fn switch_dns(
    name: String,
    services: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ConfigStore, String> {
    let state = state.inner().clone();
    let store = run_blocking(move || switch_dns_blocking(state, name, services)).await?;
    crate::tray::refresh_menu(&app);
    Ok(store)
}

pub(crate) fn switch_dns_blocking(
    state: AppState,
    name: String,
    services: Vec<String>,
) -> Result<ConfigStore, String> {
    if services.is_empty() {
        return Err("请选择至少一个网络服务".into());
    }
    let (available, _) = platform::list_network_services()?;
    let allowed: HashSet<String> = available.into_iter().map(|service| service.name).collect();
    let services: Vec<String> = services
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if let Some(service) = services.iter().find(|service| !allowed.contains(*service)) {
        return Err(format!("网络服务已不存在: {service}"));
    }

    let mut store = state.store.lock().map_err(|_| "配置状态异常".to_owned())?;
    let target = store
        .configs
        .iter()
        .find(|config| config.name.eq_ignore_ascii_case(&name))
        .cloned()
        .ok_or_else(|| format!("未找到配置: {name}"))?;
    let servers = validate_servers(&target.servers)?;
    let desired = DnsSettings::Manual(servers.clone());
    let before: BTreeMap<String, DnsSettings> = services
        .iter()
        .map(|service| Ok((service.clone(), platform::get_dns_settings(service)?)))
        .collect::<Result<_, String>>()?;

    let previous_backup = store.backup.clone();
    let previous_original = store.original.clone();
    let backup = store.backup.get_or_insert_with(BTreeMap::new);
    for (service, settings) in &before {
        backup
            .entry(service.clone())
            .or_insert_with(|| settings.clone());
    }
    if store.original.is_none() {
        store.original = before.values().find_map(|settings| match settings {
            DnsSettings::Manual(servers) => Some(servers.clone()),
            DnsSettings::Automatic => None,
        });
    }
    save_store(&state, &store)?;

    let desired_settings: BTreeMap<String, DnsSettings> = services
        .iter()
        .map(|service| (service.clone(), desired.clone()))
        .collect();
    if let Err(error) = platform::set_dns_settings_many(&desired_settings) {
        if error.contains("已取消系统授权") {
            store.backup = previous_backup;
            store.original = previous_original;
            save_store(&state, &store)?;
            return Err(error);
        }
        if let Err(rollback_error) = platform::set_dns_settings_many(&before) {
            return Err(format!(
                "{error}。恢复操作失败: {rollback_error}。原始备份已保留"
            ));
        }
        return Err(error);
    }

    for config in &mut store.configs {
        config.is_default = config.name.eq_ignore_ascii_case(&name);
    }
    save_store(&state, &store)?;
    Ok(store.clone())
}

#[tauri::command]
pub async fn restore_dns(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ConfigStore, String> {
    let store = run_blocking({
        let state = state.inner().clone();
        move || {
            let mut store = state.store.lock().map_err(|_| "配置状态异常".to_owned())?;
            let backup = store
                .backup
                .clone()
                .filter(|backup| !backup.is_empty())
                .ok_or_else(|| "没有可恢复的 DNS 备份".to_owned())?;
            let (available, _) = platform::list_network_services()?;
            let allowed: HashSet<String> =
                available.into_iter().map(|service| service.name).collect();
            let mut before = BTreeMap::new();
            for service in backup.keys() {
                if allowed.contains(service) {
                    before.insert(service.clone(), platform::get_dns_settings(service)?);
                }
            }
            if before.is_empty() {
                return Err("备份中的网络服务当前都不可用".into());
            }

            let restorable: BTreeMap<String, DnsSettings> = before
                .keys()
                .filter_map(|service| {
                    backup
                        .get(service)
                        .map(|settings| (service.clone(), settings.clone()))
                })
                .collect();
            if let Err(error) = platform::set_dns_settings_many(&restorable) {
                if !error.contains("已取消系统授权") {
                    if let Err(rollback_error) = platform::set_dns_settings_many(&before) {
                        return Err(format!(
                            "{error}。恢复当前状态失败: {rollback_error}。原始备份已保留"
                        ));
                    }
                }
                return Err(error);
            }

            let remaining: BTreeMap<String, DnsSettings> = backup
                .into_iter()
                .filter(|(service, _)| !before.contains_key(service))
                .collect();
            store.backup = if remaining.is_empty() {
                None
            } else {
                Some(remaining)
            };
            if store.backup.is_none() {
                store.original = None;
            }
            for config in &mut store.configs {
                config.is_default = false;
                config.is_current = false;
            }
            save_store(&state, &store)?;
            Ok(store.clone())
        }
    })
    .await?;
    crate::tray::refresh_menu(&app);
    Ok(store)
}

#[tauri::command]
pub async fn import_dns_configs(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<(ConfigStore, usize)>, String> {
    let result = run_blocking({
        let app = app.clone();
        let state = state.inner().clone();
        move || {
            let Some(path) = app
                .dialog()
                .file()
                .add_filter("JSON 配置", &["json"])
                .set_title("导入 DNS 配置 JSON")
                .blocking_pick_file()
            else {
                return Ok(None);
            };
            let path = path
                .into_path()
                .map_err(|error| format!("无效的文件路径: {error}"))?;
            let metadata =
                std::fs::metadata(&path).map_err(|error| format!("读取导入文件失败: {error}"))?;
            if metadata.len() > 2 * 1024 * 1024 {
                return Err("JSON 文件超过 2 MB，无法导入".into());
            }
            let source = std::fs::read_to_string(&path)
                .map_err(|error| format!("读取导入文件失败: {error}"))?;
            let mut imported: ConfigStore = serde_json::from_str(&source)
                .map_err(|error| format!("JSON 配置格式无效: {error}"))?;
            if imported.configs.is_empty() {
                return Err("JSON 文件中没有 DNS 配置".into());
            }
            if imported.configs.len() > 500 {
                return Err("单个 JSON 文件最多导入 500 个 DNS 配置".into());
            }

            let mut names = HashSet::new();
            for config in &mut imported.configs {
                config.name = config.name.trim().to_owned();
                if config.name.is_empty() || config.name.chars().count() > 50 {
                    return Err("配置名称需为 1 到 50 个字符".into());
                }
                if !names.insert(config.name.to_lowercase()) {
                    return Err(format!("JSON 文件中存在重名配置: {}", config.name));
                }
                config.servers = validate_servers(&config.servers)?;
                config.is_current = false;
            }
            // A portable DNS profile file must not replace this machine's restore data.
            imported.original = None;
            imported.backup = None;
            imported.schema_version = 1;

            let mut store = state.store.lock().map_err(|_| "配置状态异常".to_owned())?;
            let count = store.import(imported);
            if count == 0 {
                return Err("这些配置名称都已存在，没有新增条目".into());
            }
            save_store(&state, &store)?;
            Ok(Some((store.clone(), count)))
        }
    })
    .await?;
    if result.is_some() {
        crate::tray::refresh_menu(&app);
    }
    Ok(result)
}

#[tauri::command]
pub async fn export_dns_configs(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<usize>, String> {
    run_blocking({
        let app = app.clone();
        let state = state.inner().clone();
        move || {
            let exported = {
                let store = state.store.lock().map_err(|_| "配置状态异常".to_owned())?;
                let mut portable = ConfigStore {
                    schema_version: 1,
                    configs: store.configs.clone(),
                    original: None,
                    backup: None,
                };
                for config in &mut portable.configs {
                    config.is_current = false;
                }
                portable
            };
            let Some(path) = app
                .dialog()
                .file()
                .add_filter("JSON 配置", &["json"])
                .set_file_name("moler DNS Configs.json")
                .set_title("导出 DNS 配置 JSON")
                .blocking_save_file()
            else {
                return Ok(None);
            };
            let path = path
                .into_path()
                .map_err(|error| format!("无效的导出路径: {error}"))?;
            let json = serde_json::to_vec_pretty(&exported)
                .map_err(|error| format!("生成 JSON 配置失败: {error}"))?;
            std::fs::write(&path, json).map_err(|error| format!("写入导出文件失败: {error}"))?;
            Ok(Some(exported.configs.len()))
        }
    })
    .await
}

#[tauri::command]
pub async fn list_ports() -> Result<Vec<PortInfo>, String> {
    run_blocking(platform::list_ports).await
}

#[tauri::command]
pub async fn terminate_process(pid: u32, port: u16) -> Result<(), String> {
    run_blocking(move || platform::terminate_process(pid, port)).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordImportResult {
    entries: Vec<crate::vault::PasswordSummary>,
    added: usize,
}

#[tauri::command]
pub async fn list_password_entries() -> Result<Vec<crate::vault::PasswordSummary>, String> {
    run_blocking(crate::vault::list).await
}

#[tauri::command]
pub async fn reveal_password(id: String) -> Result<String, String> {
    run_blocking(move || crate::vault::reveal(&id)).await
}

#[tauri::command]
pub async fn add_password_entry(
    application_name: String,
    username: String,
    password: String,
) -> Result<Vec<crate::vault::PasswordSummary>, String> {
    run_blocking(move || crate::vault::add(application_name, username, password)).await
}

#[tauri::command]
pub async fn update_password_entry(
    id: String,
    application_name: String,
    username: String,
    password: Option<String>,
) -> Result<Vec<crate::vault::PasswordSummary>, String> {
    run_blocking(move || crate::vault::update(&id, application_name, username, password)).await
}

#[tauri::command]
pub async fn delete_password_entry(
    id: String,
) -> Result<Vec<crate::vault::PasswordSummary>, String> {
    run_blocking(move || crate::vault::delete(&id)).await
}

#[tauri::command]
pub async fn export_password_vault(
    passphrase: String,
    app: AppHandle,
) -> Result<Option<usize>, String> {
    let passphrase = Zeroizing::new(passphrase);
    let app = app.clone();
    run_blocking(move || {
        let Some(path) = app
            .dialog()
            .file()
            .add_filter("加密密码库", &["dnsvault"])
            .set_file_name("moler Passwords.dnsvault")
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = path
            .into_path()
            .map_err(|error| format!("无效的导出路径: {error}"))?;
        crate::vault::export_to_path(path, &passphrase).map(Some)
    })
    .await
}

#[tauri::command]
pub async fn import_password_vault(
    passphrase: String,
    app: AppHandle,
) -> Result<Option<PasswordImportResult>, String> {
    let passphrase = Zeroizing::new(passphrase);
    let app = app.clone();
    run_blocking(move || {
        let Some(path) = app
            .dialog()
            .file()
            .add_filter("加密密码库", &["dnsvault", "json"])
            .set_title("选择加密的密码库")
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = path
            .into_path()
            .map_err(|error| format!("无效的导入路径: {error}"))?;
        let (entries, added) = crate::vault::import_from_path(path, &passphrase)?;
        Ok(Some(PasswordImportResult { entries, added }))
    })
    .await
}
