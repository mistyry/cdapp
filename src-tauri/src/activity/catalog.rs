#[cfg(test)]
mod tests;

use regex::Regex;
use serde_json::Value;

use super::collector::RunningProcess;

#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct KookGameEntry {
    pub id: i64,
    pub name: String,
    pub process_names: Vec<String>,
    pub window_name: String,
    pub window_name_regex: Option<Regex>,
    pub window_class_name: String,
    pub is_custom: bool,
    pub is_application: bool,
    pub activity_shown: bool,
    pub hidden: bool,
    pub created_at: i64,
}

impl KookGameEntry {
    #[must_use]
    pub fn from_value(item: &Value) -> Option<Self> {
        let id = item.get("id").and_then(Value::as_i64)?;
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if name.is_empty() {
            return None;
        }
        let process_names: Vec<String> = match item.get("process_name") {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(Value::as_str)
                .map(normalize_catalog_proc)
                .filter(|s| !s.is_empty())
                .collect(),
            Some(Value::String(s)) => {
                let norm = normalize_catalog_proc(s);
                if norm.is_empty() {
                    Vec::new()
                } else {
                    vec![norm]
                }
            }
            _ => Vec::new(),
        };
        if process_names.is_empty() {
            return None;
        }
        let activity_shown = item
            .get("activity_shown")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let hidden = item.get("hidden").and_then(Value::as_bool).unwrap_or(false);
        let created_at = item.get("created_at").and_then(Value::as_i64).unwrap_or(0);
        let is_custom = item.get("type").and_then(Value::as_i64) == Some(1);
        let is_application = item.get("game_type").and_then(Value::as_i64) == Some(6);
        let window_name = item
            .get("window_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let window_name_regex = if window_name.is_empty() {
            None
        } else {
            Regex::new(&window_name).ok()
        };
        Some(Self {
            id,
            name: name.to_owned(),
            process_names,
            window_name,
            window_name_regex,
            window_class_name: item
                .get("window_class_name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned(),
            is_custom,
            is_application,
            activity_shown,
            hidden,
            created_at,
        })
    }
}

fn normalize_catalog_proc(raw: &str) -> String {
    let base = raw.trim().rsplit(['/', '\\']).next().unwrap_or("").trim();
    let lower = base.to_ascii_lowercase();
    lower
        .strip_suffix(".exe")
        .unwrap_or(&lower)
        .trim()
        .to_owned()
}

#[derive(Debug, Default, Clone)]
pub struct KookGameCatalog {
    entries: Vec<KookGameEntry>,
    loaded: bool,
}

impl KookGameCatalog {
    #[must_use]
    pub fn from_raw(v: &Value) -> Self {
        let Some(arr) = v.as_array() else {
            return Self::default();
        };
        let mut entries = Vec::with_capacity(arr.len());
        for item in arr {
            if let Some(entry) = KookGameEntry::from_value(item) {
                entries.push(entry);
            }
        }
        Self {
            entries,
            loaded: true,
        }
    }

    #[must_use]
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    #[must_use]
    pub fn custom_entries(&self) -> Vec<&KookGameEntry> {
        self.entries.iter().filter(|e| e.is_custom).collect()
    }

    #[must_use]
    pub fn find_custom_by_process(&self, process_stem: &str) -> Vec<&KookGameEntry> {
        let mut hits: Vec<&KookGameEntry> = self
            .entries
            .iter()
            .filter(|e| e.is_custom && e.process_names.iter().any(|p| p == process_stem))
            .collect();
        hits.sort_by_key(|a| std::cmp::Reverse((!a.hidden, a.created_at, a.id)));
        hits
    }

    pub fn upsert_entry(&mut self, entry: KookGameEntry) {
        if let Some(slot) = self.entries.iter_mut().find(|e| e.id == entry.id) {
            *slot = entry;
        } else {
            self.entries.push(entry);
        }
    }

    pub fn set_custom_hidden(&mut self, game_id: i64, hidden: bool) -> bool {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.is_custom && e.id == game_id)
        {
            entry.hidden = hidden;
            return true;
        }
        false
    }

    pub fn remove_by_id(&mut self, game_id: i64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != game_id);
        self.entries.len() != before
    }

    #[must_use]
    pub fn official_name_for_process(&self, proc_info: &RunningProcess) -> Option<String> {
        self.entries
            .iter()
            .find(|e| {
                !e.is_custom && e.activity_shown && !e.hidden && matches_kook_entry(e, proc_info)
            })
            .map(|e| e.name.clone())
    }

    #[must_use]
    pub fn match_cloud_custom<'a, 'b, F>(
        &'a self,
        procs: &'b [RunningProcess],
        is_excluded: F,
    ) -> Option<(&'a KookGameEntry, &'b RunningProcess)>
    where
        F: Fn(&KookGameEntry, &RunningProcess) -> bool,
    {
        let mut best: Option<(&KookGameEntry, &RunningProcess)> = None;
        for entry in &self.entries {
            if !entry.is_custom || !entry.activity_shown || entry.hidden {
                continue;
            }
            let Some(proc_info) = procs
                .iter()
                .find(|p| matches_kook_entry(entry, p) && !is_excluded(entry, p))
            else {
                continue;
            };
            let better = best
                .is_none_or(|(prev, _)| (entry.created_at, entry.id) > (prev.created_at, prev.id));
            if better {
                best = Some((entry, proc_info));
            }
        }
        best
    }

    #[must_use]
    pub fn match_official<'a, 'b>(
        &'a self,
        procs: &'b [RunningProcess],
    ) -> Option<(&'a KookGameEntry, &'b RunningProcess)> {
        for entry in &self.entries {
            if entry.is_custom || !entry.activity_shown || entry.hidden {
                continue;
            }
            if let Some(proc_info) = procs.iter().find(|p| matches_kook_entry(entry, p)) {
                return Some((entry, proc_info));
            }
        }
        None
    }

    #[cfg(test)]
    #[must_use]
    pub fn match_process(&self, procs: &[RunningProcess]) -> Option<&KookGameEntry> {
        self.match_cloud_custom(procs, |_, _| false)
            .or_else(|| self.match_official(procs))
            .map(|(entry, _)| entry)
    }
}

fn matches_kook_entry(entry: &KookGameEntry, proc_info: &RunningProcess) -> bool {
    if !proc_info.has_visible_window {
        return false;
    }
    let proc_hit = entry
        .process_names
        .iter()
        .any(|p| p == &proc_info.stem_lower || p == &proc_info.exe_lower);
    if !proc_hit {
        return false;
    }
    if entry.window_class_name.is_empty() && entry.window_name.is_empty() {
        return true;
    }
    proc_info.windows.iter().filter(|w| w.visible).any(|w| {
        let class_ok =
            entry.window_class_name.is_empty() || w.class_name == entry.window_class_name;
        let title_ok = entry.window_name.is_empty()
            || entry.window_name_regex.as_ref().map_or_else(
                || w.title.contains(&entry.window_name),
                |re| re.is_match(&w.title),
            );
        class_ok && title_ok
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OopzGameEntry {
    pub id: i64,
    pub name: String,
    pub exes_lower: Vec<String>,
    pub windows_lower: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct OopzGameCatalog {
    entries: Vec<OopzGameEntry>,
}

impl OopzGameCatalog {
    #[must_use]
    pub fn from_raw(v: &Value) -> Self {
        let Some(arr) = v.as_array() else {
            return Self::default();
        };
        let mut entries = Vec::with_capacity(arr.len());
        for item in arr {
            if !item
                .get("isAutoMatch")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let Some(id) = item.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let cn = item
                .get("cnName")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let en = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            let name = if cn.is_empty() { en } else { cn };
            if name.is_empty() {
                continue;
            }
            let exes_lower: Vec<String> = item
                .get("exesLow")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty() && s != "null")
                        .collect()
                })
                .unwrap_or_default();
            let windows_lower: Vec<String> = item
                .get("windows")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            if exes_lower.is_empty() && windows_lower.is_empty() {
                continue;
            }
            entries.push(OopzGameEntry {
                id,
                name: name.to_owned(),
                exes_lower,
                windows_lower,
            });
        }
        Self { entries }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn official_name_for_process(&self, proc_info: &RunningProcess) -> Option<String> {
        if !proc_info.has_visible_window {
            return None;
        }
        self.match_process_with_proc(std::slice::from_ref(proc_info))
            .map(|(e, _)| e.name.clone())
    }

    #[must_use]
    pub fn match_process_with_proc<'a, 'b>(
        &'a self,
        procs: &'b [RunningProcess],
    ) -> Option<(&'a OopzGameEntry, &'b RunningProcess)> {
        for proc_info in procs.iter().filter(|p| p.has_visible_window) {
            if let Some(hit) = self.entries.iter().find(|e| {
                e.exes_lower.iter().any(|exe| {
                    let base = exe.rsplit(['/', '\\']).next().unwrap_or(exe);
                    base == proc_info.exe_lower
                        || base.strip_suffix(".exe").unwrap_or(base) == proc_info.stem_lower
                })
            }) {
                return Some((hit, proc_info));
            }
        }
        for proc_info in procs.iter().filter(|p| p.has_visible_window) {
            if let Some(hit) = self.entries.iter().find(|e| {
                !e.windows_lower.is_empty()
                    && proc_info.windows.iter().filter(|w| w.visible).any(|w| {
                        let low = w.title.trim().to_ascii_lowercase();
                        e.windows_lower.iter().any(|win| win == &low)
                    })
            }) {
                return Some((hit, proc_info));
            }
        }
        None
    }

    #[cfg(test)]
    #[must_use]
    pub fn match_process(&self, procs: &[RunningProcess]) -> Option<&OopzGameEntry> {
        self.match_process_with_proc(procs).map(|(entry, _)| entry)
    }
}
