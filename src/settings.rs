use std::{fs, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub version: u32,
    pub dark_mode: bool,
    pub glass_enabled: bool,
    pub launch_at_login: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 2,
            dark_mode: true,
            // The glass material remains available in Slint, but the current
            // product default is the opaque flat wheel requested by the user.
            glass_enabled: false,
            launch_at_login: false,
        }
    }
}

pub fn load() -> Settings {
    let path = settings_path();
    let Ok(text) = fs::read_to_string(path) else {
        return Settings::default();
    };
    parse(&text).unwrap_or_default()
}

pub fn save(settings: &Settings) -> Result<(), String> {
    let path = settings_path();
    let parent = path
        .parent()
        .ok_or_else(|| "could not determine settings directory".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("could not create settings directory: {error}"))?;
    let temporary = parent.join(format!(".settings-{}.tmp", std::process::id()));
    let text = format!(
        "{{\n  \"version\": {},\n  \"dark_mode\": {},\n  \"glass_enabled\": {},\n  \"launch_at_login\": {}\n}}\n",
        settings.version,
        settings.dark_mode,
        settings.glass_enabled,
        settings.launch_at_login
    );
    fs::write(&temporary, text).map_err(|error| format!("could not write settings: {error}"))?;
    fs::rename(&temporary, &path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("could not finalize settings: {error}")
    })
}

fn settings_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("Tanjerin"))
        .join("Tanjerin")
        .join("settings.json")
}

fn parse(text: &str) -> Option<Settings> {
    let version = text
        .split("\"version\"")
        .nth(1)?
        .split(':')
        .nth(1)?
        .split(|character: char| !character.is_ascii_digit())
        .find(|value| !value.is_empty())?
        .parse()
        .ok()?;
    Some(Settings {
        version,
        dark_mode: json_bool(text, "dark_mode")?,
        glass_enabled: json_bool(text, "glass_enabled")?,
        // Version 1 settings predate startup integration; keep them valid and
        // opt out by default when the field is absent.
        launch_at_login: json_bool(text, "launch_at_login").unwrap_or(false),
    })
}

fn json_bool(text: &str, key: &str) -> Option<bool> {
    let value = text
        .split(&format!("\"{key}\""))
        .nth(1)?
        .split(':')
        .nth(1)?;
    if value.trim_start().starts_with("true") {
        Some(true)
    } else if value.trim_start().starts_with("false") {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{parse, Settings};

    #[test]
    fn parses_versioned_settings() {
        let settings = parse(r#"{"version":1,"dark_mode":true,"glass_enabled":false}"#)
            .expect("settings should parse");
        assert_eq!(
            settings,
            Settings {
                version: 1,
                dark_mode: true,
                glass_enabled: false,
                launch_at_login: false,
            }
        );
        let enabled =
            parse(r#"{"version":2,"dark_mode":false,"glass_enabled":true,"launch_at_login":true}"#)
                .expect("new settings should parse");
        assert!(enabled.launch_at_login);
    }

    #[test]
    fn defaults_to_flat_dark_menu() {
        let settings = Settings::default();
        assert!(settings.dark_mode);
        assert!(!settings.glass_enabled);
        assert!(!settings.launch_at_login);
    }
}
