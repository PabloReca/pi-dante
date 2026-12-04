use std::{
  error::Error,
  fs::{create_dir_all, File},
  io::{Read, Write},
  path::MAIN_SEPARATOR_STR,
};

use crate::{common::*, device_info::DeviceInfo};
use platform_dirs::AppDirs;
use serde::{Deserialize, Serialize};
use toml;

const PATH_SUFFIX: &str = ".toml";

pub struct StateStorage {
  path_prefix: String,
}

impl StateStorage {
  pub fn new(self_info: &DeviceInfo) -> Self {
    let base = AppDirs::new(Some("inferno_aoip"), false).unwrap().state_dir;
    let id = hex::encode(self_info.factory_device_id);
    let legacy =
      crate::device_server::settings::legacy_device_id(self_info.ip_address, self_info.process_id);
    adopt_legacy_dir(&base, &hex::encode(legacy), &id);
    let dir = base.to_str().unwrap().to_owned() + MAIN_SEPARATOR_STR + &id;
    create_dir_all(&dir).log_and_forget();
    info!("using state directory: {dir}");
    Self { path_prefix: dir + MAIN_SEPARATOR_STR }
  }
  fn full_path(&self, name: &str) -> String {
    format!("{}{name}{PATH_SUFFIX}", self.path_prefix)
  }
  pub fn save(&self, name: &str, value: &impl Serialize) -> Result<(), Box<dyn Error>> {
    let content = toml::to_string(&value)?;
    let tmp_path = self.full_path(&format!("tmp.{name}"));
    let mut file = File::create(&tmp_path)?;
    file.write(content.as_bytes())?;
    drop(file);
    std::fs::rename(tmp_path, self.full_path(name))?;
    Ok(())
  }
  pub fn load<T: for<'a> Deserialize<'a>>(&self, name: &str) -> Result<T, Box<dyn Error>> {
    let mut file = File::open(self.full_path(name))?;
    let mut content: String = "".to_owned();
    file.read_to_string(&mut content)?;
    Ok(toml::from_str(&content)?)
  }
}

/// Moves `base/legacy` to `base/new` if only the first exists (state saved under an older id).
fn adopt_legacy_dir(base: &std::path::Path, legacy: &str, new: &str) {
  let (from, to) = (base.join(legacy), base.join(new));
  if legacy != new && from.is_dir() && !to.exists() {
    match std::fs::rename(&from, &to) {
      Ok(()) => info!("moved saved state from {} to {}", from.display(), to.display()),
      Err(e) => warn!("cannot move saved state from {}: {e}", from.display()),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn state_saved_under_the_old_id_is_kept() {
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let base = std::env::temp_dir().join(format!("inferno_aoip_adopt_{ts}"));
    std::fs::create_dir_all(base.join("old")).unwrap();
    std::fs::write(base.join("old/channels.toml"), "x").unwrap();
    adopt_legacy_dir(&base, "old", "new");
    assert_eq!(std::fs::read_to_string(base.join("new/channels.toml")).unwrap(), "x");
    assert!(!base.join("old").exists());

    // Never over state already saved under the new id.
    std::fs::create_dir_all(base.join("old")).unwrap();
    std::fs::write(base.join("old/channels.toml"), "y").unwrap();
    adopt_legacy_dir(&base, "old", "new");
    assert_eq!(std::fs::read_to_string(base.join("new/channels.toml")).unwrap(), "x");
    std::fs::remove_dir_all(base).unwrap();
  }
  use std::time::{SystemTime, UNIX_EPOCH};

  fn temp_state_storage() -> StateStorage {
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("inferno_aoip_test_{ts}")).to_str().unwrap().to_owned();
    std::fs::create_dir_all(&dir).unwrap();
    StateStorage { path_prefix: dir + MAIN_SEPARATOR_STR }
  }

  #[derive(Serialize, Deserialize, Debug, PartialEq)]
  struct TestConfig {
    name: String,
    count: u32,
  }

  #[test]
  fn save_and_load_roundtrip() {
    let storage = temp_state_storage();
    let config = TestConfig { name: "test".to_string(), count: 42 };
    storage.save("config", &config).unwrap();
    let loaded: TestConfig = storage.load("config").unwrap();
    assert_eq!(config, loaded);
  }

  #[test]
  fn load_missing_file_fails() {
    let storage = temp_state_storage();
    let result: Result<TestConfig, Box<dyn Error>> = storage.load("nonexistent");
    assert!(result.is_err());
  }

  #[test]
  fn save_overwrites_existing() {
    let storage = temp_state_storage();
    let config1 = TestConfig { name: "first".to_string(), count: 1 };
    let config2 = TestConfig { name: "second".to_string(), count: 2 };
    storage.save("config", &config1).unwrap();
    storage.save("config", &config2).unwrap();
    let loaded: TestConfig = storage.load("config").unwrap();
    assert_eq!(loaded.name, "second");
    assert_eq!(loaded.count, 2);
  }

  #[test]
  fn save_uses_atomic_rename() {
    let storage = temp_state_storage();
    let config = TestConfig { name: "atomic".to_string(), count: 99 };
    storage.save("atomic", &config).unwrap();
    // tmp file should not exist after rename
    let tmp_path = format!("{}tmp.atomic{PATH_SUFFIX}", storage.path_prefix);
    assert!(!std::path::Path::new(&tmp_path).exists());
    // final file should exist
    let final_path = format!("{}atomic{PATH_SUFFIX}", storage.path_prefix);
    assert!(std::path::Path::new(&final_path).exists());
  }

  #[test]
  fn load_malformed_toml_fails() {
    let storage = temp_state_storage();
    let path = format!("{}bad{PATH_SUFFIX}", storage.path_prefix);
    std::fs::write(&path, "not valid toml [[[").unwrap();
    let result: Result<TestConfig, Box<dyn Error>> = storage.load("bad");
    assert!(result.is_err());
  }
}
