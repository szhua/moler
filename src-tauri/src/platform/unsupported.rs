use super::{NetworkService, PortInfo};
use crate::config::DnsSettings;
use std::collections::BTreeMap;

pub fn list_network_services() -> Result<(Vec<NetworkService>, Option<String>), String> {
    Err("当前版本先支持 macOS，Windows 支持将在后续阶段加入".into())
}

pub fn get_dns_settings(_service: &str) -> Result<DnsSettings, String> {
    Err("当前版本先支持 macOS，Windows 支持将在后续阶段加入".into())
}

pub fn set_dns_settings_many(_settings: &BTreeMap<String, DnsSettings>) -> Result<(), String> {
    Err("当前版本先支持 macOS，Windows 支持将在后续阶段加入".into())
}

pub fn list_ports() -> Result<Vec<PortInfo>, String> {
    Err("当前版本先支持 macOS，Windows 支持将在后续阶段加入".into())
}

pub fn terminate_process(_pid: u32, _port: u16) -> Result<(), String> {
    Err("当前版本先支持 macOS，Windows 支持将在后续阶段加入".into())
}
