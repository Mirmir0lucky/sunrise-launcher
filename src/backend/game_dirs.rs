//! The game's own folders: its home, the launcher MCP switch and legacy No AI migration, its logs
//! and crash reports, and the graphics fallback after a crashed start.
use std::fs;
use std::path::{Path, PathBuf};

/// Where the game keeps saves and options.txt: `SUNRISE_HOME`, else `sunrise` in the platform's
/// data folder (~/.local/share/sunrise on Linux, as the release folders' sunrise.sh uses). It is
/// never inside a version folder, so installing, updating or removing a version keeps the saves.
pub fn game_home() -> PathBuf {
    if let Some(home) = std::env::var_os("SUNRISE_HOME").filter(|h| !h.is_empty()) {
        return PathBuf::from(home);
    }
    if cfg!(test) {
        return crate::data_location::test_home().join("game");
    }
    // A location that does not open stands in as the default folders, as
    // `data_location::startup` makes it for the window: never a panic here.
    if let Ok(Some(roots)) = crate::data_location::configured_roots() {
        return roots.game;
    }
    crate::identity::game_folder_in(&dirs::data_dir().unwrap_or_else(std::env::temp_dir))
}

/// Whether the launcher's own MCP server (`sunrise-launcher mcp`) is enabled.
pub fn launcher_mcp_enabled() -> bool {
    super::Settings::load().launcher_mcp_enabled()
}

/// Turns the launcher's own MCP server on or off in `settings.json`.
pub fn set_launcher_mcp(on: bool) -> Result<(), String> {
    let mut settings = super::Settings::load();
    settings.launcher_mcp = Some(on);
    settings.save()
}

/// One-time migration of the legacy `noAi:true` setting from `sunrise-extras.txt`: turns off the
/// `sunrise_agent` built-in mod in each profile that had `noAi:true`, and sets
/// `launcher_mcp = Some(false)` in `settings.json` when the main game home had `noAi:true` and no
/// explicit choice is saved yet.
pub fn migrate_legacy_no_ai() {
    migrate_legacy_no_ai_in(&game_home(), &super::data_dir());
}

pub(crate) fn migrate_legacy_no_ai_in(game_home: &Path, data: &Path) {
    if crate::no_ai::migrate_game_home(game_home).unwrap_or(false) {
        let mut settings = super::Settings::load_from(data);
        if settings.launcher_mcp.is_none() {
            settings.launcher_mcp = Some(false);
            let _ = settings.save_to(data);
        }
    }
    if let Ok(homes) = crate::instances::profile_homes_strict(game_home) {
        for home in homes {
            let _ = crate::no_ai::migrate_game_home(&home);
        }
    }
}

// ----- Logs and crash reports ---------------------------------------------------------------------

/// The game's logs (`latest.log` and the day archives), as it writes them in its home.
pub fn logs_dir() -> PathBuf {
    game_home().join("logs")
}

/// Where the game writes `crash-<date>_<time>-client.txt` when it crashes.
pub fn crash_reports_dir() -> PathBuf {
    game_home().join("crash-reports")
}

/// The crash reports in `dir`, oldest first (their names sort by time).
fn crash_reports_in(dir: &Path) -> Vec<PathBuf> {
    let mut reports: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("crash-") && n.ends_with(".txt"))
        })
        .collect();
    reports.sort();
    reports
}

/// The newest crash report, if any.
pub fn newest_crash_report() -> Option<PathBuf> {
    crash_reports_in(&crash_reports_dir()).pop()
}

/// The newest crash report the game playing in `home` wrote at or after `since` (one from the
/// run that started then).
pub fn crash_report_since(home: &Path, since: std::time::SystemTime) -> Option<PathBuf> {
    crash_report_in_since(&home.join("crash-reports"), since)
}

pub(super) fn crash_report_in_since(dir: &Path, since: std::time::SystemTime) -> Option<PathBuf> {
    crash_reports_in(dir).into_iter().rev().find(|p| {
        fs::metadata(p)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t >= since)
    })
}

/// The error a crash report describes, on one line: the lines between its description and the
/// stack (`panicked at src/game.rs:10:5: boom`).
pub fn crash_summary(report: &str) -> Option<String> {
    let mut lines = report
        .lines()
        .skip_while(|l| !l.starts_with("Description:"));
    lines.next()?;
    let error: Vec<&str> = lines
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| !l.trim().is_empty() && !l.starts_with('\t'))
        .map(str::trim)
        .collect();
    (!error.is_empty()).then(|| error.join(" "))
}

/// The line the game prints when it has drawn its first frame.
pub const GAME_FIRST_FRAME: &str = "Sunrise: first frame";

/// Whether a game's output ends in a crash while its Vulkan renderer started: an adapter line
/// (`Sunrise renderer: <GPU> (Vulkan, <type>)`) and no first frame. A native crash in a graphics
/// driver leaves no crash report, only those lines (#746).
pub fn vulkan_start_crashed<S: AsRef<str>>(lines: impl IntoIterator<Item = S>) -> bool {
    let mut vulkan = false;
    for line in lines {
        let line = line.as_ref();
        if line.starts_with(GAME_FIRST_FRAME) {
            return false;
        }
        if let Some(adapter) = line.strip_prefix("Sunrise renderer: ") {
            // The adapter line, not one of the start's steps: "<GPU> (<backend>, <type>)".
            if adapter.ends_with(')') && adapter.contains(" (") {
                vulkan = adapter.contains(" (Vulkan, ");
            }
        }
    }
    vulkan
}

/// The game's graphics settings file in its home (the game's `graphics.rs`).
pub(super) const GRAPHICS_FILE: &str = "sunrise-graphics.txt";

/// The graphics API (the game's setting name, and its label) Auto switches to after a native
/// crash at the Vulkan renderer's start: DirectX 12 on Windows (#746), OpenGL on Linux, where
/// Auto also runs Mesa's hasvk on Ivy Bridge and Haswell, which Mesa itself calls incomplete
/// there (#4293). `None` where the game has no other API (macOS: Metal only).
pub fn vulkan_crash_fallback(os: &str) -> Option<(&'static str, &'static str)> {
    match os {
        "windows" => Some(("dx12", "DirectX 12")),
        "macos" => None,
        _ => Some(("opengl", "OpenGL")),
    }
}

/// Sets `graphicsApi:<api>` in `home`'s graphics settings when it is unset or `auto`, keeping
/// every other line. True when it changed; a player's own choice stays.
pub fn switch_from_auto(home: &Path, api: &str) -> Result<bool, String> {
    let path = home.join(GRAPHICS_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut lines: Vec<String> = Vec::new();
    let mut found = false;
    for line in text.lines() {
        match line.split_once(':') {
            Some((key, value)) if key.trim() == "graphicsApi" => {
                if value.trim() != "auto" {
                    return Ok(false);
                }
                found = true;
                lines.push(format!("graphicsApi:{api}"));
            }
            _ => lines.push(line.to_owned()),
        }
    }
    if !found {
        lines.push(format!("graphicsApi:{api}"));
    }
    fs::create_dir_all(home).map_err(|e| format!("{}: {e}", home.display()))?;
    fs::write(&path, lines.join("\n") + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// The last `lines` lines of `file`, or why it cannot be read.
pub(super) fn tail_of(file: &Path, lines: usize) -> Result<String, String> {
    let bytes = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let all: Vec<&str> = text.lines().collect();
    Ok(all[all.len().saturating_sub(lines)..].join("\n") + "\n")
}

/// `logs`: the end of the game's latest.log, or with `crash` its newest crash report. The path
/// read comes first.
pub fn read_logs(lines: usize, crash: bool) -> Result<(PathBuf, String), String> {
    if crash {
        let path = newest_crash_report().ok_or_else(|| {
            crate::i18n::trf(
                "No crash report in {path}.",
                &[("path", &crash_reports_dir().display().to_string())],
            )
        })?;
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok((path, text));
    }
    let path = logs_dir().join("latest.log");
    let text = tail_of(&path, lines.max(1))?;
    Ok((path, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Settings;
    use sunrise_launcher_smod::mod_list::ModList;

    #[test]
    fn launcher_mcp_defaults_to_true_and_respects_explicit_value() {
        assert!(Settings::default().launcher_mcp_enabled());
        assert!(Settings::parse("{}").launcher_mcp_enabled());
        assert!(!Settings::parse(r#"{"launcher_mcp": false}"#).launcher_mcp_enabled());
        assert!(Settings::parse(r#"{"launcher_mcp": true}"#).launcher_mcp_enabled());
        let off = Settings {
            launcher_mcp: Some(false),
            ..Default::default()
        };
        assert!(!off.launcher_mcp_enabled());
        let on = Settings {
            launcher_mcp: Some(true),
            ..Default::default()
        };
        assert!(on.launcher_mcp_enabled());
    }

    #[test]
    fn migrate_legacy_no_ai_sets_launcher_mcp_only_when_unset_and_migrates_profiles() {
        let root = tempfile::tempdir().unwrap();
        let game = root.path().join("game");
        let data = root.path().join("data");
        let profile = game.join("instances/survival");
        fs::create_dir_all(&profile).unwrap();
        fs::create_dir_all(&data).unwrap();
        let instances_json = data.join("instances.json");
        let stale = br#"{"instances":{"already-gone":{"name":"Old profile"}}}"#;
        fs::write(&instances_json, stale).unwrap();
        fs::write(game.join(crate::no_ai::FILE), "noAi:true\n").unwrap();
        fs::write(profile.join(crate::no_ai::FILE), "fps:true\nnoAi:true\n").unwrap();

        migrate_legacy_no_ai_in(&game, &data);

        assert_eq!(fs::read(&instances_json).unwrap(), stale);

        let migrated = Settings::load_from(&data);
        assert_eq!(migrated.launcher_mcp, Some(false));
        assert!(!migrated.launcher_mcp_enabled());
        assert!(ModList::load(&game)
            .disabled
            .contains(crate::no_ai::AGENT_MOD_ID));
        assert!(ModList::load(&profile)
            .disabled
            .contains(crate::no_ai::AGENT_MOD_ID));
        assert!(!game.join(crate::no_ai::FILE).exists());
        assert_eq!(
            fs::read_to_string(profile.join(crate::no_ai::FILE)).unwrap(),
            "fps:true\n"
        );

        // An explicit choice in settings.json is never overwritten by a later migration.
        let mut explicit = migrated;
        explicit.launcher_mcp = Some(true);
        explicit.save_to(&data).unwrap();
        fs::write(game.join(crate::no_ai::FILE), "noAi:true\n").unwrap();

        migrate_legacy_no_ai_in(&game, &data);

        let after = Settings::load_from(&data);
        assert_eq!(after.launcher_mcp, Some(true));
        assert!(after.launcher_mcp_enabled());
    }
}
