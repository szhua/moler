use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex};
use zeroize::{Zeroize, Zeroizing};

const VAULT_FORMAT: &str = "dns-switcher-local-vault";
const EXPORT_FORMAT: &str = "dns-switcher-password-export";
const EXPORT_KDF: &str = "argon2id-v19mib-t2-p1-v1";
const VAULT_VERSION: u32 = 1;
const MAX_VAULT_FILE_BYTES: u64 = 10 * 1024 * 1024;
const KEYCHAIN_SERVICE: &str = "com.dnsswitcher.desktop.password-vault.v2";
const LEGACY_KEYCHAIN_SERVICE: &str = "com.dnsswitcher.desktop.password-vault";
const KEYCHAIN_ACCOUNT: &str = "vault-encryption-key";
const LOCAL_AAD: &[u8] = b"DNS Switcher local password vault v1";
const EXPORT_AAD: &[u8] = b"DNS Switcher encrypted password export v1";
static VAULT_LOCK: Mutex<()> = Mutex::new(());

pub const MIN_EXPORT_PASSPHRASE_CHARS: usize = 12;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordSummary {
    pub id: String,
    pub application_name: String,
    pub username: String,
}

#[derive(Serialize, Deserialize, Zeroize)]
#[serde(rename_all = "camelCase")]
struct PasswordRecord {
    id: String,
    application_name: String,
    username: String,
    password: String,
}

impl Drop for PasswordRecord {
    fn drop(&mut self) {
        self.id.zeroize();
        self.application_name.zeroize();
        self.username.zeroize();
        self.password.zeroize();
    }
}

#[derive(Serialize, Deserialize, Zeroize)]
struct PasswordVault {
    version: u32,
    records: Vec<PasswordRecord>,
}

impl Drop for PasswordVault {
    fn drop(&mut self) {
        self.version.zeroize();
        self.records.zeroize();
    }
}

impl Default for PasswordVault {
    fn default() -> Self {
        Self {
            version: VAULT_VERSION,
            records: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct EncryptedFile {
    format: String,
    version: u32,
    kdf: String,
    salt: String,
    nonce: String,
    ciphertext: String,
}

pub fn list() -> Result<Vec<PasswordSummary>, String> {
    let _guard = VAULT_LOCK.lock().map_err(|_| "密码库状态异常".to_owned())?;
    let path = vault_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let (vault, _key) = load_local(&path)?;
    Ok(summaries(&vault))
}

pub fn reveal(id: &str) -> Result<String, String> {
    let _guard = VAULT_LOCK.lock().map_err(|_| "密码库状态异常".to_owned())?;
    let path = vault_path()?;
    let (vault, _key) = load_local(&path)?;
    vault
        .records
        .iter()
        .find(|record| record.id == id)
        .map(|record| record.password.clone())
        .ok_or_else(|| "未找到该密码条目".to_owned())
}

pub fn add(
    application_name: String,
    username: String,
    password: String,
) -> Result<Vec<PasswordSummary>, String> {
    let _guard = VAULT_LOCK.lock().map_err(|_| "密码库状态异常".to_owned())?;
    validate_entry(&application_name, &username, &password)?;
    let path = vault_path()?;
    let (mut vault, key) = load_or_create(&path)?;
    vault.records.push(PasswordRecord {
        id: uuid::Uuid::new_v4().to_string(),
        application_name: application_name.trim().to_owned(),
        username: username.trim().to_owned(),
        password,
    });
    save_local(&path, &vault, &key)?;
    Ok(summaries(&vault))
}

pub fn update(
    id: &str,
    application_name: String,
    username: String,
    password: Option<String>,
) -> Result<Vec<PasswordSummary>, String> {
    let _guard = VAULT_LOCK.lock().map_err(|_| "密码库状态异常".to_owned())?;
    validate_entry(
        &application_name,
        &username,
        password.as_deref().unwrap_or("unchanged"),
    )?;
    let path = vault_path()?;
    let (mut vault, key) = load_local(&path)?;
    let record = vault
        .records
        .iter_mut()
        .find(|record| record.id == id)
        .ok_or_else(|| "未找到该密码条目".to_owned())?;
    record.application_name = application_name.trim().to_owned();
    record.username = username.trim().to_owned();
    if let Some(password) = password {
        if password.is_empty() || password.chars().count() > 4096 {
            return Err("密码需为 1 到 4096 个字符".into());
        }
        record.password = password;
    }
    save_local(&path, &vault, &key)?;
    Ok(summaries(&vault))
}

pub fn delete(id: &str) -> Result<Vec<PasswordSummary>, String> {
    let _guard = VAULT_LOCK.lock().map_err(|_| "密码库状态异常".to_owned())?;
    let path = vault_path()?;
    let (mut vault, key) = load_local(&path)?;
    let old_len = vault.records.len();
    vault.records.retain(|record| record.id != id);
    if vault.records.len() == old_len {
        return Err("未找到该密码条目".into());
    }
    save_local(&path, &vault, &key)?;
    Ok(summaries(&vault))
}

pub fn export_to_path(path: PathBuf, passphrase: &str) -> Result<usize, String> {
    let _guard = VAULT_LOCK.lock().map_err(|_| "密码库状态异常".to_owned())?;
    validate_export_passphrase(passphrase)?;
    let local_path = vault_path()?;
    let (vault, _key) = load_local(&local_path)?;
    let count = vault.records.len();
    let bytes = encrypted_export(&vault, passphrase)?;
    write_export(&path, &bytes)?;
    Ok(count)
}

pub fn import_from_path(
    path: PathBuf,
    passphrase: &str,
) -> Result<(Vec<PasswordSummary>, usize), String> {
    let _guard = VAULT_LOCK.lock().map_err(|_| "密码库状态异常".to_owned())?;
    if passphrase.is_empty() || passphrase.len() > 1024 {
        return Err("导入口令无效".into());
    }
    let metadata = fs::metadata(&path).map_err(|error| format!("读取导入文件失败: {error}"))?;
    if metadata.len() > MAX_VAULT_FILE_BYTES {
        return Err("加密文件超过 10 MB，无法导入".into());
    }
    let bytes = fs::read(&path).map_err(|error| format!("读取导入文件失败: {error}"))?;
    let mut imported = decrypt_export(&bytes, passphrase)?;

    let local_path = vault_path()?;
    let (mut vault, key) = load_or_create(&local_path)?;
    let before = vault.records.len();
    for mut record in imported.records.drain(..) {
        if !vault
            .records
            .iter()
            .any(|existing| existing.id == record.id)
        {
            vault.records.push(record);
        } else {
            record.zeroize();
        }
    }
    let added = vault.records.len() - before;
    if added > 0 || !local_path.exists() {
        save_local(&local_path, &vault, &key)?;
    }
    Ok((summaries(&vault), added))
}

fn summaries(vault: &PasswordVault) -> Vec<PasswordSummary> {
    let mut records: Vec<PasswordSummary> = vault
        .records
        .iter()
        .map(|record| PasswordSummary {
            id: record.id.clone(),
            application_name: record.application_name.clone(),
            username: record.username.clone(),
        })
        .collect();
    records.sort_by(|left, right| {
        left.application_name
            .to_lowercase()
            .cmp(&right.application_name.to_lowercase())
            .then_with(|| {
                left.username
                    .to_lowercase()
                    .cmp(&right.username.to_lowercase())
            })
    });
    records
}

fn validate_entry(application_name: &str, username: &str, password: &str) -> Result<(), String> {
    if application_name.trim().is_empty() || application_name.chars().count() > 120 {
        return Err("应用名称需为 1 到 120 个字符".into());
    }
    if username.trim().is_empty() || username.chars().count() > 256 {
        return Err("用户名需为 1 到 256 个字符".into());
    }
    if password.is_empty() || password.chars().count() > 4096 {
        return Err("密码需为 1 到 4096 个字符".into());
    }
    Ok(())
}

fn validate_export_passphrase(passphrase: &str) -> Result<(), String> {
    let length = passphrase.chars().count();
    if !(MIN_EXPORT_PASSPHRASE_CHARS..=1024).contains(&length) {
        return Err(format!(
            "加密口令需为 {MIN_EXPORT_PASSPHRASE_CHARS} 到 1024 个字符"
        ));
    }
    Ok(())
}

fn vault_path() -> Result<PathBuf, String> {
    let mut path = dirs::config_dir().ok_or_else(|| "无法确定本机配置目录".to_owned())?;
    path.push("DNS Switcher");
    path.push("passwords.vault");
    Ok(path)
}

fn load_or_create(path: &std::path::Path) -> Result<(PasswordVault, VaultKey), String> {
    if path.exists() {
        load_local(path)
    } else {
        Ok((PasswordVault::default(), create_vault_key()?))
    }
}

fn load_local(path: &std::path::Path) -> Result<(PasswordVault, VaultKey), String> {
    let metadata = fs::metadata(path).map_err(|error| format!("读取密码库失败: {error}"))?;
    if metadata.len() > MAX_VAULT_FILE_BYTES {
        return Err("本机密码库超过 10 MB，无法打开".into());
    }
    let bytes = fs::read(path).map_err(|error| format!("读取密码库失败: {error}"))?;
    let envelope: EncryptedFile =
        serde_json::from_slice(&bytes).map_err(|_| "本机密码库格式无效或已损坏".to_owned())?;
    if envelope.format != VAULT_FORMAT
        || envelope.version != VAULT_VERSION
        || envelope.kdf != "keychain"
    {
        return Err("本机密码库版本不受支持".into());
    }
    let key = get_vault_key()?;
    let plaintext = decrypt_payload(&envelope, key.as_ref(), LOCAL_AAD)?;
    let vault: PasswordVault =
        serde_json::from_slice(&plaintext).map_err(|_| "本机密码库内容无效或已损坏".to_owned())?;
    if vault.version != VAULT_VERSION {
        return Err("本机密码库内容版本不受支持".into());
    }
    Ok((vault, key))
}

type VaultKey = Zeroizing<[u8; 32]>;

#[cfg(target_os = "macos")]
fn create_vault_key() -> Result<VaultKey, String> {
    use security_framework::passwords::{set_generic_password_options, PasswordOptions};

    let mut key = Zeroizing::new([0_u8; 32]);
    getrandom::fill(key.as_mut()).map_err(|error| format!("无法生成密码库密钥: {error}"))?;
    // This app bundle is distributed without a Developer ID signature, so use
    // the login keychain and gate every key read with LocalAuthentication.
    let mut options = PasswordOptions::new_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT);
    options.set_label("moler Password Vault");
    set_generic_password_options(key.as_ref(), options).map_err(|error| {
        format!(
            "无法将密码库密钥保存到 macOS 钥匙串（OSStatus {}）: {error}",
            error.code()
        )
    })?;
    Ok(key)
}

#[cfg(not(target_os = "macos"))]
fn create_vault_key() -> Result<VaultKey, String> {
    Err("密码管理器目前仅支持 macOS 钥匙串".into())
}

#[cfg(target_os = "macos")]
fn get_vault_key() -> Result<VaultKey, String> {
    use security_framework::passwords::{generic_password, PasswordOptions};
    use security_framework_sys::base::errSecItemNotFound;

    authenticate_user()?;
    let options = PasswordOptions::new_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT);
    let mut key_bytes = match generic_password(options) {
        Ok(key) => key,
        Err(error) if error.code() == errSecItemNotFound => {
            // Preserve access to vaults created by the earlier keychain service.
            let legacy_options =
                PasswordOptions::new_generic_password(LEGACY_KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT);
            generic_password(legacy_options).map_err(|error| {
                if error.code() == errSecItemNotFound {
                    "本机密码库密钥不存在，无法解密已有密码".to_owned()
                } else {
                    format!(
                        "读取本机密码库密钥失败（OSStatus {}）: {error}",
                        error.code()
                    )
                }
            })?
        }
        Err(error) => {
            return Err(format!(
                "读取本机密码库密钥失败（OSStatus {}）: {error}",
                error.code()
            ));
        }
    };
    if key_bytes.len() != 32 {
        key_bytes.zeroize();
        return Err("钥匙串中的密码库密钥格式无效".into());
    }
    let mut key = Zeroizing::new([0_u8; 32]);
    key.copy_from_slice(&key_bytes);
    key_bytes.zeroize();
    Ok(key)
}

#[cfg(target_os = "macos")]
fn authenticate_user() -> Result<(), String> {
    use block2::RcBlock;
    use objc2_foundation::NSString;
    use objc2_local_authentication::{LAContext, LAPolicy};
    use std::{sync::mpsc, time::Duration};

    let context = unsafe { LAContext::new() };
    let reason = NSString::from_str("验证身份以访问 moler 密码库");
    let (sender, receiver) = mpsc::sync_channel(1);
    let reply = RcBlock::new(move |success, _error| {
        let _ = sender.send(success);
    });

    unsafe {
        context.evaluatePolicy_localizedReason_reply(
            LAPolicy::DeviceOwnerAuthentication,
            &reason,
            &reply,
        );
    }

    match receiver.recv_timeout(Duration::from_secs(120)) {
        Ok(success) if success.as_bool() => Ok(()),
        Ok(_) => Err("本机身份验证未通过或已取消".into()),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("本机身份验证超时".into()),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("本机身份验证失败".into()),
    }
}

#[cfg(not(target_os = "macos"))]
fn authenticate_user() -> Result<(), String> {
    Err("密码管理器目前仅支持 macOS 本机身份验证".into())
}

#[cfg(not(target_os = "macos"))]
fn get_vault_key() -> Result<VaultKey, String> {
    Err("密码管理器目前仅支持 macOS 钥匙串".into())
}

fn save_local(path: &std::path::Path, vault: &PasswordVault, key: &VaultKey) -> Result<(), String> {
    let mut plaintext = Zeroizing::new(
        serde_json::to_vec(vault).map_err(|error| format!("序列化密码库失败: {error}"))?,
    );
    let mut nonce = [0_u8; 24];
    getrandom::fill(&mut nonce).map_err(|error| format!("无法生成加密随机数: {error}"))?;
    let nonce_value =
        XNonce::try_from(nonce.as_slice()).map_err(|_| "无法生成本机密码库随机数".to_owned())?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref())
        .map_err(|_| "本机密码库密钥无效".to_owned())?;
    let ciphertext = cipher
        .encrypt(
            &nonce_value,
            Payload {
                msg: plaintext.as_slice(),
                aad: LOCAL_AAD,
            },
        )
        .map_err(|_| "加密本机密码库失败".to_owned())?;
    plaintext.zeroize();
    let envelope = EncryptedFile {
        format: VAULT_FORMAT.into(),
        version: VAULT_VERSION,
        kdf: "keychain".into(),
        salt: String::new(),
        nonce: BASE64.encode(nonce),
        ciphertext: BASE64.encode(ciphertext),
    };
    let bytes =
        serde_json::to_vec(&envelope).map_err(|error| format!("序列化密码库失败: {error}"))?;
    write_private_file(path, &bytes)
}

fn encrypted_export(vault: &PasswordVault, passphrase: &str) -> Result<Vec<u8>, String> {
    let mut salt = [0_u8; 16];
    getrandom::fill(&mut salt).map_err(|error| format!("无法生成加密盐值: {error}"))?;
    let mut key = Zeroizing::new([0_u8; 32]);
    export_argon2()?
        .hash_password_into(passphrase.as_bytes(), &salt, key.as_mut())
        .map_err(|_| "无法从导出口令生成加密密钥".to_owned())?;

    let mut plaintext = Zeroizing::new(
        serde_json::to_vec(vault).map_err(|error| format!("序列化密码库失败: {error}"))?,
    );
    let mut nonce = [0_u8; 24];
    getrandom::fill(&mut nonce).map_err(|error| format!("无法生成加密随机数: {error}"))?;
    let nonce_value =
        XNonce::try_from(nonce.as_slice()).map_err(|_| "无法生成导出文件随机数".to_owned())?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref())
        .map_err(|_| "导出口令生成的密钥无效".to_owned())?;
    let ciphertext = cipher
        .encrypt(
            &nonce_value,
            Payload {
                msg: plaintext.as_slice(),
                aad: EXPORT_AAD,
            },
        )
        .map_err(|_| "加密导出文件失败".to_owned())?;
    plaintext.zeroize();

    let envelope = EncryptedFile {
        format: EXPORT_FORMAT.into(),
        version: VAULT_VERSION,
        kdf: EXPORT_KDF.into(),
        salt: BASE64.encode(salt),
        nonce: BASE64.encode(nonce),
        ciphertext: BASE64.encode(ciphertext),
    };
    serde_json::to_vec_pretty(&envelope).map_err(|error| format!("序列化加密文件失败: {error}"))
}

fn decrypt_export(bytes: &[u8], passphrase: &str) -> Result<PasswordVault, String> {
    let envelope: EncryptedFile =
        serde_json::from_slice(bytes).map_err(|_| "加密文件格式无效".to_owned())?;
    if envelope.format != EXPORT_FORMAT
        || envelope.version != VAULT_VERSION
        || envelope.kdf != EXPORT_KDF
    {
        return Err("加密文件格式或版本不受支持".into());
    }
    let salt = BASE64
        .decode(&envelope.salt)
        .map_err(|_| "加密文件盐值无效".to_owned())?;
    if salt.len() != 16 {
        return Err("加密文件盐值无效".into());
    }
    let mut key = Zeroizing::new([0_u8; 32]);
    export_argon2()?
        .hash_password_into(passphrase.as_bytes(), &salt, key.as_mut())
        .map_err(|_| "无法从导入口令生成解密密钥".to_owned())?;
    let plaintext = decrypt_payload(&envelope, key.as_ref(), EXPORT_AAD)
        .map_err(|_| "导入口令错误，或加密文件已损坏".to_owned())?;
    let vault: PasswordVault =
        serde_json::from_slice(&plaintext).map_err(|_| "解密后的密码库格式无效".to_owned())?;
    if vault.version != VAULT_VERSION {
        return Err("导入密码库版本不受支持".into());
    }
    Ok(vault)
}

fn export_argon2() -> Result<Argon2<'static>, String> {
    let params =
        Params::new(19 * 1024, 2, 1, Some(32)).map_err(|_| "无法初始化加密口令参数".to_owned())?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

fn decrypt_payload(
    envelope: &EncryptedFile,
    key: &[u8],
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let nonce_bytes = BASE64
        .decode(&envelope.nonce)
        .map_err(|_| "加密文件随机数无效".to_owned())?;
    let nonce =
        XNonce::try_from(nonce_bytes.as_slice()).map_err(|_| "加密文件随机数无效".to_owned())?;
    let ciphertext = BASE64
        .decode(&envelope.ciphertext)
        .map_err(|_| "加密文件内容无效".to_owned())?;
    let cipher =
        XChaCha20Poly1305::new_from_slice(key).map_err(|_| "密码库密钥格式无效".to_owned())?;
    let plaintext = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &ciphertext,
                aad,
            },
        )
        .map_err(|_| "无法解密密码库".to_owned())?;
    Ok(Zeroizing::new(plaintext))
}

fn write_private_file(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::{fs::OpenOptions, io::Write};

    let parent = path.parent().ok_or_else(|| "文件路径无效".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| format!("创建密码库目录失败: {error}"))?;
    let temporary = path.with_extension(format!("vault.{}.tmp", std::process::id()));
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temporary)
        .map_err(|error| format!("创建临时密码库失败: {error}"))?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("写入加密密码库失败: {error}"));
    }
    drop(file);
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("替换加密密码库失败: {error}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("设置密码库文件权限失败: {error}"))?;
    }
    Ok(())
}

fn write_export(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    write_private_file(path, bytes).map_err(|error| format!("保存加密导出文件失败: {error}"))
}
