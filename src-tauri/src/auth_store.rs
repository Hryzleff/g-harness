//! The only auth.json the harness reads or writes. Every pi child receives a
//! private copy; refreshed tokens are merged back here. The user's global pi
//! credential file is never a source.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::AppError;

/// Serialises merges from private agent files so two refreshes cannot drop one
/// another's provider.
pub static AUTH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn managed_auth_path(config_dir: &Path) -> PathBuf {
    config_dir.join("auth.json")
}

pub fn read_managed(config_dir: &Path) -> Result<BTreeMap<String, Value>, AppError> {
    let path = managed_auth_path(config_dir);
    if !path.is_file() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(&path)?;
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let plaintext = if crate::secret_store::SecretCipher::is_encrypted(text.trim()) {
        let cipher = crate::secret_store::SecretCipher::for_config_dir(config_dir)?;
        cipher.decrypt(text.trim())?
    } else {
        text
    };
    parse_map_str(&plaintext)
}

pub fn write_managed_atomic(
    config_dir: &Path,
    data: &BTreeMap<String, Value>,
) -> Result<(), AppError> {
    let cipher = crate::secret_store::SecretCipher::for_config_dir(config_dir)?;
    let json = serde_json::to_string_pretty(data)?;
    let encrypted = cipher.encrypt(&json)?;
    write_raw_atomic(&managed_auth_path(config_dir), &encrypted)
}

/// Copies the managed file into a private agent directory. Returns false when
/// there is no managed file yet (first login).
pub fn copy_managed_to(agent_dir: &Path, config_dir: &Path) -> Result<bool, AppError> {
    let source = managed_auth_path(config_dir);
    if !source.is_file() {
        return Ok(false);
    }
    let managed = read_managed(config_dir)?;
    write_map(&agent_dir.join("auth.json"), &managed)?;
    Ok(true)
}

/// Merges the private agent file back after pi refreshed a token. Agent values
/// win for the providers it contains; other managed providers stay untouched.
pub fn merge_agent_auth_back(agent_dir: &Path, config_dir: &Path) -> Result<bool, AppError> {
    let agent_path = agent_dir.join("auth.json");
    if !agent_path.is_file() {
        return Ok(false);
    }
    let agent = read_map(&agent_path)?;
    if agent.is_empty() {
        return Ok(false);
    }
    let mut managed = read_managed(config_dir)?;
    let before = managed.clone();
    for (provider, credential) in agent {
        managed.insert(provider, credential);
    }
    if managed == before {
        return Ok(false);
    }
    write_managed_atomic(config_dir, &managed)?;
    Ok(true)
}

pub fn remove_provider(config_dir: &Path, provider: &str) -> Result<bool, AppError> {
    let mut managed = read_managed(config_dir)?;
    if managed.remove(provider).is_none() {
        return Ok(false);
    }
    write_managed_atomic(config_dir, &managed)?;
    Ok(true)
}

fn read_map(path: &Path) -> Result<BTreeMap<String, Value>, AppError> {
    if !path.is_file() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path)?;
    parse_map_str(&text)
}

fn parse_map_str(text: &str) -> Result<BTreeMap<String, Value>, AppError> {
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let value: Value = serde_json::from_str(text)
        .map_err(|_| AppError::Other("auth.json is not valid JSON".into()))?;
    let object = value
        .as_object()
        .ok_or_else(|| AppError::Other("auth.json must contain an object".into()))?;
    Ok(object
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect())
}

fn write_map(path: &Path, data: &BTreeMap<String, Value>) -> Result<(), AppError> {
    let encoded = serde_json::to_string_pretty(data)?;
    write_raw_atomic(path, &encoded)
}

fn write_raw_atomic(path: &Path, encoded: &str) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, encoded)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
    }
    if std::fs::rename(&temp, path).is_err() {
        // Windows cannot replace an existing file with rename in every case.
        let _ = std::fs::remove_file(path);
        std::fs::rename(&temp, path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn credential(key: &str) -> Value {
        serde_json::json!({ "type": "api_key", "key": key })
    }

    #[test]
    fn managed_file_round_trips_and_removes_one_provider() {
        let config = temp_dir("gh-auth-config");
        assert!(read_managed(&config).unwrap().is_empty());
        let mut data = BTreeMap::new();
        data.insert("openai".to_string(), credential("sk-a"));
        data.insert("anthropic".to_string(), credential("sk-b"));
        write_managed_atomic(&config, &data).unwrap();
        assert_eq!(read_managed(&config).unwrap().len(), 2);
        assert!(remove_provider(&config, "openai").unwrap());
        let remaining = read_managed(&config).unwrap();
        assert!(!remaining.contains_key("openai"));
        assert!(remaining.contains_key("anthropic"));
        assert!(!remove_provider(&config, "missing").unwrap());
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn agent_copy_and_refresh_merge_back() {
        let config = temp_dir("gh-auth-config");
        let agent = temp_dir("gh-auth-agent");
        let mut data = BTreeMap::new();
        data.insert("openai".to_string(), credential("sk-old"));
        data.insert("anthropic".to_string(), credential("sk-a"));
        write_managed_atomic(&config, &data).unwrap();
        assert!(copy_managed_to(&agent, &config).unwrap());

        let refreshed = serde_json::json!({
            "type": "oauth",
            "access": "new-access",
            "refresh": "new-refresh",
            "expires": 1_900_000_000_000_i64
        });
        std::fs::write(
            agent.join("auth.json"),
            serde_json::json!({ "openai": refreshed }).to_string(),
        )
        .unwrap();
        assert!(merge_agent_auth_back(&agent, &config).unwrap());
        let merged = read_managed(&config).unwrap();
        assert_eq!(merged["openai"]["access"], "new-access");
        assert_eq!(merged["anthropic"]["key"], "sk-a");
        let _ = std::fs::remove_dir_all(config);
        let _ = std::fs::remove_dir_all(agent);
    }

    #[test]
    fn malformed_file_is_an_error_not_a_silent_empty() {
        let config = temp_dir("gh-auth-config");
        std::fs::write(managed_auth_path(&config), "{not json").unwrap();
        assert!(read_managed(&config).is_err());
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn fake_home_credentials_are_never_read() {
        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ENV_LOCK.lock().unwrap();
        let fake_home = temp_dir("gh-auth-home");
        std::fs::create_dir_all(fake_home.join(".pi").join("agent")).unwrap();
        std::fs::write(
            fake_home.join(".pi").join("agent").join("auth.json"),
            r#"{"openai":{"type":"api_key","key":"CANARY"}}"#,
        )
        .unwrap();
        let config = temp_dir("gh-auth-config");
        let old_home = std::env::var_os("HOME");
        let old_profile = std::env::var_os("USERPROFILE");
        let old_agent = std::env::var_os("PI_CODING_AGENT_DIR");
        std::env::set_var("HOME", &fake_home);
        std::env::set_var("USERPROFILE", &fake_home);
        std::env::set_var("PI_CODING_AGENT_DIR", fake_home.join(".pi").join("agent"));
        assert!(read_managed(&config).unwrap().is_empty());
        assert_eq!(managed_auth_path(&config), config.join("auth.json"));
        match old_home {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
        match old_profile {
            Some(value) => std::env::set_var("USERPROFILE", value),
            None => std::env::remove_var("USERPROFILE"),
        }
        match old_agent {
            Some(value) => std::env::set_var("PI_CODING_AGENT_DIR", value),
            None => std::env::remove_var("PI_CODING_AGENT_DIR"),
        }
        let _ = std::fs::remove_dir_all(fake_home);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn managed_path_and_copy_stay_inside_config_dir() {
        let config = temp_dir("gh-auth-isolated-cfg");
        let agent = temp_dir("gh-auth-isolated-agent");
        assert_eq!(managed_auth_path(&config), config.join("auth.json"));
        // Without a managed file in config_dir, copy_managed_to must not fall
        // back to any global/home auth.json.
        assert!(!copy_managed_to(&agent, &config).unwrap());
        assert!(!agent.join("auth.json").exists());
        let _ = std::fs::remove_dir_all(config);
        let _ = std::fs::remove_dir_all(agent);
    }

    #[test]
    fn managed_auth_file_is_encrypted_at_rest_and_agent_copy_is_plaintext() {
        let config = temp_dir("gh-auth-encrypted");
        let agent = temp_dir("gh-auth-encrypted-agent");
        let mut data = BTreeMap::new();
        data.insert("openai".to_string(), credential("sk-top-secret-999"));
        write_managed_atomic(&config, &data).unwrap();

        let disk = std::fs::read_to_string(managed_auth_path(&config)).unwrap();
        assert!(disk.starts_with(crate::secret_store::ENC_PREFIX));
        assert!(!disk.contains("sk-top-secret-999"));

        assert!(copy_managed_to(&agent, &config).unwrap());
        let agent_disk = std::fs::read_to_string(agent.join("auth.json")).unwrap();
        assert!(agent_disk.contains("sk-top-secret-999"));

        let _ = std::fs::remove_dir_all(config);
        let _ = std::fs::remove_dir_all(agent);
    }
}
