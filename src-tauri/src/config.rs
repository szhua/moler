use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, net::IpAddr, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DnsConfig {
    pub name: String,
    pub servers: Vec<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub is_current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "servers", rename_all = "snake_case")]
pub enum DnsSettings {
    Automatic,
    Manual(Vec<String>),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConfigStore {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub configs: Vec<DnsConfig>,
    #[serde(default)]
    pub original: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<BTreeMap<String, DnsSettings>>,
}

impl ConfigStore {
    pub fn load(path: &std::path::Path) -> Result<Self> {
        if !path.exists() {
            let store = Self {
                schema_version: 1,
                configs: default_configs(),
                ..Self::default()
            };
            store.save(path)?;
            return Ok(store);
        }

        let contents =
            fs::read_to_string(path).with_context(|| format!("读取 {} 失败", path.display()))?;
        let mut store: Self = serde_json::from_str(&contents)
            .with_context(|| format!("解析 {} 失败", path.display()))?;
        if store.schema_version < 1 {
            let existing_names: std::collections::HashSet<String> = store
                .configs
                .iter()
                .map(|config| config.name.to_lowercase())
                .collect();
            store.configs.extend(
                default_configs()
                    .into_iter()
                    .filter(|config| !existing_names.contains(&config.name.to_lowercase())),
            );
            store.schema_version = 1;
            store.save(path)?;
        }
        Ok(store)
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        let parent = path.parent().context("配置路径缺少父目录")?;
        fs::create_dir_all(parent).with_context(|| format!("创建 {} 失败", parent.display()))?;
        let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let contents = serde_json::to_vec_pretty(self)?;
        fs::write(&temporary, contents)
            .with_context(|| format!("写入 {} 失败", temporary.display()))?;
        if let Err(error) = fs::rename(&temporary, path) {
            let _ = fs::remove_file(&temporary);
            return Err(error).with_context(|| format!("替换 {} 失败", path.display()));
        }
        Ok(())
    }

    pub fn import(&mut self, imported: ConfigStore) -> usize {
        let mut added = 0;
        for mut config in imported.configs {
            let duplicate = self
                .configs
                .iter()
                .any(|existing| existing.name.eq_ignore_ascii_case(&config.name));
            if !duplicate {
                config.is_current = false;
                if config.is_default && self.configs.iter().any(|existing| existing.is_default) {
                    config.is_default = false;
                }
                self.configs.push(config);
                added += 1;
            }
        }
        if self.original.is_none() {
            self.original = imported.original;
        }
        added
    }
}

fn default_configs() -> Vec<DnsConfig> {
    vec![
        DnsConfig {
            name: "inspur".into(),
            servers: vec!["10.100.1.58".into(), "10.100.1.80".into()],
            is_default: true,
            is_current: false,
        },
        DnsConfig {
            name: "local".into(),
            servers: vec!["223.5.5.5".into()],
            is_default: false,
            is_current: false,
        },
        DnsConfig {
            name: "app".into(),
            servers: vec!["8.8.8.8".into(), "114.114.114.114".into()],
            is_default: false,
            is_current: false,
        },
        DnsConfig {
            name: "通".into(),
            servers: vec!["114.114.115.115".into(), "10.100.1.58".into()],
            is_default: false,
            is_current: false,
        },
    ]
}

pub fn config_path() -> Result<PathBuf> {
    let mut path = dirs::config_dir().context("无法确定用户配置目录")?;
    path.push("DNS Switcher");
    path.push("switcher.json");
    Ok(path)
}

pub fn validate_servers(servers: &[String]) -> Result<Vec<String>, String> {
    let normalized = servers
        .iter()
        .map(|server| server.trim())
        .filter(|server| !server.is_empty())
        .map(|server| {
            server
                .parse::<IpAddr>()
                .map(|ip| ip.to_string())
                .map_err(|_| format!("无效的 DNS 地址: {server}"))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;

    if normalized.is_empty() {
        return Err("至少需要一个 DNS 地址".into());
    }
    Ok(normalized)
}
