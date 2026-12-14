//! Application-level secret encryption at rest (`enc:v1:`).
//!
//! Encrypts sensitive values (API keys, OAuth tokens, local vault secrets) with
//! ChaCha20-Poly1305 using a 256-bit master key protected by the OS keyring /
//! DPAPI (Windows), Keychain (macOS), or a `0600` keyfile (Linux/Unix).

use std::fmt;
use std::path::Path;
use std::sync::atomic::{compiler_fence, Ordering};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use chacha20poly1305::{
    aead::{Aead, OsRng},
    AeadCore, ChaCha20Poly1305, KeyInit, Nonce,
};

use crate::error::AppError;

/// Prefix identifying values encrypted with [`SecretCipher`].
pub const ENC_PREFIX: &str = "enc:v1:";

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;

/// Backing mechanism used to persist or hold the 256-bit master key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum KeyBackend {
    WindowsDpapi,
    MacOsKeychain,
    PosixKeyfile,
    EphemeralMemory,
}

impl KeyBackend {
    /// Stable identifier describing the active key backend.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::WindowsDpapi => "windows-dpapi",
            Self::MacOsKeychain => "macos-keychain",
            Self::PosixKeyfile => "posix-keyfile",
            Self::EphemeralMemory => "memory",
        }
    }
}

/// Authenticated cipher (`ChaCha20-Poly1305`) bound to a 256-bit master key.
#[derive(Clone)]
pub struct SecretCipher {
    key: [u8; KEY_LEN],
    backend: KeyBackend,
}

impl fmt::Debug for SecretCipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretCipher")
            .field("backend", &self.backend)
            .field("key", &"[REDACTED]")
            .finish()
    }
}

impl Drop for SecretCipher {
    fn drop(&mut self) {
        zeroize_bytes(&mut self.key);
    }
}

impl SecretCipher {
    /// Creates an in-memory cipher with a fresh random master key.
    #[cfg(test)]
    pub fn ephemeral() -> Self {
        let mut raw = ChaCha20Poly1305::generate_key(&mut OsRng);
        let key: [u8; KEY_LEN] = raw.into();
        zeroize_bytes(raw.as_mut_slice());
        Self {
            key,
            backend: KeyBackend::EphemeralMemory,
        }
    }

    /// Loads or initializes the persistent master key for `config_dir`.
    ///
    /// Fails closed if an existing key entry/file cannot be read, unwrapped,
    /// or does not decode to exactly 32 bytes.
    pub fn for_config_dir(config_dir: &Path) -> Result<Self, AppError> {
        load_or_create_for_config_dir(config_dir)
    }

    /// Returns the key storage backend used by this cipher.
    pub fn backend(&self) -> KeyBackend {
        self.backend
    }

    /// Returns `true` when `value` carries the encrypted envelope prefix.
    pub fn is_encrypted(value: &str) -> bool {
        value.starts_with(ENC_PREFIX)
    }

    /// Encrypts `plaintext` with a fresh random 96-bit nonce.
    ///
    /// Empty strings are returned unchanged so unset secrets remain empty.
    pub fn encrypt(&self, plaintext: &str) -> Result<String, AppError> {
        if plaintext.is_empty() {
            return Ok(String::new());
        }

        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ciphertext = cipher
            .encrypt(&nonce, plaintext.as_bytes())
            .map_err(|e| AppError::Other(format!("Failed to encrypt secret: {e}")))?;

        let mut payload = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        payload.extend_from_slice(nonce.as_slice());
        payload.extend_from_slice(&ciphertext);

        let encoded = STANDARD.encode(&payload);
        zeroize_bytes(&mut payload);
        Ok(format!("{ENC_PREFIX}{encoded}"))
    }

    /// Decrypts a stored value.
    ///
    /// Empty strings and unprefixed legacy plaintext values pass through
    /// unchanged. Prefixed (`enc:v1:`) values fail closed on any decode,
    /// authentication, or UTF-8 error.
    pub fn decrypt(&self, stored: &str) -> Result<String, AppError> {
        if stored.is_empty() {
            return Ok(String::new());
        }

        let Some(encoded) = stored.strip_prefix(ENC_PREFIX) else {
            return Ok(stored.to_string());
        };

        let bytes = STANDARD
            .decode(encoded)
            .map_err(|e| AppError::Other(format!("Invalid encrypted secret encoding: {e}")))?;

        if bytes.len() < NONCE_LEN + TAG_LEN {
            return Err(AppError::Other(
                "Encrypted secret payload is truncated".to_string(),
            ));
        }

        let (nonce_bytes, ciphertext) = bytes.split_at(NONCE_LEN);
        let nonce = Nonce::from_slice(nonce_bytes);
        let cipher = ChaCha20Poly1305::new((&self.key).into());

        let plaintext = cipher
            .decrypt(nonce, ciphertext)
            .map_err(|_| AppError::Other("Failed to authenticate or decrypt secret".to_string()))?;

        String::from_utf8(plaintext).map_err(|e| {
            let msg = format!("Decrypted secret is not valid UTF-8: {e}");
            let mut invalid = e.into_bytes();
            zeroize_bytes(&mut invalid);
            AppError::Other(msg)
        })
    }
}

fn zeroize_bytes(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        // SAFETY: `byte` is a valid, aligned mutable reference to a `u8`.
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

fn generate_raw_key() -> [u8; KEY_LEN] {
    let mut raw = ChaCha20Poly1305::generate_key(&mut OsRng);
    let key: [u8; KEY_LEN] = raw.into();
    zeroize_bytes(raw.as_mut_slice());
    key
}

#[cfg(target_os = "windows")]
fn load_or_create_for_config_dir(config_dir: &Path) -> Result<SecretCipher, AppError> {
    use std::fs;
    use std::io::{ErrorKind, Write};

    const DPAPI_KEY_FILE: &str = "master.key.dpapi";
    const DPAPI_TMP_FILE: &str = "master.key.dpapi.tmp";

    let key_path = config_dir.join(DPAPI_KEY_FILE);
    match fs::read(&key_path) {
        Ok(protected) => {
            let key = windows_dpapi::unprotect_key(&protected)?;
            Ok(SecretCipher {
                key,
                backend: KeyBackend::WindowsDpapi,
            })
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            fs::create_dir_all(config_dir)?;
            let mut key = generate_raw_key();
            let protected = match windows_dpapi::protect(&key) {
                Ok(blob) => blob,
                Err(e) => {
                    zeroize_bytes(&mut key);
                    return Err(e);
                }
            };

            let tmp_path = config_dir.join(DPAPI_TMP_FILE);
            let write_res = (|| -> Result<(), AppError> {
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&tmp_path)?;
                file.write_all(&protected)?;
                file.sync_all()?;
                drop(file);
                fs::rename(&tmp_path, &key_path)?;
                Ok(())
            })();

            if let Err(e) = write_res {
                let _ = fs::remove_file(&tmp_path);
                zeroize_bytes(&mut key);
                return Err(e);
            }

            Ok(SecretCipher {
                key,
                backend: KeyBackend::WindowsDpapi,
            })
        }
        Err(err) => Err(AppError::Other(format!(
            "Failed to read DPAPI master key '{}': {err}",
            key_path.display()
        ))),
    }
}

#[cfg(target_os = "windows")]
mod windows_dpapi {
    use std::ffi::c_void;
    use std::io;
    use std::ptr;

    use super::{zeroize_bytes, AppError, KEY_LEN};

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[repr(C)]
    struct CryptIntegerBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            data_in: *const CryptIntegerBlob,
            data_descr: *const u16,
            optional_entropy: *const CryptIntegerBlob,
            reserved: *mut c_void,
            prompt_struct: *mut c_void,
            flags: u32,
            data_out: *mut CryptIntegerBlob,
        ) -> i32;

        fn CryptUnprotectData(
            data_in: *const CryptIntegerBlob,
            data_descr: *mut *mut u16,
            optional_entropy: *const CryptIntegerBlob,
            reserved: *mut c_void,
            prompt_struct: *mut c_void,
            flags: u32,
            data_out: *mut CryptIntegerBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    struct LocalAllocBuf {
        ptr: *mut u8,
        len: usize,
        zeroize_on_drop: bool,
    }

    impl Drop for LocalAllocBuf {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                if self.zeroize_on_drop && self.len > 0 {
                    // SAFETY: `self.ptr` was allocated by `CryptProtectData` /
                    // `CryptUnprotectData` with `self.len` writable bytes.
                    let slice = unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) };
                    zeroize_bytes(slice);
                }
                // SAFETY: `self.ptr` was returned by CryptoAPI via `LocalAlloc`.
                unsafe {
                    LocalFree(self.ptr.cast::<c_void>());
                }
            }
        }
    }

    pub(super) fn protect(plaintext: &[u8]) -> Result<Vec<u8>, AppError> {
        let cb_data = u32::try_from(plaintext.len())
            .map_err(|_| AppError::Other("DPAPI input exceeds u32 length".to_string()))?;

        let input_blob = CryptIntegerBlob {
            cb_data,
            pb_data: plaintext.as_ptr().cast_mut(),
        };
        let mut output_blob = CryptIntegerBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `input_blob` points to valid `plaintext` bytes for the call
        // duration; `output_blob` is initialized and freed via `LocalAllocBuf`.
        let ok = unsafe {
            CryptProtectData(
                &input_blob,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output_blob,
            )
        };
        if ok == 0 {
            return Err(AppError::Other(format!(
                "DPAPI CryptProtectData failed: {}",
                io::Error::last_os_error()
            )));
        }

        let len = output_blob.cb_data as usize;
        let guard = LocalAllocBuf {
            ptr: output_blob.pb_data,
            len,
            zeroize_on_drop: false,
        };
        if guard.ptr.is_null() || len == 0 {
            return Err(AppError::Other(
                "DPAPI CryptProtectData returned empty buffer".to_string(),
            ));
        }

        // SAFETY: `guard.ptr` is non-null and valid for `len` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(guard.ptr, len) }.to_vec();
        Ok(bytes)
    }

    pub(super) fn unprotect_key(protected: &[u8]) -> Result<[u8; KEY_LEN], AppError> {
        if protected.is_empty() {
            return Err(AppError::Other(
                "DPAPI master key file is empty".to_string(),
            ));
        }

        let cb_data = u32::try_from(protected.len())
            .map_err(|_| AppError::Other("DPAPI ciphertext exceeds u32 length".to_string()))?;

        let input_blob = CryptIntegerBlob {
            cb_data,
            pb_data: protected.as_ptr().cast_mut(),
        };
        let mut output_blob = CryptIntegerBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `input_blob` points to `protected` for the call duration;
        // `output_blob` is freed and zeroized via `LocalAllocBuf`.
        let ok = unsafe {
            CryptUnprotectData(
                &input_blob,
                ptr::null_mut(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output_blob,
            )
        };
        if ok == 0 {
            return Err(AppError::Other(format!(
                "DPAPI CryptUnprotectData failed: {}",
                io::Error::last_os_error()
            )));
        }

        let len = output_blob.cb_data as usize;
        let guard = LocalAllocBuf {
            ptr: output_blob.pb_data,
            len,
            zeroize_on_drop: true,
        };
        if guard.ptr.is_null() || len != KEY_LEN {
            return Err(AppError::Other(format!(
                "DPAPI unwrapped key has unexpected length {len} (expected {KEY_LEN})"
            )));
        }

        let mut key = [0u8; KEY_LEN];
        // SAFETY: `guard.ptr` is non-null and `len == KEY_LEN`.
        let plain_slice = unsafe { std::slice::from_raw_parts(guard.ptr, KEY_LEN) };
        key.copy_from_slice(plain_slice);
        Ok(key)
    }
}

#[cfg(target_os = "macos")]
fn load_or_create_for_config_dir(config_dir: &Path) -> Result<SecretCipher, AppError> {
    use std::fs;
    use std::process::Command;

    const SERVICE_NAME: &str = "io.github.hryzleff.gharness.masterkey";
    const ERR_SEC_ITEM_NOT_FOUND: i32 = 44;

    fs::create_dir_all(config_dir)?;
    let canonical = fs::canonicalize(config_dir).unwrap_or_else(|_| config_dir.to_path_buf());
    let account = macos_account_name(&canonical);

    let find_out = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            SERVICE_NAME,
            "-a",
            &account,
            "-w",
        ])
        .output()
        .map_err(|e| AppError::Other(format!("Failed to run macOS security CLI: {e}")))?;

    if find_out.status.success() {
        let mut raw_stdout = find_out.stdout;
        let mut decoded = {
            let b64 = String::from_utf8_lossy(&raw_stdout);
            STANDARD.decode(b64.trim()).map_err(|e| {
                AppError::Other(format!("macOS Keychain master key is invalid base64: {e}"))
            })?
        };
        zeroize_bytes(&mut raw_stdout);

        if decoded.len() != KEY_LEN {
            let len = decoded.len();
            zeroize_bytes(&mut decoded);
            return Err(AppError::Other(format!(
                "macOS Keychain master key has unexpected length {len} (expected {KEY_LEN})"
            )));
        }

        let mut key = [0u8; KEY_LEN];
        key.copy_from_slice(&decoded);
        zeroize_bytes(&mut decoded);
        return Ok(SecretCipher {
            key,
            backend: KeyBackend::MacOsKeychain,
        });
    }

    if find_out.status.code() != Some(ERR_SEC_ITEM_NOT_FOUND) {
        let stderr = String::from_utf8_lossy(&find_out.stderr);
        return Err(AppError::Other(format!(
            "Failed to query macOS Keychain master key (status {:?}): {}",
            find_out.status.code(),
            stderr.trim()
        )));
    }

    let mut key = generate_raw_key();
    let mut b64 = STANDARD.encode(key);

    let add_out = Command::new("/usr/bin/security")
        .args([
            "add-generic-password",
            "-U",
            "-s",
            SERVICE_NAME,
            "-a",
            &account,
            "-w",
            &b64,
        ])
        .output();

    // SAFETY: We only overwrite ASCII base64 bytes with NULs before dropping.
    unsafe {
        zeroize_bytes(b64.as_bytes_mut());
    }

    let add_out = match add_out {
        Ok(out) => out,
        Err(e) => {
            zeroize_bytes(&mut key);
            return Err(AppError::Other(format!(
                "Failed to run macOS security CLI to store key: {e}"
            )));
        }
    };

    if !add_out.status.success() {
        zeroize_bytes(&mut key);
        let stderr = String::from_utf8_lossy(&add_out.stderr);
        return Err(AppError::Other(format!(
            "Failed to store master key in macOS Keychain (status {:?}): {}",
            add_out.status.code(),
            stderr.trim()
        )));
    }

    Ok(SecretCipher {
        key,
        backend: KeyBackend::MacOsKeychain,
    })
}

#[cfg(target_os = "macos")]
fn macos_account_name(canonical_dir: &Path) -> String {
    // Two independent 64-bit FNV-1a passes produce a collision-resistant 128-bit
    // hex tag so isolated test/custom config_dirs never share a keychain item.
    fn fnv1a_64(bytes: &[u8], seed: u64) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325 ^ seed;
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    let raw = canonical_dir.as_os_str().as_encoded_bytes();
    let h1 = fnv1a_64(raw, 0);
    let h2 = fnv1a_64(raw, 0x9e37_79b9_7f4a_7c15);
    format!("gharness-{h1:016x}{h2:016x}")
}

#[cfg(all(unix, not(target_os = "macos")))]
fn load_or_create_for_config_dir(config_dir: &Path) -> Result<SecretCipher, AppError> {
    use std::fs::{self, Permissions};
    use std::io::{ErrorKind, Write};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    const KEY_FILE: &str = "master.key";
    const TMP_FILE: &str = "master.key.tmp";

    let key_path = config_dir.join(KEY_FILE);
    match fs::read(&key_path) {
        Ok(mut bytes) => {
            if bytes.len() != KEY_LEN {
                let len = bytes.len();
                zeroize_bytes(&mut bytes);
                return Err(AppError::Other(format!(
                    "Master key file '{}' has unexpected length {len} (expected {KEY_LEN})",
                    key_path.display()
                )));
            }
            let mut key = [0u8; KEY_LEN];
            key.copy_from_slice(&bytes);
            zeroize_bytes(&mut bytes);
            Ok(SecretCipher {
                key,
                backend: KeyBackend::PosixKeyfile,
            })
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            fs::create_dir_all(config_dir)?;
            let mut key = generate_raw_key();
            let tmp_path = config_dir.join(TMP_FILE);

            let write_res = (|| -> Result<(), AppError> {
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&tmp_path)?;
                fs::set_permissions(&tmp_path, Permissions::from_mode(0o600))?;
                file.write_all(&key)?;
                file.sync_all()?;
                drop(file);
                fs::rename(&tmp_path, &key_path)?;
                fs::set_permissions(&key_path, Permissions::from_mode(0o600))?;
                Ok(())
            })();

            if let Err(e) = write_res {
                let _ = fs::remove_file(&tmp_path);
                zeroize_bytes(&mut key);
                return Err(e);
            }

            Ok(SecretCipher {
                key,
                backend: KeyBackend::PosixKeyfile,
            })
        }
        Err(err) => Err(AppError::Other(format!(
            "Failed to read master key file '{}': {err}",
            key_path.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "gharness-secret-store-test-{}",
                uuid::Uuid::new_v4()
            ));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn ephemeral_roundtrip_and_empty_string() {
        let cipher = SecretCipher::ephemeral();
        assert_eq!(cipher.backend(), KeyBackend::EphemeralMemory);
        assert_eq!(cipher.backend().as_str(), "memory");

        assert_eq!(cipher.encrypt("").unwrap(), "");
        assert_eq!(cipher.decrypt("").unwrap(), "");
        assert!(!SecretCipher::is_encrypted(""));

        let sample = "sk-test-12345 Привет мир 🔐🚀";
        let encrypted = cipher.encrypt(sample).unwrap();
        assert!(SecretCipher::is_encrypted(&encrypted));
        assert_ne!(encrypted, sample);

        let decrypted = cipher.decrypt(&encrypted).unwrap();
        assert_eq!(decrypted, sample);

        // Unprefixed legacy plaintext passes through unchanged.
        assert_eq!(
            cipher.decrypt("legacy-plain-token").unwrap(),
            "legacy-plain-token"
        );
    }

    #[test]
    fn encrypt_uses_unique_nonces() {
        let cipher = SecretCipher::ephemeral();
        let first = cipher.encrypt("identical-secret").unwrap();
        let second = cipher.encrypt("identical-secret").unwrap();
        assert_ne!(first, second);
        assert_eq!(cipher.decrypt(&first).unwrap(), "identical-secret");
        assert_eq!(cipher.decrypt(&second).unwrap(), "identical-secret");
    }

    #[test]
    fn tamper_detection_fails_closed() {
        let cipher = SecretCipher::ephemeral();
        let encrypted = cipher.encrypt("sensitive-api-key").unwrap();
        let encoded = encrypted.strip_prefix(ENC_PREFIX).unwrap();
        let mut raw = STANDARD.decode(encoded).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0x01;
        let tampered = format!("{ENC_PREFIX}{}", STANDARD.encode(&raw));

        assert!(cipher.decrypt(&tampered).is_err());
    }

    #[test]
    fn wrong_key_fails_decrypt() {
        let cipher_a = SecretCipher::ephemeral();
        let cipher_b = SecretCipher::ephemeral();
        let encrypted = cipher_a.encrypt("secret-for-a").unwrap();

        assert!(cipher_b.decrypt(&encrypted).is_err());
    }

    #[test]
    fn for_config_dir_persists_and_fails_closed_on_corruption() {
        let temp = TempDirGuard::new();
        let cipher1 = SecretCipher::for_config_dir(&temp.path).unwrap();
        let encrypted = cipher1.encrypt("persisted-secret-ключ-🔑").unwrap();

        let cipher2 = SecretCipher::for_config_dir(&temp.path).unwrap();
        assert_eq!(cipher1.backend(), cipher2.backend());
        assert_eq!(
            cipher2.decrypt(&encrypted).unwrap(),
            "persisted-secret-ключ-🔑"
        );

        #[cfg(target_os = "windows")]
        {
            assert_eq!(cipher1.backend(), KeyBackend::WindowsDpapi);
            assert_eq!(cipher1.backend().as_str(), "windows-dpapi");
            let key_path = temp.path.join("master.key.dpapi");
            assert!(key_path.exists());
            fs::write(&key_path, b"corrupted-dpapi-blob").unwrap();
            assert!(SecretCipher::for_config_dir(&temp.path).is_err());
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        {
            use std::os::unix::fs::PermissionsExt;

            assert_eq!(cipher1.backend(), KeyBackend::PosixKeyfile);
            assert_eq!(cipher1.backend().as_str(), "posix-keyfile");
            let key_path = temp.path.join("master.key");
            assert!(key_path.exists());
            let mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            fs::write(&key_path, b"too-short").unwrap();
            assert!(SecretCipher::for_config_dir(&temp.path).is_err());
        }

        #[cfg(target_os = "macos")]
        {
            assert_eq!(cipher1.backend(), KeyBackend::MacOsKeychain);
            assert_eq!(cipher1.backend().as_str(), "macos-keychain");
        }
    }
}
