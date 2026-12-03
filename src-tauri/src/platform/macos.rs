use super::{NetworkService, PortInfo};
use crate::config::DnsSettings;
use std::{
    collections::{BTreeMap, HashMap},
    process::Command,
};

const NETWORKSETUP: &str = "/usr/sbin/networksetup";
const OSASCRIPT: &str = "/usr/bin/osascript";
const LSOF: &str = "/usr/sbin/lsof";

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("无法运行 {program}: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if stderr.is_empty() {
            format!("命令执行失败: {program}")
        } else {
            stderr
        })
    }
}

pub fn list_network_services() -> Result<(Vec<NetworkService>, Option<String>), String> {
    let service_output = run(NETWORKSETUP, &["-listnetworkserviceorder"])?;
    let route_output = run("/sbin/route", &["-n", "get", "default"]).unwrap_or_default();
    let active_device = route_output
        .lines()
        .find_map(|line| line.trim().strip_prefix("interface:"))
        .map(str::trim)
        .unwrap_or_default();

    let mut services = Vec::new();
    let mut current_name: Option<(String, bool)> = None;
    for line in service_output.lines() {
        let line = line.trim();
        if line.starts_with("(Hardware Port:") {
            let Some((name, disabled)) = current_name.take() else {
                continue;
            };
            if let Some(device) = line.split("Device: ").nth(1) {
                let device = device.trim_end_matches(')').trim().to_owned();
                services.push(NetworkService {
                    name,
                    active: !disabled && device == active_device,
                    device,
                });
            }
        } else if let Some(rest) = line.strip_prefix('(') {
            if let Some((index, name)) = rest.split_once(") ") {
                let disabled = index.trim_start().starts_with('*') || name.starts_with('*');
                current_name = Some((name.trim_start_matches('*').trim().to_owned(), disabled));
            }
        }
    }

    if services.is_empty() {
        return Err("未找到可用的 macOS 网络服务".into());
    }

    let selected = services
        .iter()
        .find(|service| service.active)
        .map(|service| service.name.clone());
    Ok((services, selected))
}

pub fn get_dns_settings(service: &str) -> Result<DnsSettings, String> {
    let output = run(NETWORKSETUP, &["-getdnsservers", service])?;
    let addresses: Vec<String> = output
        .lines()
        .map(str::trim)
        .filter_map(|line| line.parse::<std::net::IpAddr>().ok())
        .map(|ip| ip.to_string())
        .collect();
    if addresses.is_empty() {
        Ok(DnsSettings::Automatic)
    } else {
        Ok(DnsSettings::Manual(addresses))
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn applescript_quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn run_as_admin(shell_command: &str) -> Result<(), String> {
    let script = format!(
        "do shell script {} with administrator privileges",
        applescript_quote(shell_command)
    );
    let output = Command::new(OSASCRIPT)
        .args(["-e", &script])
        .output()
        .map_err(|error| format!("无法打开系统授权对话框: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if error.contains("-128") || error.contains("User canceled") || error.contains("用户已取消")
        {
            Err("已取消系统授权".into())
        } else {
            Err(error.trim_start_matches("execution error: ").to_owned())
        }
    }
}

fn apply_dns_command(service: &str, settings: &DnsSettings) -> String {
    let mut command = format!("{NETWORKSETUP} -setdnsservers {}", shell_quote(service));
    match settings {
        DnsSettings::Automatic => command.push_str(" Empty"),
        DnsSettings::Manual(servers) => {
            for server in servers {
                command.push(' ');
                command.push_str(&shell_quote(server));
            }
        }
    }
    command
}

pub fn set_dns_settings_many(settings: &BTreeMap<String, DnsSettings>) -> Result<(), String> {
    let mut commands: Vec<String> = settings
        .iter()
        .map(|(service, dns)| apply_dns_command(service, dns))
        .collect();
    if commands.is_empty() {
        return Err("没有待应用的 DNS 设置".into());
    }
    commands.push("/usr/bin/dscacheutil -flushcache".into());
    commands.push("/usr/bin/killall -HUP mDNSResponder".into());
    run_as_admin(&commands.join(" && "))?;

    for (service, expected) in settings {
        let actual = get_dns_settings(service)?;
        if &actual != expected {
            return Err(format!("{service} DNS 写入后回读不一致"));
        }
    }
    Ok(())
}

fn format_started(year: &str, month: &str, day: &str, time: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS
        .iter()
        .position(|name| *name == month)
        .map_or(0, |index| index + 1);
    let day = day.parse::<u32>().unwrap_or(0);
    let time = time.split(':').take(2).collect::<Vec<_>>().join(":");
    format!("{year}-{month:02}-{day:02} {time}")
}

/// Resolves start time and executable path for the given PIDs in one `ps` call.
fn process_details(pids: &[u32]) -> HashMap<u32, (String, String)> {
    let mut details = HashMap::new();
    if pids.is_empty() {
        return details;
    }
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let Ok(output) = Command::new("/bin/ps")
        .env("LC_ALL", "C")
        .args(["-p", &list, "-o", "pid=,lstart=,comm="])
        .output()
    else {
        return details;
    };
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let mut parts = line.split_whitespace();
        let Some(pid) = parts.next().and_then(|field| field.parse::<u32>().ok()) else {
            continue;
        };
        let (Some(_weekday), Some(month), Some(day), Some(time), Some(year)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        let command = parts.collect::<Vec<_>>().join(" ");
        if command.is_empty() {
            continue;
        }
        details.insert(pid, (format_started(year, month, day, time), command));
    }
    details
}

pub fn list_ports() -> Result<Vec<PortInfo>, String> {
    let output = Command::new(LSOF)
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-iUDP"])
        .output()
        .map_err(|error| format!("无法运行 lsof: {error}"))?;
    if !output.status.success() && output.stdout.is_empty() {
        return Ok(Vec::new());
    }

    let mut ports = BTreeMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 9 {
            continue;
        }
        let Some(pid) = fields[1].parse::<u32>().ok() else {
            continue;
        };
        let Some(protocol_index) = fields
            .iter()
            .position(|field| *field == "TCP" || *field == "UDP")
        else {
            continue;
        };
        let Some(endpoint) = fields.get(protocol_index + 1) else {
            continue;
        };
        if fields
            .get(protocol_index + 2)
            .is_some_and(|state| *state == "(ESTABLISHED)")
        {
            continue;
        }
        let Some((address, port_text)) = endpoint.rsplit_once(':') else {
            continue;
        };
        let Some(port) = port_text.parse::<u16>().ok() else {
            continue;
        };
        let protocol = fields[protocol_index].to_owned();
        let address = address
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let info = PortInfo {
            protocol: protocol.clone(),
            port,
            pid,
            process: fields[0].to_owned(),
            address: if address.is_empty() {
                "*".into()
            } else {
                address
            },
            user: fields[2].to_owned(),
            command: String::new(),
            started: String::new(),
        };
        ports.insert((port, pid, protocol, info.address.clone()), info);
    }

    let mut pids: Vec<u32> = ports.values().map(|info| info.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    let details = process_details(&pids);
    for info in ports.values_mut() {
        let Some((started, command)) = details.get(&info.pid) else {
            continue;
        };
        info.started = started.clone();
        info.command = command.clone();
        if let Some(name) = command.rsplit('/').next().filter(|name| !name.is_empty()) {
            info.process = name.to_owned();
        }
    }

    let mut result: Vec<_> = ports.into_values().collect();
    result.sort_by(|left, right| {
        left.port
            .cmp(&right.port)
            .then(left.protocol.cmp(&right.protocol))
    });
    Ok(result)
}

pub fn terminate_process(pid: u32, port: u16) -> Result<(), String> {
    if pid <= 1 {
        return Err("拒绝终止系统关键进程".into());
    }
    let owns_port = || -> Result<bool, String> {
        Ok(list_ports()?
            .iter()
            .any(|entry| entry.pid == pid && entry.port == port))
    };
    if !owns_port()? {
        return Err("端口占用信息已变化，请刷新后重试".into());
    }

    let pid_text = pid.to_string();
    let output = Command::new("/bin/kill")
        .args(["-TERM", &pid_text])
        .output()
        .map_err(|error| format!("无法终止进程: {error}"))?;
    if output.status.success() {
        return Ok(());
    }

    if !owns_port()? {
        return Err("端口已释放，进程可能已经退出".into());
    }
    run_as_admin(&format!("/bin/kill -TERM {pid}"))
}
