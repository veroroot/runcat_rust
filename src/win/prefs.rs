//! 설정 저장: %APPDATA%\RunCat-Rust\settings.json (macOS 의 NSUserDefaults 대신).
//! 키 이름은 macOS 와 같다 (`common::KEY_*`).

use std::sync::{Mutex, MutexGuard, OnceLock};

use serde_json::{Map, Value};

static STORE: OnceLock<Mutex<Map<String, Value>>> = OnceLock::new();
const FILE: &str = "settings.json";

fn store() -> MutexGuard<'static, Map<String, Value>> {
    STORE
        .get_or_init(|| Mutex::new(load()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn load() -> Map<String, Value> {
    let Some(path) = crate::notify::support_path(FILE) else { return Map::new() };
    let Ok(bytes) = std::fs::read(path) else { return Map::new() };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// 임시 파일에 쓴 뒤 바꿔 넣어, 쓰는 도중 꺼져도 설정 파일이 깨지지 않게 한다.
fn save(map: &Map<String, Value>) {
    let Some(path) = crate::notify::support_path(FILE) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(bytes) = serde_json::to_vec_pretty(map) else { return };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

fn set(key: &str, value: Option<Value>) {
    let mut m = store();
    match value {
        Some(v) => {
            m.insert(key.to_string(), v);
        }
        None => {
            m.remove(key);
        }
    }
    save(&m);
}

pub fn get_bool(key: &str, default: bool) -> bool {
    store().get(key).and_then(Value::as_bool).unwrap_or(default)
}

pub fn set_bool(key: &str, value: bool) {
    set(key, Some(Value::Bool(value)));
}

pub fn get_int(key: &str) -> Option<i64> {
    store().get(key).and_then(Value::as_i64)
}

pub fn set_int(key: &str, value: i64) {
    set(key, Some(Value::from(value)));
}

pub fn get_string(key: &str) -> Option<String> {
    store().get(key).and_then(Value::as_str).map(str::to_string)
}

/// None 이면 키를 지운다.
pub fn set_string(key: &str, value: Option<&str>) {
    set(key, value.map(|v| Value::String(v.to_string())));
}
