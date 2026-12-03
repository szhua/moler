<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  Activity, ArrowDownToLine, ArrowLeftRight, ArrowUpFromLine, Check, ChevronDown,
  CircleAlert, CircleCheck, Copy, Database, Eye, EyeOff, KeyRound, LoaderCircle,
  LockKeyhole, Minus, Pencil, Plus, RotateCw, Search, Server, ShieldCheck, Trash2, Wifi, X,
} from 'lucide-vue-next'
import { listen } from '@tauri-apps/api/event'
import { getVersion } from '@tauri-apps/api/app'

type DnsConfig = { name: string; servers: string[]; is_default: boolean; is_current: boolean }
type NetworkService = { name: string; device: string; active: boolean }
type PortInfo = { protocol: string; port: number; pid: number; process: string; address: string; user: string; command: string; started: string }
type Bootstrap = {
  configs: DnsConfig[]
  services: NetworkService[]
  selectedService: string | null
  currentDns: string[]
  backupServices: string[]
  serviceError: string | null
}
type ConfigStore = { configs: DnsConfig[]; original: string[] | null; backup?: Record<string, unknown> }
type PasswordSummary = { id: string; applicationName: string; username: string }

const activeTab = ref<'dns' | 'ports' | 'passwords'>('dns')
const appVersion = ref('')
const booting = ref(true)
const busy = ref(false)
const loadingPorts = ref(false)
const configs = ref<DnsConfig[]>([])
const services = ref<NetworkService[]>([])
const selectedServices = ref<string[]>([])
const selectedService = ref<string | null>(null)
const currentDns = ref<string[]>([])
const backupServices = ref<string[]>([])
const serviceError = ref<string | null>(null)
const ports = ref<PortInfo[]>([])
const search = ref('')
const configEditorOpen = ref(false)
const configTransferBusy = ref(false)
const editingConfigName = ref<string | null>(null)
const draftName = ref('')
const draftServers = ref<string[]>([''])
const toast = ref<{ message: string; tone: 'success' | 'error' } | null>(null)
const deleteTarget = ref<DnsConfig | null>(null)
const terminateTarget = ref<PortInfo | null>(null)
const passwordEntries = ref<PasswordSummary[]>([])
const passwordSearch = ref('')
const passwordLoading = ref(false)
const passwordLoadError = ref<string | null>(null)
const passwordBusy = ref(false)
const revealingPasswordId = ref<string | null>(null)
const passwordEditorOpen = ref(false)
const editingPasswordId = ref<string | null>(null)
const passwordDraftApplication = ref('')
const passwordDraftUsername = ref('')
const passwordDraftSecret = ref('')
const passwordDeleteTarget = ref<PasswordSummary | null>(null)
const revealedPasswords = ref<Record<string, string>>({})
const vaultDialogMode = ref<'import' | 'export' | null>(null)
const vaultPassphrase = ref('')
const vaultPassphraseConfirm = ref('')
let toastTimer: number | undefined
let pollTimer: number | undefined
let unlistenTrayNotice: (() => void) | undefined
const revealTimers = new Map<string, number>()
let servicesInitialized = false
let selectionManuallyChanged = false

const selectedServiceLabel = computed(() => {
  if (selectedServices.value.length === 1) return selectedServices.value[0]
  return `${selectedServices.value.length} 个网络服务`
})
const filteredPorts = computed(() => {
  const query = search.value.trim().toLowerCase()
  if (!query) return ports.value
  return ports.value.filter((port) =>
    [port.port, port.protocol, port.address, port.process, port.pid, port.user, port.command, port.started].join(' ').toLowerCase().includes(query),
  )
})
const filteredPasswordEntries = computed(() => {
  const query = passwordSearch.value.trim().toLocaleLowerCase()
  if (!query) return passwordEntries.value
  return passwordEntries.value.filter((entry) =>
    `${entry.applicationName} ${entry.username}`.toLocaleLowerCase().includes(query),
  )
})
const savedBackup = computed(() => backupServices.value.length > 0)

function notify(message: string, tone: 'success' | 'error' = 'success') {
  toast.value = { message, tone }
  window.clearTimeout(toastTimer)
  toastTimer = window.setTimeout(() => (toast.value = null), 3600)
}

function applyBootstrap(data: Bootstrap) {
  configs.value = data.configs
  services.value = data.services
  selectedService.value = data.selectedService
  currentDns.value = data.currentDns
  backupServices.value = data.backupServices
  serviceError.value = data.serviceError
  const available = new Set(data.services.map((service) => service.name))
  const stillSelected = selectedServices.value.filter((name) => available.has(name))
  if (!servicesInitialized || (!selectionManuallyChanged && stillSelected.length === 0)) {
    selectedServices.value = data.selectedService ? [data.selectedService] : []
  } else {
    selectedServices.value = stillSelected
  }
  servicesInitialized = true
}

async function refreshState(silent = false) {
  try {
    const data = await invoke<Bootstrap>('get_bootstrap')
    applyBootstrap(data)
    if (!silent) notify('DNS 状态已更新')
  } catch (error) {
    if (!silent) notify(String(error), 'error')
  }
}

async function refreshPorts(silent = false) {
  loadingPorts.value = true
  try {
    ports.value = await invoke<PortInfo[]>('list_ports')
    if (!silent) notify(`已读取 ${ports.value.length} 个监听端口`)
  } catch (error) {
    if (!silent) notify(String(error), 'error')
  } finally {
    loadingPorts.value = false
  }
}

async function refreshAll(silent = false) {
  await Promise.all([refreshState(silent), refreshPorts(silent)])
}

onMounted(async () => {
  try {
    appVersion.value = await getVersion()
  } catch {
    appVersion.value = '未知'
  }
  try {
    unlistenTrayNotice = await listen<{ success: boolean; message: string }>(
      'tray-switch-result',
      ({ payload }) => notify(payload.message, payload.success ? 'success' : 'error'),
    )
    await refreshAll(true)
    pollTimer = window.setInterval(() => {
      if (!busy.value && !loadingPorts.value) void refreshAll(true)
    }, 5000)
  } finally {
    booting.value = false
  }
})
onUnmounted(() => {
  window.clearInterval(pollTimer)
  window.clearTimeout(toastTimer)
  unlistenTrayNotice?.()
  clearRevealedPasswords()
})

function navigateTab(tab: 'dns' | 'ports' | 'passwords') {
  if (tab === activeTab.value) return
  if (activeTab.value === 'passwords') clearRevealedPasswords()
  activeTab.value = tab
  if (tab === 'passwords') void loadPasswordEntries()
}

async function loadPasswordEntries() {
  passwordLoading.value = true
  try {
    passwordEntries.value = await invoke<PasswordSummary[]>('list_password_entries')
    passwordLoadError.value = null
  } catch (error) {
    passwordLoadError.value = String(error)
    notify(String(error), 'error')
  } finally {
    passwordLoading.value = false
  }
}

function clearRevealedPasswords() {
  for (const timer of revealTimers.values()) window.clearTimeout(timer)
  revealTimers.clear()
  revealedPasswords.value = {}
}

async function togglePasswordVisibility(entry: PasswordSummary) {
  if (revealedPasswords.value[entry.id]) {
    window.clearTimeout(revealTimers.get(entry.id))
    revealTimers.delete(entry.id)
    delete revealedPasswords.value[entry.id]
    return
  }

  passwordBusy.value = true
  revealingPasswordId.value = entry.id
  try {
    const password = await invoke<string>('reveal_password', { id: entry.id })
    revealedPasswords.value[entry.id] = password
    revealTimers.set(entry.id, window.setTimeout(() => {
      delete revealedPasswords.value[entry.id]
      revealTimers.delete(entry.id)
    }, 20000))
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    passwordBusy.value = false
    revealingPasswordId.value = null
  }
}

function openNewPasswordEditor() {
  editingPasswordId.value = null
  passwordDraftApplication.value = ''
  passwordDraftUsername.value = ''
  passwordDraftSecret.value = ''
  passwordEditorOpen.value = true
}

function openEditPasswordEditor(entry: PasswordSummary) {
  editingPasswordId.value = entry.id
  passwordDraftApplication.value = entry.applicationName
  passwordDraftUsername.value = entry.username
  passwordDraftSecret.value = ''
  passwordEditorOpen.value = true
}

function closePasswordEditor() {
  passwordEditorOpen.value = false
  editingPasswordId.value = null
  passwordDraftApplication.value = ''
  passwordDraftUsername.value = ''
  passwordDraftSecret.value = ''
}

async function savePasswordEntry() {
  passwordBusy.value = true
  try {
    const id = editingPasswordId.value
    passwordEntries.value = id
      ? await invoke<PasswordSummary[]>('update_password_entry', {
          id,
          applicationName: passwordDraftApplication.value,
          username: passwordDraftUsername.value,
          password: passwordDraftSecret.value || null,
        })
      : await invoke<PasswordSummary[]>('add_password_entry', {
          applicationName: passwordDraftApplication.value,
          username: passwordDraftUsername.value,
          password: passwordDraftSecret.value,
        })
    passwordLoadError.value = null
    closePasswordEditor()
    notify(id ? '密码条目已更新' : '密码条目已保存')
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    passwordBusy.value = false
  }
}

async function deletePasswordEntry() {
  const target = passwordDeleteTarget.value
  if (!target) return
  passwordBusy.value = true
  try {
    passwordEntries.value = await invoke<PasswordSummary[]>('delete_password_entry', { id: target.id })
    passwordLoadError.value = null
    delete revealedPasswords.value[target.id]
    window.clearTimeout(revealTimers.get(target.id))
    revealTimers.delete(target.id)
    passwordDeleteTarget.value = null
    notify(`已删除 ${target.applicationName} 的密码条目`)
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    passwordBusy.value = false
  }
}

function openVaultDialog(mode: 'import' | 'export') {
  vaultDialogMode.value = mode
  vaultPassphrase.value = ''
  vaultPassphraseConfirm.value = ''
}

function closeVaultDialog() {
  vaultDialogMode.value = null
  vaultPassphrase.value = ''
  vaultPassphraseConfirm.value = ''
}

async function transferVault() {
  if (vaultDialogMode.value === 'export' && vaultPassphrase.value !== vaultPassphraseConfirm.value) {
    notify('两次输入的加密口令不一致', 'error')
    return
  }
  passwordBusy.value = true
  try {
    if (vaultDialogMode.value === 'export') {
      const count = await invoke<number | null>('export_password_vault', { passphrase: vaultPassphrase.value })
      if (count === null) return
      notify(`已加密导出 ${count} 条密码`)
    } else {
      const result = await invoke<{ entries: PasswordSummary[]; added: number } | null>(
        'import_password_vault',
        { passphrase: vaultPassphrase.value },
      )
      if (!result) return
      passwordEntries.value = result.entries
      passwordLoadError.value = null
      notify(`已加密导入 ${result.added} 条新密码`)
    }
    closeVaultDialog()
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    passwordBusy.value = false
  }
}

function toggleService(name: string) {
  selectionManuallyChanged = true
  selectedServices.value = selectedServices.value.includes(name)
    ? selectedServices.value.filter((service) => service !== name)
    : [...selectedServices.value, name]
}

function selectAllServices() {
  selectionManuallyChanged = true
  selectedServices.value = services.value.map((service) => service.name)
}

async function switchDns(config: DnsConfig) {
  if (selectedServices.value.length === 0) {
    notify('请先选择一个网络服务', 'error')
    return
  }
  busy.value = true
  try {
    const store = await invoke<ConfigStore>('switch_dns', {
      name: config.name,
      services: selectedServices.value,
    })
    configs.value = store.configs
    await refreshState(true)
    notify(`已切换到 ${config.name}`)
  } catch (error) {
    notify(String(error), 'error')
    await refreshState(true)
  } finally {
    busy.value = false
  }
}

async function restoreDns() {
  busy.value = true
  try {
    const store = await invoke<ConfigStore>('restore_dns')
    await refreshState(true)
    notify(store.backup && Object.keys(store.backup).length
      ? '已恢复当前可用网络服务，其他服务的备份仍保留'
      : '已恢复切换前的 DNS 设置')
  } catch (error) {
    notify(String(error), 'error')
    await refreshState(true)
  } finally {
    busy.value = false
  }
}

function openNewConfig() {
  editingConfigName.value = null
  draftName.value = ''
  draftServers.value = ['']
  configEditorOpen.value = true
}

function openEditConfig(config: DnsConfig) {
  editingConfigName.value = config.name
  draftName.value = config.name
  draftServers.value = config.servers.length ? [...config.servers] : ['']
  configEditorOpen.value = true
}

function closeConfigEditor() {
  configEditorOpen.value = false
  editingConfigName.value = null
  draftName.value = ''
  draftServers.value = ['']
}

function addServerRow() {
  draftServers.value.push('')
}

function removeServerRow(index: number) {
  if (draftServers.value.length === 1) {
    draftServers.value[0] = ''
    return
  }
  draftServers.value.splice(index, 1)
}

async function saveConfig() {
  busy.value = true
  try {
    const servers = draftServers.value.map((server) => server.trim()).filter(Boolean)
    const updating = editingConfigName.value !== null
    const store = updating
      ? await invoke<ConfigStore>('update_config', {
          name: editingConfigName.value,
          newName: draftName.value,
          servers,
        })
      : await invoke<ConfigStore>('save_config', { name: draftName.value, servers })
    configs.value = store.configs
    closeConfigEditor()
    notify(updating ? 'DNS 配置已更新' : 'DNS 配置已保存')
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    busy.value = false
  }
}

async function deleteConfig() {
  if (!deleteTarget.value) return
  busy.value = true
  try {
    const store = await invoke<ConfigStore>('delete_config', { name: deleteTarget.value.name })
    configs.value = store.configs
    notify(`已删除 ${deleteTarget.value.name}`)
    deleteTarget.value = null
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    busy.value = false
  }
}

async function importConfig() {
  configTransferBusy.value = true
  try {
    const result = await invoke<[ConfigStore, number] | null>('import_dns_configs')
    if (!result) return
    configs.value = result[0].configs
    notify(`已导入 ${result[1]} 个配置`)
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    configTransferBusy.value = false
  }
}

async function exportConfig() {
  configTransferBusy.value = true
  try {
    const count = await invoke<number | null>('export_dns_configs')
    if (count !== null) notify(`已导出 ${count} 个 DNS 配置 JSON`)
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    configTransferBusy.value = false
  }
}

async function terminateProcess() {
  const target = terminateTarget.value
  if (!target) return
  busy.value = true
  try {
    await invoke('terminate_process', { pid: target.pid, port: target.port })
    terminateTarget.value = null
    await refreshPorts(true)
    notify(`端口 ${target.port} 的进程已结束`)
  } catch (error) {
    notify(String(error), 'error')
  } finally {
    busy.value = false
  }
}

async function copyText(value: string) {
  try {
    await navigator.clipboard.writeText(value)
    notify('已复制到剪贴板')
  } catch {
    notify('无法访问剪贴板', 'error')
  }
}

function handleShortcut(event: KeyboardEvent) {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'f') {
    event.preventDefault()
    if (activeTab.value === 'passwords') {
      window.setTimeout(() => document.querySelector<HTMLInputElement>('.password-search-field input')?.focus(), 0)
    } else {
      navigateTab('ports')
      window.setTimeout(() => document.querySelector<HTMLInputElement>('.search-field input')?.focus(), 0)
    }
  }
}
window.addEventListener('keydown', handleShortcut)
onUnmounted(() => window.removeEventListener('keydown', handleShortcut))
</script>

<template>
  <main class="app-shell">
    <header class="topbar">
      <div class="brand">
        <span class="brand-mark">
          <svg viewBox="0 0 40 40" aria-hidden="true">
            <path d="M6 32V18a7 7 0 0 1 14 0v14V18a7 7 0 0 1 14 0v14" />
            <circle cx="13" cy="11" r="2" />
            <circle cx="27" cy="11" r="2" />
          </svg>
        </span>
        <span class="brand-name">moler</span>
      </div>
      <nav class="primary-nav" aria-label="主导航">
        <button :class="['nav-item', { active: activeTab === 'dns' }]" @click="navigateTab('dns')">
          <Database :size="15" /> DNS
        </button>
        <button :class="['nav-item', { active: activeTab === 'ports' }]" @click="navigateTab('ports')">
          <Activity :size="15" /> 端口
        </button>
        <button :class="['nav-item', { active: activeTab === 'passwords' }]" @click="navigateTab('passwords')">
          <KeyRound :size="15" /> 密码库
        </button>
      </nav>
      <div class="topbar-actions">
        <span class="platform-badge"><span class="live-dot"></span> macOS</span>
        <button class="icon-button" title="刷新" :disabled="busy || booting || passwordLoading" @click="activeTab === 'passwords' ? loadPasswordEntries() : refreshAll()">
          <RotateCw :size="15" :class="{ spinning: booting || busy || passwordLoading }" />
        </button>
      </div>
    </header>

    <div v-if="booting" class="loading-screen">
      <LoaderCircle :size="20" class="spinning" />
      <span>正在读取网络状态</span>
    </div>

    <section v-else-if="activeTab === 'dns'" class="page dns-page">
      <div class="page-heading">
        <div>
          <p class="eyebrow">NETWORK SETTINGS</p>
          <h1>DNS 配置</h1>
          <p class="subtitle">查看当前解析器，切换或恢复网络服务的 DNS。</p>
        </div>
      </div>

      <section class="current-panel" aria-label="当前 DNS">
        <div class="current-main">
          <div class="current-label">
            <span class="current-icon"><Wifi :size="18" /></span>
            <span class="current-copy"><strong>当前 DNS</strong><small>系统当前使用的 DNS 服务器</small></span>
          </div>
          <div v-if="currentDns.length" class="dns-addresses">
            <button v-for="address in currentDns" :key="address" class="address-chip" @click="copyText(address)">
              {{ address }} <Copy :size="12" />
            </button>
          </div>
          <div v-else-if="serviceError" class="automatic-state">暂时无法读取 DNS <span>网络服务不可用</span></div>
          <div v-else class="automatic-state">自动获取 <span>由网络分配</span></div>
        </div>
        <div class="current-side">
          <span class="service-caption">作用于 {{ selectedServiceLabel }}</span>
          <button v-if="savedBackup" class="button restore-button" :disabled="busy" @click="restoreDns">
            <RotateCw :size="14" /> 恢复原设置
          </button>
          <span v-else class="backup-caption"><ShieldCheck :size="13" /> 首次切换前自动备份</span>
        </div>
      </section>

      <div class="section-heading service-heading">
        <div>
          <h2>网络服务</h2>
          <p v-if="serviceError" class="service-warning">{{ serviceError }}；DNS 配置仍可查看，网络服务恢复后即可应用。</p>
          <p v-else>选择要应用 DNS 的服务。切换前会单独保存每个服务的原设置。</p>
        </div>
        <button class="text-button" @click="selectAllServices">全选</button>
      </div>
      <div class="service-list">
        <label v-for="service in services" :key="service.name" class="service-row">
          <input
            type="checkbox"
            :checked="selectedServices.includes(service.name)"
            @change="toggleService(service.name)"
          />
          <span class="service-check"><Check :size="12" /></span>
          <span class="service-copy">
            <span class="service-name">{{ service.name }}<span v-if="service.active" class="active-tag">默认路由</span></span>
            <span class="service-device">{{ service.device }}</span>
          </span>
          <span v-if="backupServices.includes(service.name)" class="saved-tag">已备份</span>
          <ChevronDown :size="14" class="service-chevron" />
        </label>
      </div>

      <div class="section-heading config-heading">
        <div>
          <h2>DNS 配置</h2>
          <p>选择一个配置应用到已勾选的网络服务。</p>
        </div>
        <div class="config-heading-actions">
          <span class="count-label">{{ configs.length }} 个配置</span>
          <div class="config-transfer-actions">
            <button class="button secondary" :disabled="busy || configTransferBusy" @click="importConfig">
              <ArrowDownToLine :size="14" /> 导入 JSON
            </button>
            <button class="button secondary" :disabled="busy || configTransferBusy" @click="exportConfig">
              <ArrowUpFromLine :size="14" /> 导出 JSON
            </button>
          </div>
          <button class="button add-trigger" :disabled="busy || configTransferBusy" @click="openNewConfig">
            <Plus :size="15" /> 添加配置
          </button>
        </div>
      </div>
      <div class="config-list">
        <article v-for="config in configs" :key="config.name" :class="['config-card', { current: config.is_current, default: config.is_default }]">
          <div class="config-card-head">
            <span class="config-status"><CircleCheck v-if="config.is_current" :size="16" /><span v-else class="status-ring"></span></span>
            <div class="config-details">
              <div class="config-title">
                <span>{{ config.name }}</span>
                <span v-if="config.is_current" class="current-tag">当前使用</span>
                <span v-else-if="config.is_default" class="default-tag">默认配置</span>
              </div>
              <div class="config-servers">
                <span v-for="server in config.servers" :key="server" class="server-chip"><Server :size="12" />{{ server }}</span>
              </div>
            </div>
            <div class="config-actions">
              <button class="icon-button edit-button" title="编辑配置" :disabled="busy" @click="openEditConfig(config)"><Pencil :size="15" /></button>
              <button class="icon-button remove-button" title="删除配置" :disabled="busy" @click="deleteTarget = config"><Trash2 :size="15" /></button>
            </div>
          </div>
          <button class="button apply-button" :disabled="busy || selectedServices.length === 0" @click="switchDns(config)">
            <LoaderCircle v-if="busy" :size="14" class="spinning" />
            <template v-else><ArrowLeftRight :size="14" /> 使用此配置</template>
          </button>
        </article>
        <div v-if="configs.length === 0" class="empty-state">
          <Database :size="18" />
          <span>还没有 DNS 配置，添加一组常用解析器即可开始。</span>
        </div>
      </div>

    </section>

    <section v-else-if="activeTab === 'ports'" class="page ports-page">
      <div class="page-heading">
        <div>
          <p class="eyebrow">LOCAL DEVELOPMENT</p>
          <h1>端口占用</h1>
          <p class="subtitle">查看正在监听的 TCP 与 UDP 端口。</p>
        </div>
        <button class="button secondary" :disabled="loadingPorts" @click="refreshPorts()">
          <RotateCw :size="15" :class="{ spinning: loadingPorts }" /> 刷新列表
        </button>
      </div>
      <div class="port-toolbar">
        <label class="search-field">
          <Search :size="15" />
          <input v-model="search" placeholder="搜索端口、进程、用户、路径或 PID" aria-label="搜索端口" />
          <button v-if="search" class="clear-search" type="button" title="清除搜索" @click="search = ''"><X :size="13" /></button>
          <kbd>⌘ F</kbd>
        </label>
        <span class="count-label">{{ filteredPorts.length }} 个监听项</span>
      </div>
      <div class="port-table-wrap">
        <table class="port-table">
          <thead><tr><th>协议</th><th>本地地址</th><th>端口</th><th>进程</th><th>用户</th><th>PID</th><th>启动时间</th><th></th></tr></thead>
          <tbody>
            <tr v-for="(port, index) in filteredPorts" :key="`${port.pid}-${port.protocol}-${port.port}-${port.address}-${index}`">
              <td><span :class="['protocol-pill', port.protocol.toLowerCase()]">{{ port.protocol }}</span></td>
              <td class="mono address-cell">{{ port.address }}</td>
              <td class="mono port-cell">{{ port.port }}</td>
              <td class="process-cell" :title="port.command"><Server :size="14" />{{ port.process }}</td>
              <td class="user-cell" :title="port.user">{{ port.user || '—' }}</td>
              <td class="mono pid-cell">{{ port.pid }}</td>
              <td class="mono started-cell">{{ port.started || '—' }}</td>
              <td class="row-action"><button class="icon-button terminate-button" title="结束进程" @click="terminateTarget = port"><X :size="15" /></button></td>
            </tr>
          </tbody>
        </table>
        <div v-if="filteredPorts.length === 0" class="empty-state port-empty">
          <Activity :size="18" />
          <span>{{ ports.length ? '没有匹配的监听端口。' : '当前未发现监听端口。' }}</span>
        </div>
      </div>
      <p class="port-footnote"><CircleAlert :size="13" /> 结束进程前会再次确认端口归属，并向系统请求必要权限。</p>
    </section>

    <section v-else class="page password-page">
      <div class="page-heading">
        <div>
          <p class="eyebrow">SECURE VAULT</p>
          <h1>密码管理</h1>
          <p class="subtitle">集中保存应用名称、用户名和密码，并通过 macOS 本机认证查看。</p>
        </div>
        <button class="button add-trigger" :disabled="passwordBusy" @click="openNewPasswordEditor">
          <Plus :size="15" /> 添加密码
        </button>
      </div>

      <div class="vault-toolbar">
        <label class="search-field password-search-field">
          <Search :size="15" />
          <input v-model="passwordSearch" placeholder="快速筛选应用名称或用户名" aria-label="筛选密码条目" />
          <button v-if="passwordSearch" class="clear-search" type="button" title="清除筛选" @click="passwordSearch = ''"><X :size="13" /></button>
          <kbd>⌘ F</kbd>
        </label>
        <span class="count-label">{{ filteredPasswordEntries.length }} / {{ passwordEntries.length }} 条</span>
      </div>

      <div class="vault-actions">
        <button class="button secondary" :disabled="passwordBusy" @click="openVaultDialog('import')">
          <ArrowDownToLine :size="14" /> 加密导入
        </button>
        <button class="button secondary" :disabled="passwordBusy || passwordEntries.length === 0" @click="openVaultDialog('export')">
          <ArrowUpFromLine :size="14" /> 加密导出
        </button>
      </div>

      <div class="vault-security-note">
        <LockKeyhole :size="15" />
        <span>密码库在本机加密保存；查看密码时使用 macOS 本机认证（Touch ID 或登录密码）。</span>
      </div>

      <div v-if="passwordLoading" class="vault-loading">
        <LoaderCircle :size="18" class="spinning" /> 正在验证并读取密码库
      </div>
      <div v-else-if="passwordLoadError" class="vault-loading vault-load-error">
        <CircleAlert :size="18" />
        <span>密码库尚未解锁。{{ passwordLoadError }}</span>
        <button class="button secondary" @click="loadPasswordEntries">重新验证</button>
      </div>
      <div v-else class="password-entry-list">
        <article v-for="entry in filteredPasswordEntries" :key="entry.id" class="password-entry-card">
          <div class="password-entry-heading">
            <span class="password-entry-icon"><KeyRound :size="16" /></span>
            <div class="password-entry-identity">
              <h2>{{ entry.applicationName }}</h2>
              <p>{{ entry.username }}</p>
            </div>
            <div class="config-actions">
              <button class="icon-button edit-button" title="编辑条目" :disabled="passwordBusy" @click="openEditPasswordEditor(entry)"><Pencil :size="15" /></button>
              <button class="icon-button remove-button" title="删除条目" :disabled="passwordBusy" @click="passwordDeleteTarget = entry"><Trash2 :size="15" /></button>
            </div>
          </div>
          <div class="password-secret-row">
            <span class="password-field-label">密码</span>
            <code v-if="revealedPasswords[entry.id]" class="password-secret">{{ revealedPasswords[entry.id] }}</code>
            <span v-else class="password-mask" aria-label="密码已隐藏">••••••••••••</span>
            <button class="button reveal-button" :disabled="passwordBusy" @click="togglePasswordVisibility(entry)">
              <LoaderCircle v-if="revealingPasswordId === entry.id" :size="14" class="spinning" />
              <template v-else-if="revealedPasswords[entry.id]"><EyeOff :size="14" /> 隐藏</template>
              <template v-else><Eye :size="14" /> 验证并查看</template>
            </button>
          </div>
        </article>
        <div v-if="passwordEntries.length === 0" class="password-empty-state">
          <KeyRound :size="22" />
          <strong>密码库为空</strong>
          <span>添加一条应用账号，或导入已加密的密码库。</span>
        </div>
        <div v-else-if="filteredPasswordEntries.length === 0" class="password-empty-state">
          <Search :size="20" />
          <strong>没有匹配的条目</strong>
          <span>试试应用名称或用户名中的其他关键词。</span>
        </div>
      </div>
    </section>

    <footer class="statusbar">
      <span><span class="status-indicator"></span>{{ activeTab === 'passwords' ? '查看的密码将在 20 秒后自动隐藏' : '本机状态每 5 秒更新' }}</span>
      <span>moler <span class="version" title="当前应用版本">{{ appVersion }}</span></span>
    </footer>

    <div v-if="configEditorOpen" class="modal-backdrop" @click.self="closeConfigEditor">
      <form class="confirm-dialog add-config config-editor config-editor-dialog" role="dialog" aria-modal="true" aria-labelledby="config-editor-title" @submit.prevent="saveConfig">
        <div class="editor-heading">
          <div>
            <h3 id="config-editor-title">{{ editingConfigName ? '编辑 DNS 配置' : '添加 DNS 配置' }}</h3>
            <p>DNS 地址按列表顺序应用。</p>
          </div>
          <button class="icon-button" type="button" title="关闭编辑" @click="closeConfigEditor"><X :size="15" /></button>
        </div>
        <label class="config-name-field">配置名称
          <input v-model="draftName" placeholder="例如 Cloudflare" maxlength="50" />
        </label>
        <div class="server-editor">
          <div class="server-editor-heading">
            <span>DNS 服务器</span>
            <button class="text-button add-server-button" type="button" @click="addServerRow"><Plus :size="13" /> 添加地址</button>
          </div>
          <div class="server-row-list">
            <div v-for="(_, index) in draftServers" :key="index" class="server-row">
              <span class="server-row-index">{{ index + 1 }}</span>
              <input v-model="draftServers[index]" placeholder="例如 1.1.1.1" :aria-label="`DNS 服务器 ${index + 1}`" />
              <button class="icon-button server-remove-button" type="button" title="删除此地址" @click="removeServerRow(index)"><Minus :size="14" /></button>
            </div>
          </div>
        </div>
        <div class="editor-actions">
          <button class="button secondary" type="button" :disabled="busy" @click="closeConfigEditor">取消</button>
          <button class="button add-button" type="submit" :disabled="busy || !draftName.trim() || !draftServers.some((server) => server.trim())">
            <LoaderCircle v-if="busy" :size="14" class="spinning" />
            <template v-else>保存配置</template>
          </button>
        </div>
      </form>
    </div>

    <Transition name="toast">
      <div v-if="toast" :class="['toast-message', toast.tone]">
        <CircleCheck v-if="toast.tone === 'success'" :size="16" />
        <CircleAlert v-else :size="16" />
        <span>{{ toast.message }}</span>
        <button @click="toast = null"><X :size="14" /></button>
      </div>
    </Transition>

    <div v-if="deleteTarget" class="modal-backdrop" @click.self="deleteTarget = null">
      <section class="confirm-dialog" role="dialog" aria-modal="true" aria-labelledby="delete-title">
        <div class="dialog-icon danger"><Trash2 :size="18" /></div>
        <h2 id="delete-title">删除 DNS 配置？</h2>
        <p>“{{ deleteTarget.name }}” 将从本机配置列表中移除。</p>
        <div class="dialog-actions"><button class="button secondary" :disabled="busy" @click="deleteTarget = null">取消</button><button class="button danger-button" :disabled="busy" @click="deleteConfig">删除配置</button></div>
      </section>
    </div>
    <div v-if="terminateTarget" class="modal-backdrop" @click.self="terminateTarget = null">
      <section class="confirm-dialog" role="dialog" aria-modal="true" aria-labelledby="terminate-title">
        <div class="dialog-icon danger"><X :size="18" /></div>
        <h2 id="terminate-title">结束占用进程？</h2>
        <p><strong>{{ terminateTarget.process }}</strong>（PID {{ terminateTarget.pid }}{{ terminateTarget.user ? `，用户 ${terminateTarget.user}` : '' }}）正在占用 {{ terminateTarget.protocol }} 端口 {{ terminateTarget.port }}。</p>
        <p v-if="terminateTarget.command" class="dialog-path">{{ terminateTarget.command }}</p>
        <div class="dialog-actions"><button class="button secondary" :disabled="busy" @click="terminateTarget = null">取消</button><button class="button danger-button" :disabled="busy" @click="terminateProcess">结束进程</button></div>
      </section>
    </div>
    <div v-if="passwordEditorOpen" class="modal-backdrop" @click.self="closePasswordEditor">
      <form class="confirm-dialog password-editor-dialog" role="dialog" aria-modal="true" aria-labelledby="password-editor-title" @submit.prevent="savePasswordEntry">
        <div class="dialog-icon"><KeyRound :size="18" /></div>
        <h2 id="password-editor-title">{{ editingPasswordId ? '编辑密码条目' : '添加密码条目' }}</h2>
        <p>应用名称、用户名和密码都会保存在本机加密密码库中。</p>
        <label>应用名称
          <input v-model="passwordDraftApplication" autocomplete="off" maxlength="120" placeholder="例如 GitHub" required />
        </label>
        <label>用户名
          <input v-model="passwordDraftUsername" autocomplete="off" maxlength="256" placeholder="邮箱或账号名称" required />
        </label>
        <label>密码
          <input v-model="passwordDraftSecret" type="password" autocomplete="new-password" maxlength="4096" :placeholder="editingPasswordId ? '留空则保持原密码不变' : '输入密码'" :required="!editingPasswordId" />
        </label>
        <div class="dialog-actions">
          <button class="button secondary" type="button" :disabled="passwordBusy" @click="closePasswordEditor">取消</button>
          <button class="button add-button" type="submit" :disabled="passwordBusy || !passwordDraftApplication.trim() || !passwordDraftUsername.trim() || (!editingPasswordId && !passwordDraftSecret)">
            <LoaderCircle v-if="passwordBusy" :size="14" class="spinning" />
            <template v-else>保存</template>
          </button>
        </div>
      </form>
    </div>
    <div v-if="passwordDeleteTarget" class="modal-backdrop" @click.self="passwordDeleteTarget = null">
      <section class="confirm-dialog" role="dialog" aria-modal="true" aria-labelledby="password-delete-title">
        <div class="dialog-icon danger"><Trash2 :size="18" /></div>
        <h2 id="password-delete-title">删除密码条目？</h2>
        <p>“{{ passwordDeleteTarget.applicationName }}” 的账号记录将从本机加密密码库中移除。</p>
        <div class="dialog-actions">
          <button class="button secondary" :disabled="passwordBusy" @click="passwordDeleteTarget = null">取消</button>
          <button class="button danger-button" :disabled="passwordBusy" @click="deletePasswordEntry">删除</button>
        </div>
      </section>
    </div>
    <div v-if="vaultDialogMode" class="modal-backdrop" @click.self="closeVaultDialog">
      <form class="confirm-dialog vault-transfer-dialog" role="dialog" aria-modal="true" aria-labelledby="vault-transfer-title" @submit.prevent="transferVault">
        <div class="dialog-icon"><LockKeyhole :size="18" /></div>
        <h2 id="vault-transfer-title">{{ vaultDialogMode === 'export' ? '加密导出密码库' : '导入加密密码库' }}</h2>
        <p v-if="vaultDialogMode === 'export'">设置一个独立的导出口令，打开文件时需要使用此口令。请至少输入 12 个字符。</p>
        <p v-else>输入导出时设置的加密口令。导入会合并新条目，不覆盖本机已有记录。</p>
        <label>加密口令
          <input v-model="vaultPassphrase" type="password" :autocomplete="vaultDialogMode === 'export' ? 'new-password' : 'current-password'" :minlength="vaultDialogMode === 'export' ? 12 : 1" maxlength="1024" required />
        </label>
        <label v-if="vaultDialogMode === 'export'">再次输入口令
          <input v-model="vaultPassphraseConfirm" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required />
        </label>
        <div class="dialog-actions">
          <button class="button secondary" type="button" :disabled="passwordBusy" @click="closeVaultDialog">取消</button>
          <button class="button add-button" type="submit" :disabled="passwordBusy || !vaultPassphrase || (vaultDialogMode === 'export' && (vaultPassphrase.length < 12 || vaultPassphrase !== vaultPassphraseConfirm))">
            <LoaderCircle v-if="passwordBusy" :size="14" class="spinning" />
            <template v-else>{{ vaultDialogMode === 'export' ? '加密并导出' : '解密并导入' }}</template>
          </button>
        </div>
      </form>
    </div>
  </main>
</template>
