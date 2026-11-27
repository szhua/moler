# 架构说明

本文解释 moler 如何把 Vue 页面操作连接到 Rust 命令和 macOS 系统服务。

## 组件关系

```mermaid
flowchart LR
    UI[Vue 页面与样式] -->|Tauri invoke / event| IPC[Tauri 命令层]
    IPC --> CFG[DNS 配置存储]
    IPC --> MAC[macOS 平台操作]
    IPC --> VAULT[加密密码库]
    MAC --> SYS[networksetup / route / lsof / kill]
    VAULT --> KC[macOS 钥匙串与 LocalAuthentication]
    IPC --> TRAY[菜单栏快捷菜单]
    TRAY --> MAC
```

前端通过 Tauri IPC 调用 Rust 命令，不启动供页面访问的本地 HTTP API。耗时的文件、系统命令和密码库操作在 Tauri 的 blocking worker 中执行，避免阻塞前端命令循环。

## 启动过程

1. Tauri 根据 `dirs::config_dir()` 定位 `~/Library/Application Support/DNS Switcher/switcher.json`。
2. `ConfigStore::load` 读取配置；首次启动会写入内置 DNS 配置。
3. App State 保存配置和配置路径，菜单栏图标及快捷菜单随应用启动。
4. Vue 页面调用 `get_bootstrap` 获取网络服务、当前 DNS 和配置；随后定时刷新状态。

关闭窗口会隐藏窗口，菜单栏应用继续运行。菜单栏选择配置时由 Rust 直接执行切换，并发出结果事件通知页面。

## DNS 配置与切换

DNS 配置存储模型位于 `src-tauri/src/config.rs`。服务器地址在新增、编辑和 JSON 导入时统一解析为 IPv4 或 IPv6 地址；空地址和无效 IP 不会被接受。

macOS 平台实现位于 `src-tauri/src/platform/macos.rs`：

- 使用 `networksetup -listnetworkserviceorder` 查询服务，使用 `route -n get default` 判断默认路由接口。
- 使用 `networksetup -getdnsservers` 读取解析器；没有显式服务器时记为自动获取。
- 修改前读取被选服务当前设置并写入恢复备份。系统授权由 AppleScript 的管理员授权对话框处理。
- 批量写入后刷新 DNS 缓存，再逐个回读检查。如果写入失败，会尝试将服务恢复到操作前状态。
- 成功切换后，将该配置标记为默认配置，供菜单栏和界面展示。

DNS JSON 导入与导出仅处理可移植的 `configs` 列表。本机 `original` 和 `backup` 数据不会随 DNS 配置文件迁移。

## 端口查询

端口查询通过 `lsof -nP -iTCP -sTCP:LISTEN -iUDP` 获取 TCP 监听项和 UDP 端点。结束进程前，Rust 会重新核对 PID 和端口是否仍对应同一项，再发送 `SIGTERM`；权限不足时由 macOS 请求管理员授权。

## 密码库

密码库实现位于 `src-tauri/src/vault.rs`。前端只收到列表所需的应用名称、用户名和条目 ID；查看秘密时单独调用 `reveal_password`。关于本机身份验证、加密算法和加密文件格式，请阅读[密码库与安全说明](password-vault.md)。

## 代码地图

| 路径 | 职责 |
| --- | --- |
| `src/App.vue` | 页面状态、交互、Tauri 命令调用和对话框 |
| `src/style.css` | 深色主题、布局、组件及响应式样式 |
| `src-tauri/src/commands.rs` | Vue 可调用的 Tauri 命令与阻塞任务封装 |
| `src-tauri/src/config.rs` | DNS 配置数据模型、JSON 读写、IP 校验和默认配置 |
| `src-tauri/src/platform/macos.rs` | macOS 网络服务、DNS、监听端口和进程操作 |
| `src-tauri/src/platform/unsupported.rs` | 尚未实现平台的明确错误响应 |
| `src-tauri/src/tray.rs` | 菜单栏图标、快捷菜单和切换事件 |
| `src-tauri/src/vault.rs` | 密码库密钥、加密存储和加密导入导出 |
| `src-tauri/tauri.conf.json` | 应用名称、窗口、CSP、图标和打包目标 |
