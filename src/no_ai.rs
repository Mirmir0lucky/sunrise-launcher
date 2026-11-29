//! Legacy "No AI" migration and the launcher MCP server's refusal text.
//!
//! Earlier builds stored a single `noAi:true` line in `sunrise-extras.txt` beside `options.txt`
//! that disabled both the launcher's MCP server and in-game agent control. Agent control is now a
//! built-in mod (`sunrise_agent`) toggled in Sunrise Extras (`sunrise-mods.txt`), and the
//! launcher's own MCP server has its own setting (`Settings::launcher_mcp` in `settings.json`).
//! [`migrate_game_home`] performs the one-time migration from `noAi:true`.
use std::{fs, io, path::Path};
use sunrise_launcher_smod::mod_list::{self, ModList};

/// The game's extras file, beside `options.txt`.
pub const FILE: &str = "sunrise-extras.txt";
/// The legacy key No AI was kept under in [`FILE`].
pub const KEY: &str = "noAi";
/// The built-in mod id for in-game agent control (`extras/mods/agent/`).
pub const AGENT_MOD_ID: &str = "sunrise_agent";
/// The one line the launcher's MCP server answers with while it is turned off.
pub const REFUSAL: &str =
    "Launcher MCP server is off: turn on Launcher MCP server in the launcher's settings";

/// One-time migration of a legacy `noAi` line in `<home>/sunrise-extras.txt`.
///
/// If `noAi:true` is present and `<home>/sunrise-mods.txt` has no explicit `sunrise_agent` entry
/// yet, writes `mod.sunrise_agent:false` via [`mod_list::set_builtin_enabled`]. Then strips the
/// obsolete `noAi` line from `sunrise-extras.txt`, keeping all other lines (or removing the file
/// when no other lines remain). Returns `Ok(true)` if `noAi:true` was found.
pub fn migrate_game_home(home: &Path) -> io::Result<bool> {
    let path = home.join(FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let mut has_key = false;
    let mut was_on = false;
    let mut kept = Vec::new();
    for line in text.lines() {
        if let Some((_, v)) = line.split_once(':').filter(|(k, _)| k.trim() == KEY) {
            has_key = true;
            if v.trim() == "true" {
                was_on = true;
            }
            continue;
        }
        kept.push(line);
    }
    if !has_key {
        return Ok(false);
    }
    if was_on {
        let list = ModList::load(home);
        if !list.enabled.contains(AGENT_MOD_ID) && !list.disabled.contains(AGENT_MOD_ID) {
            mod_list::set_builtin_enabled(home, AGENT_MOD_ID, false).map_err(io::Error::other)?;
        }
    }
    if kept.is_empty() {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    } else {
        let mut out = kept.join("\n");
        out.push('\n');
        fs::write(&path, out)?;
    }
    Ok(was_on)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrate_game_home_disables_agent_mod_and_preserves_other_keys() {
        let home = tempfile::tempdir().unwrap();
        assert!(!migrate_game_home(home.path()).unwrap());

        fs::write(home.path().join(FILE), "fps:true\nnoAi:true\nzoom:false\n").unwrap();
        assert!(migrate_game_home(home.path()).unwrap());
        assert_eq!(
            fs::read_to_string(home.path().join(FILE)).unwrap(),
            "fps:true\nzoom:false\n"
        );
        let mods = fs::read_to_string(home.path().join(mod_list::FILE)).unwrap();
        assert!(mods.contains("mod.sunrise_agent:false"), "{mods}");

        // A file with only `noAi:true` is removed cleanly after migration.
        let only = tempfile::tempdir().unwrap();
        fs::write(only.path().join(FILE), "noAi:true\n").unwrap();
        assert!(migrate_game_home(only.path()).unwrap());
        assert!(!only.path().join(FILE).exists());
        assert!(ModList::load(only.path()).disabled.contains(AGENT_MOD_ID));

        // `noAi:false` strips the obsolete line without disabling `sunrise_agent`.
        let off = tempfile::tempdir().unwrap();
        fs::write(off.path().join(FILE), "noAi:false\n").unwrap();
        assert!(!migrate_game_home(off.path()).unwrap());
        assert!(!off.path().join(FILE).exists());
        assert!(!ModList::load(off.path()).disabled.contains(AGENT_MOD_ID));
    }

    #[test]
    fn migrate_game_home_is_one_time_and_respects_explicit_choice() {
        // Re-enabling `sunrise_agent` and re-running migration keeps it enabled.
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(FILE), "noAi:true\n").unwrap();
        assert!(migrate_game_home(home.path()).unwrap());
        mod_list::set_builtin_enabled(home.path(), AGENT_MOD_ID, true).unwrap();
        assert!(!migrate_game_home(home.path()).unwrap());
        let list = ModList::load(home.path());
        assert!(list.enabled.contains(AGENT_MOD_ID));
        assert!(!list.disabled.contains(AGENT_MOD_ID));

        // Existing explicit `mod.sunrise_agent:true` is not clobbered by legacy `noAi:true`.
        let explicit = tempfile::tempdir().unwrap();
        mod_list::set_builtin_enabled(explicit.path(), AGENT_MOD_ID, true).unwrap();
        fs::write(explicit.path().join(FILE), "noAi:true\n").unwrap();
        assert!(migrate_game_home(explicit.path()).unwrap());
        assert!(!explicit.path().join(FILE).exists());
        let list = ModList::load(explicit.path());
        assert!(list.enabled.contains(AGENT_MOD_ID));
        assert!(!list.disabled.contains(AGENT_MOD_ID));
    }
}
