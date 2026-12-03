use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct NetworkService {
    pub name: String,
    pub device: String,
    pub active: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct PortInfo {
    pub protocol: String,
    pub port: u16,
    pub pid: u32,
    pub process: String,
    pub address: String,
    pub user: String,
    pub command: String,
    pub started: String,
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod unsupported;

#[cfg(target_os = "macos")]
pub use macos::{
    get_dns_settings, list_network_services, list_ports, set_dns_settings_many, terminate_process,
};
#[cfg(not(target_os = "macos"))]
pub use unsupported::{
    get_dns_settings, list_network_services, list_ports, set_dns_settings_many, terminate_process,
};
