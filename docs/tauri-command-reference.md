# Tauri 命令参考

Vue 页面使用 `@tauri-apps/api/core` 的 `invoke` 调用以下 Rust 命令。调用参数使用 camelCase 命名。

## DNS 配置与系统状态

| 命令 | 参数 | 说明 |
| --- | --- | --- |
| `get_bootstrap` | 无 | 返回 DNS 配置、网络服务、当前 DNS、默认服务和错误状态。 |
| `save_config` | `name`, `servers` | 新增配置；服务器必须是有效 IP 地址。 |
| `update_config` | `name`, `newName`, `servers` | 修改配置名称和地址列表。 |
| `delete_config` | `name` | 删除同名配置。 |
| `switch_dns` | `name`, `services` | 把配置应用到指定网络服务，必要时请求 macOS 管理员授权。 |
| `restore_dns` | 无 | 恢复当前仍可用网络服务的本机备份。 |
| `import_dns_configs` | 无 | 打开文件选择器，导入并合并 DNS JSON；返回 `[ConfigStore, addedCount]` 或 `null`（取消）。 |
| `export_dns_configs` | 无 | 打开保存对话框，导出便携 DNS JSON；返回导出数量或 `null`（取消）。 |

`ConfigStore` 保存的 DNS 配置结构示例：

```json
{
  "schema_version": 1,
  "configs": [
    {
      "name": "Cloudflare",
      "servers": ["1.1.1.1", "1.0.0.1"],
      "is_default": false,
      "is_current": false
    }
  ],
  "original": null
}
```

JSON 导入最多接受 500 个配置、文件最大 2 MB。名称长度为 1 到 50 个字符；重复名称或无效服务器地址会被拒绝。与本机同名的配置会跳过。

## 端口

| 命令 | 参数 | 说明 |
| --- | --- | --- |
| `list_ports` | 无 | 列出 TCP 监听端口和 UDP 端点。 |
| `terminate_process` | `pid`, `port` | 重新验证目标占用后结束进程；权限不足时请求系统授权。 |

端口结果包含 `protocol`、`port`、`pid`、`process`、`address`、`user`、`command`（可执行文件路径）和 `started`（进程启动时间）。

## 密码库

| 命令 | 参数 | 说明 |
| --- | --- | --- |
| `list_password_entries` | 无 | 返回条目 ID、应用名称和用户名，不返回密码正文。 |
| `reveal_password` | `id` | 通过本机身份验证后返回对应密码。 |
| `add_password_entry` | `applicationName`, `username`, `password` | 新增一条加密密码记录。 |
| `update_password_entry` | `id`, `applicationName`, `username`, `password` | 修改元信息；`password: null` 表示保留原密码。 |
| `delete_password_entry` | `id` | 删除对应条目。 |
| `export_password_vault` | `passphrase` | 通过保存对话框写出加密 `.dnsvault` 文件，返回条目数量或 `null`。 |
| `import_password_vault` | `passphrase` | 选择加密文件并合并记录，返回 `{ entries, added }` 或 `null`。 |

密码摘要使用 `id`、`applicationName`、`username` 字段。密码内容只在显式调用 `reveal_password` 时返回。
