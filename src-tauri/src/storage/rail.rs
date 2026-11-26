use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

use super::raw::write;
use super::{VERSION, config_file};
use crate::error::{AppError, AppResult};

const RAIL_FILE: &str = "guild_rail.json";
const RAIL_LIMIT: usize = 256 * 1024;
const MAX_SCOPES: usize = 64;
const MAX_KEYS: usize = 1024;
const MAX_SCOPE_LEN: usize = 96;
const MAX_KEY_LEN: usize = 96;

static RAIL: Mutex<()> = Mutex::new(());

fn valid_scope(scope: &str) -> bool {
    !scope.is_empty()
        && scope.len() <= MAX_SCOPE_LEN
        && scope
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'|' | b'-' | b'_'))
}

fn sanitize_order(order: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for key in order {
        if key.is_empty() || key.len() > MAX_KEY_LEN {
            continue;
        }
        if seen.insert(key.clone()) {
            out.push(key);
            if out.len() >= MAX_KEYS {
                break;
            }
        }
    }
    out
}

fn rail_path() -> AppResult<PathBuf> {
    config_file(RAIL_FILE).ok_or_else(|| AppError::Other("数据目录不可用".into()))
}

fn read_scopes(path: &Path) -> Map<String, Value> {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("scopes").and_then(Value::as_object).cloned())
        .unwrap_or_default()
}

fn parse_scope_list(v: Option<&Value>) -> Vec<String> {
    let Some(arr) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    sanitize_order(
        arr.iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    )
}

pub(crate) fn rail_order_get_at(path: &Path, scope: &str) -> AppResult<Vec<String>> {
    if !valid_scope(scope) {
        return Err(AppError::Other("排序作用域无效".into()));
    }
    let scopes = read_scopes(path);
    Ok(parse_scope_list(scopes.get(scope)))
}

pub(crate) fn rail_order_set_at(path: &Path, scope: &str, order: Vec<String>) -> AppResult<()> {
    if !valid_scope(scope) {
        return Err(AppError::Other("排序作用域无效".into()));
    }
    let clean = sanitize_order(order);
    let _l = RAIL
        .lock()
        .map_err(|_| AppError::Other("存储锁失效".into()))?;
    let mut scopes = read_scopes(path);
    if clean.is_empty() {
        scopes.remove(scope);
    } else {
        if !scopes.contains_key(scope)
            && scopes.len() >= MAX_SCOPES
            && let Some(oldest) = scopes.keys().next().cloned()
        {
            scopes.remove(&oldest);
        }
        scopes.insert(
            scope.to_owned(),
            Value::Array(clean.into_iter().map(Value::String).collect()),
        );
    }
    let mut root = Map::new();
    root.insert("v".into(), VERSION.into());
    root.insert("scopes".into(), Value::Object(scopes));
    let bytes = serde_json::to_vec(&Value::Object(root))?;
    if bytes.len() > RAIL_LIMIT {
        return Err(AppError::Other("排序索引过大".into()));
    }
    write(path, &bytes)?;
    Ok(())
}

#[allow(clippy::missing_errors_doc)]
pub fn rail_order_get(scope: &str) -> AppResult<Vec<String>> {
    let path = rail_path()?;
    rail_order_get_at(&path, scope)
}

#[allow(clippy::missing_errors_doc)]
pub fn rail_order_set(scope: &str, order: Vec<String>) -> AppResult<()> {
    let path = rail_path()?;
    rail_order_set_at(&path, scope, order)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("cdapp-rail-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(RAIL_FILE);
        (dir, file)
    }

    #[test]
    fn rail_order_persists_sanitizes_and_clears_by_scope() {
        let (dir, file) = temp_file("basic");
        assert_eq!(
            rail_order_get_at(&file, "k:1|o:2").unwrap(),
            Vec::<String>::new()
        );
        rail_order_set_at(
            &file,
            "k:1|o:2",
            vec![
                "kook:g:1".into(),
                String::new(),
                "oopz:g:a".into(),
                "kook:g:1".into(),
                "kook:f:9".into(),
            ],
        )
        .unwrap();
        assert_eq!(
            rail_order_get_at(&file, "k:1|o:2").unwrap(),
            vec!["kook:g:1", "oopz:g:a", "kook:f:9"]
        );
        let raw: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(raw["v"], 1);
        rail_order_set_at(&file, "k:1|o:2", Vec::new()).unwrap();
        assert_eq!(
            rail_order_get_at(&file, "k:1|o:2").unwrap(),
            Vec::<String>::new()
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rail_order_rejects_invalid_scope_and_tolerates_corrupt_file() {
        let (dir, file) = temp_file("corrupt");
        assert!(rail_order_get_at(&file, "").is_err());
        assert!(rail_order_get_at(&file, "../bad").is_err());
        fs::write(&file, b"{broken").unwrap();
        assert_eq!(
            rail_order_get_at(&file, "k:1|o:2").unwrap(),
            Vec::<String>::new()
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
