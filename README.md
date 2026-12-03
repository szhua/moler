# moler

**moler** 是一个使用 Rust、Tauri 和 Vue 构建的 macOS 桌面工具，用来切换 DNS、查看本机监听端口，并管理经过加密的账号密码。

## 功能

- 管理 DNS 配置，支持 IPv4 和 IPv6 地址，可应用到一个或多个网络服务。
- 切换前按网络服务保存原设置，并提供恢复入口；更改 DNS 时由 macOS 显示系统授权对话框。
- 从菜单栏快速查看当前 DNS 并切换已有配置。
- 以 JSON 导入或导出 DNS 配置。文件包含 DNS 服务器配置，不包含本机恢复备份。
- 查看 TCP 监听端口和 UDP 端点，搜索端口、地址、进程、用户和 PID；结束进程前会再次确认占用状态。
- 在密码库中新增、编辑、筛选和删除账号；查看密码时使用 macOS 本机身份验证。
- 使用独立口令加密导入或导出密码库。

## 页面预览

### DNS 配置

![moler 的 DNS 配置页面](docs/images/dns-settings.png)

### 端口占用

![moler 的端口占用页面](docs/images/port-usage.png)

### 密码管理

![moler 的密码库页面](docs/images/password-vault.png)

## 支持平台

当前可用的 DNS、端口和密码库系统操作面向 **macOS**。其他平台的界面和 Tauri 构建结构已保留，但 DNS、端口与本机钥匙串操作尚未实现。

## 开始使用

用户可打开项目生成的 `moler.app` 或 `.dmg`。从源码运行需要 Rust stable、Node.js 20 或更新版本，以及 macOS Xcode Command Line Tools。

```sh
npm install
npm run tauri dev
```

常用构建命令：

```sh
# 构建前端
npm run build

# 检查 Rust 代码
cd src-tauri && cargo check

# 打包 macOS 应用和 DMG
cd .. && npm run tauri build
```

更新应用图标时，修改 `src-tauri/icons/source.svg` 后重新生成各平台图标资源：

```sh
npm run tauri -- icon src-tauri/icons/source.svg --output src-tauri/icons
```

## 用户数据

应用为兼容已有安装，继续使用 `DNS Switcher` 作为本机数据目录名称：

```text
~/Library/Application Support/DNS Switcher/
├── switcher.json    # DNS 配置和本机恢复备份
└── passwords.vault  # 加密后的密码库
```

密码库的随机加密密钥保存在 macOS 钥匙串。密码库读取和加密迁移行为见[密码库与安全说明](docs/password-vault.md)。

## 文档

- [用户指南](docs/user-guide.md)：DNS、菜单栏快捷切换、端口和密码库操作。
- [架构说明](docs/architecture.md)：前端、Tauri 命令、Rust 模块和 macOS 系统操作之间的关系。
- [密码库与安全说明](docs/password-vault.md)：本机加密、身份验证和加密文件传输。
- [Tauri 命令参考](docs/tauri-command-reference.md)：前端可调用的 Rust 命令及参数。

## 项目结构

```text
src/                    Vue 页面和样式
src-tauri/src/           Rust 命令、配置存储、平台操作、菜单栏和密码库
src-tauri/icons/         moler 图标源文件和生成资源
docs/                    项目文档与页面截图
```
