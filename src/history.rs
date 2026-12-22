use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

const MAX_ENTRIES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub status: String,
    pub action: String,
    pub outputs: usize,
    pub finished_at: u64,
}

pub fn load() -> Vec<Entry> {
    let Ok(text) = fs::read_to_string(history_path()) else {
        return Vec::new();
    };
    let Ok(mut entries) = serde_json::from_str::<Vec<Entry>>(&text) else {
        return Vec::new();
    };
    if entries.len() > MAX_ENTRIES {
        let first = entries.len() - MAX_ENTRIES;
        entries.drain(..first);
    }
    entries
}

pub fn append(id: u64, status: &str, action: &str, outputs: usize) -> Result<(), String> {
    let mut entries = load();
    entries.push(Entry {
        id,
        status: status.to_string(),
        action: action.to_string(),
        outputs,
        finished_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default(),
    });
    if entries.len() > MAX_ENTRIES {
        let first = entries.len() - MAX_ENTRIES;
        entries.drain(..first);
    }
    let path = history_path();
    let parent = path
        .parent()
        .ok_or_else(|| "could not determine history directory".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("could not create history directory: {error}"))?;
    let temporary = parent.join(format!(".history-{}.tmp", std::process::id()));
    let text = serde_json::to_string_pretty(&entries)
        .map_err(|error| format!("could not encode history: {error}"))?;
    fs::write(&temporary, text).map_err(|error| format!("could not write history: {error}"))?;
    fs::rename(&temporary, &path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("could not finalize history: {error}")
    })
}

pub fn summary(entries: &[Entry]) -> String {
    if entries.is_empty() {
        return "No completed jobs yet".to_string();
    }
    entries
        .iter()
        .rev()
        .take(10)
        .map(|entry| {
            format!(
                "#{}  {}  {}  ({} output{})",
                entry.id,
                entry.status,
                entry.action,
                entry.outputs,
                if entry.outputs == 1 { "" } else { "s" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn history_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("Tanjerin"))
        .join("Tanjerin")
        .join("history.json")
}

#[cfg(test)]
mod tests {
    use super::{summary, Entry};

    #[test]
    fn summary_does_not_include_paths_or_payloads() {
        let entries = vec![Entry {
            id: 4,
            status: "Done".to_string(),
            action: "PNG".to_string(),
            outputs: 2,
            finished_at: 0,
        }];
        let value = summary(&entries);
        assert!(value.contains("Done"));
        assert!(value.contains("PNG"));
        assert!(!value.contains("C:\\"));
    }
}
